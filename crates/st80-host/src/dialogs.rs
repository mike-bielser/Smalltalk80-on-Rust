//! Native Mac dialogs (macOS only): alerts, an alert with a text field, and
//! open and save panels. Each runs modally on the main thread and answers
//! when the user has chosen; winit queues the window events that come in
//! meanwhile.
//!
//! The alerts are NSAlerts made here with AppKit (`objc2-app-kit`), so that
//! they can show the st80 icon (a program outside an application bundle
//! otherwise gets a generic one) and hold a text field, neither of which
//! `rfd` offers. The panels come from `rfd`.
//!
//! An alert is a sheet on the Smalltalk window the user works in (see
//! [`set_parent`]), or a window of its own when there is none.

use block2::StackBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::AllocAnyThread;
use objc2::MainThreadMarker;
use objc2_app_kit::{
    NSAboutPanelOptionApplicationIcon, NSAboutPanelOptionApplicationName,
    NSAboutPanelOptionApplicationVersion, NSAboutPanelOptionVersion, NSAlert,
    NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSAlertStyle, NSApplication, NSImage,
    NSModalResponse, NSTextField, NSView, NSWindow, NSWindowTabbingMode,
};
use objc2_foundation::{NSData, NSDictionary, NSSize, NSString};
use rfd::FileDialog;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

/// The application icon (`assets/st80.png`, drawn by `assets/make_icon.py`).
const ICON_PNG: &[u8] = include_bytes!("../assets/st80.png");

thread_local! {
    /// The window alerts are attached to.
    static PARENT: RefCell<Option<Rc<Window>>> = const { RefCell::new(None) };
    /// The image's host windows by number, for a sheet on the window a
    /// question is about.
    static WINDOWS: RefCell<Vec<(u32, Rc<Window>)>> = const { RefCell::new(Vec::new()) };
    /// The st80 icon, once loaded.
    static ICON: RefCell<Option<Retained<NSImage>>> = const { RefCell::new(None) };
}

/// Makes `window` the one alerts appear on (the frame loop keeps it the
/// key Smalltalk window).
pub(crate) fn set_parent(window: Option<Rc<Window>>) {
    PARENT.with(|p| *p.borrow_mut() = window);
}

/// Notes the image's host windows by number (the frame loop keeps this
/// up to date).
pub(crate) fn set_windows(windows: Vec<(u32, Rc<Window>)>) {
    WINDOWS.with(|w| *w.borrow_mut() = windows);
}

/// The window alerts and pop-up menus appear on.
pub(crate) fn parent() -> Option<Rc<Window>> {
    PARENT.with(|p| p.borrow().clone())
}

/// The st80 icon as an NSImage.
fn icon() -> Option<Retained<NSImage>> {
    ICON.with(|i| {
        let mut i = i.borrow_mut();
        if i.is_none() {
            let data = NSData::with_bytes(ICON_PNG);
            *i = NSImage::initWithData(NSImage::alloc(), &data);
        }
        i.clone()
    })
}

/// Makes the st80 icon the application's, for the Dock. A program run
/// outside an application bundle has no icon of its own, and macOS shows a
/// generic one instead. (Alerts still show the generic one unless given the
/// icon themselves, which [`new_alert`] does.)
pub(crate) fn set_app_icon() {
    let (Some(mtm), Some(image)) = (MainThreadMarker::new(), icon()) else {
        return;
    };
    // SAFETY: the image is a valid NSImage, not nil (which the method may
    // not allow), and this is the main thread.
    #[allow(unsafe_code)]
    unsafe {
        NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image));
    }
}

/// Shows the About window: the icon, the name, the version with the git
/// commit in parentheses, and the copyright. It is the system's own About
/// panel; the texts are given here because a program run outside an
/// application bundle has no Info.plist to take them from.
pub(crate) fn show_about() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    // SAFETY: AppKit's constant strings, never changed.
    #[allow(unsafe_code)]
    let (name, version, build, app_icon) = unsafe {
        (
            NSAboutPanelOptionApplicationName,
            NSAboutPanelOptionApplicationVersion,
            NSAboutPanelOptionVersion,
            NSAboutPanelOptionApplicationIcon,
        )
    };
    // AppKit documents this key, but has no constant for it.
    let copyright = NSString::from_str("Copyright");
    let text = |s: &str| -> Retained<AnyObject> { NSString::from_str(s).into() };
    let mut keys = vec![name, version, build, &*copyright];
    let mut values = vec![
        text("Smalltalk-80"),
        text(env!("CARGO_PKG_VERSION")),
        // Empty without git: then no parentheses.
        text(env!("ST80_COMMIT")),
        text("Copyright 2026, Mike Bielser"),
    ];
    if let Some(image) = icon() {
        keys.push(app_icon);
        values.push(image.into());
    }
    let options = NSDictionary::from_retained_objects(&keys, &values);
    // SAFETY: each key has a value of the type AppKit documents for it:
    // an NSImage for the icon, an NSString for the others.
    #[allow(unsafe_code)]
    unsafe {
        NSApplication::sharedApplication(mtm).orderFrontStandardAboutPanelWithOptions(&options);
    }
}

/// Lets a window follow the user's choice for tabs (System Settings >
/// Desktop & Dock > Prefer tabs when opening documents). winit makes a
/// window with a tabbing identifier always prefer tabs; this gives it back
/// the automatic mode, which follows that setting. Call before the window
/// is shown.
pub(crate) fn follow_tab_setting(window: &Window) {
    if let Some(w) = ns_window(window) {
        w.setTabbingMode(NSWindowTabbingMode::Automatic);
    }
}

/// The NSWindow of a winit window.
fn ns_window(window: &Window) -> Option<Retained<NSWindow>> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let view = appkit.ns_view.as_ptr().cast::<NSView>();
    // SAFETY: `ns_view` is the NSView of `window`, a winit window that this
    // thread (the main thread, where the event loop runs) owns and that
    // stays open for the whole call; retaining it keeps it alive after.
    #[allow(unsafe_code)]
    let view = unsafe { Retained::retain(view) }?;
    view.window()
}

/// A new alert with the st80 icon, `title` in bold, `text` (if not empty)
/// below it and `buttons` from right to left, the first the default
/// (Return); a button titled Cancel answers Escape.
fn new_alert(
    mtm: MainThreadMarker,
    style: NSAlertStyle,
    title: &str,
    text: &str,
    buttons: &[&str],
) -> Retained<NSAlert> {
    let alert = NSAlert::new(mtm);
    alert.setAlertStyle(style);
    alert.setMessageText(&NSString::from_str(title));
    if !text.is_empty() {
        alert.setInformativeText(&NSString::from_str(text));
    }
    for b in buttons {
        alert.addButtonWithTitle(&NSString::from_str(b));
    }
    if let Some(image) = icon() {
        // SAFETY: the image is a valid NSImage, not nil.
        #[allow(unsafe_code)]
        unsafe {
            alert.setIcon(Some(&image));
        }
    }
    alert
}

/// Runs `alert` as a sheet on host window `about` if it is open, brought
/// to the front first (in a tab group, its tab), else on the parent window,
/// else as a window of its own, and answers the button chosen.
fn run(mtm: MainThreadMarker, alert: &NSAlert, about: Option<u32>) -> NSModalResponse {
    let asking = about.and_then(|id| {
        WINDOWS.with(|w| {
            w.borrow()
                .iter()
                .find(|(n, _)| *n == id)
                .map(|(_, w)| w.clone())
        })
    });
    if let Some(w) = &asking {
        w.focus_window();
    }
    let parent = asking.or_else(|| PARENT.with(|p| p.borrow().clone()));
    if let Some(window) = parent.as_deref().and_then(ns_window) {
        // As `rfd` does: the sheet's completion handler ends the modal run
        // below with the button's code.
        let done = StackBlock::new(move |response: NSModalResponse| {
            NSApplication::sharedApplication(mtm).stopModalWithCode(response);
        });
        alert.beginSheetModalForWindow_completionHandler(&window, Some(&done));
    }
    alert.runModal()
}

/// Asks `question` with Yes and No (Smalltalk's `confirm:`, primitive 179),
/// on host window `about` if given. Answers true for Yes.
pub fn confirm(question: &str, about: Option<u32>) -> bool {
    let Some(mtm) = MainThreadMarker::new() else {
        return false;
    };
    let alert = new_alert(mtm, NSAlertStyle::Warning, question, "", &["Yes", "No"]);
    run(mtm, &alert, about) == NSAlertFirstButtonReturn
}

/// What to do with unsaved changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuitAnswer {
    Save,
    DontSave,
    Cancel,
}

/// Asks whether to save the image `name` before `doing` ("quitting").
pub fn save_before(name: &str, doing: &str) -> QuitAnswer {
    let Some(mtm) = MainThreadMarker::new() else {
        return QuitAnswer::Cancel;
    };
    let alert = new_alert(
        mtm,
        NSAlertStyle::Warning,
        &format!("Do you want to save the image \u{201c}{name}\u{201d} before {doing}?"),
        "Your changes since the last save are lost if you don\u{2019}t save them.",
        &["Save", "Cancel", "Don\u{2019}t Save"],
    );
    match run(mtm, &alert, None) {
        r if r == NSAlertFirstButtonReturn => QuitAnswer::Save,
        r if r == NSAlertSecondButtonReturn => QuitAnswer::Cancel,
        _ => QuitAnswer::DontSave,
    }
}

/// Tells the user something with an OK button.
pub fn tell(title: &str, text: &str) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let alert = new_alert(mtm, NSAlertStyle::Informational, title, text, &["OK"]);
    run(mtm, &alert, None);
}

/// Asks for a line of text (Smalltalk's `FillInTheBlank`, primitive 181) in
/// an alert with a text field holding `initial`, OK and Cancel, on host
/// window `about` if given. Answers the text, or an empty string for
/// Cancel; `None` if not on the main thread.
pub fn request(prompt: &str, initial: &str, about: Option<u32>) -> Option<String> {
    let mtm = MainThreadMarker::new()?;
    let alert = new_alert(
        mtm,
        NSAlertStyle::Informational,
        prompt,
        "",
        &["OK", "Cancel"],
    );
    let field = NSTextField::textFieldWithString(&NSString::from_str(initial), mtm);
    field.setFrameSize(NSSize::new(300.0, field.frame().size.height));
    alert.setAccessoryView(Some(&field));
    alert.layout();
    // Typing goes to the field, its text selected.
    alert.window().setInitialFirstResponder(Some(&field));
    let response = run(mtm, &alert, about);
    Some(if response == NSAlertFirstButtonReturn {
        field.stringValue().to_string()
    } else {
        String::new()
    })
}

/// The save panel for Save Image As, starting in `dir` with `name`.im.
pub fn save_image_as(dir: &Path, name: &str) -> Option<PathBuf> {
    FileDialog::new()
        .set_title("Save Image As")
        .set_directory(dir)
        .set_file_name(format!("{name}.im"))
        .add_filter("Smalltalk-80 image", &["im"])
        .save_file()
}

/// The open panel for Open Image, starting in `dir`.
pub fn open_image(dir: &Path) -> Option<PathBuf> {
    FileDialog::new()
        .set_title("Open Image")
        .set_directory(dir)
        .add_filter("Smalltalk-80 image", &["im"])
        .pick_file()
}

/// The open panel shown when the program starts without an image and has
/// none to reopen, starting in `dir` if given. Any file can be chosen: the
/// Xerox tape's image is `VirtualImage`, without `.im`.
pub fn choose_image(dir: Option<&Path>) -> Option<PathBuf> {
    // Before the window opens, so the panel and the Dock show the icon.
    set_app_icon();
    let mut panel = FileDialog::new().set_title("Choose a Smalltalk-80 Image");
    if let Some(dir) = dir {
        panel = panel.set_directory(dir);
    }
    panel.pick_file()
}

/// The open panel for a folder (Settings window, Files), starting in `dir`
/// if given.
pub fn choose_folder(dir: Option<&Path>) -> Option<PathBuf> {
    let mut panel = FileDialog::new().set_title("Choose the Folder for Files");
    if let Some(dir) = dir {
        panel = panel.set_directory(dir);
    }
    panel.pick_folder()
}
