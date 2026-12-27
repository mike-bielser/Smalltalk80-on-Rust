//! The Settings window (macOS): the app menu's Settings... (Command-,).
//!
//! A plain AppKit window made here with `objc2-app-kit`: radio buttons,
//! checkboxes and pop-up menus, laid out by hand. Each control sends its
//! action to one [`Target`] object, which notes the control's tag and wakes
//! the event loop; the frame loop (`window.rs`) then takes the changes with
//! [`SettingsWindow::take_changes`], applies them, keeps them in the
//! settings file ([`crate::Prefs`]) and shows the new state with
//! [`SettingsWindow::show`]. Nothing here keeps state of its own besides
//! the controls.
#![allow(unsafe_code)]

use crate::prefs::{IMAGE_FONTS, WINDOW_SIZES};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, NSObject, Sel};
use objc2::{define_class, msg_send, sel, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSBackingStoreType, NSButton, NSControlStateValueOff, NSControlStateValueOn, NSLineBreakMode,
    NSPopUpButton, NSTextAlignment, NSTextField, NSView, NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};
use std::cell::RefCell;
use winit::event_loop::EventLoopProxy;

/// What the window shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct State {
    /// On start: ask for an image (otherwise reopen the last one).
    pub ask_on_start: bool,
    /// Host points per Smalltalk pixel: 1, 2 or 4.
    pub scale: usize,
    pub smooth: bool,
    /// The bitmap families the image has, from `FontFamilies`; empty while
    /// the image has not said (an image without
    /// `smalltalk/HostPreferences.st`), and then the font cannot be chosen.
    pub families: Vec<String>,
    /// The family in use, or [`IMAGE_FONTS`].
    pub font: String,
    pub points: u32,
    /// The key of the default window size ([`WINDOW_SIZES`] or `max`).
    pub window_size: String,
    /// For each of [`WINDOW_SIZES`], whether it fits on the screen.
    pub fits: [bool; 4],
    /// The largest window, in points.
    pub max: (u32, u32),
    pub clipboard: bool,
    pub files: bool,
    /// The folder for files; `None` for the image's folder.
    pub folder: Option<String>,
}

/// Font sizes offered, in points (`HostFonts` keeps 6 to 48).
const POINTS: std::ops::RangeInclusive<u32> = 6..=48;

/// A change made in the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Change {
    AskOnStart(bool),
    Scale(usize),
    Smooth(bool),
    Font(String),
    Points(u32),
    WindowSize(String),
    Clipboard(bool),
    Files(bool),
    /// Choose Folder...: the host shows an open panel.
    ChooseFolder,
    /// Use the Image's Folder.
    ImageFolder,
}

// The controls' tags.
const ASK: isize = 1;
const LAST: isize = 2;
const SCALE_1: isize = 3;
const SCALE_2: isize = 4;
const SCALE_4: isize = 5;
const SMOOTH: isize = 6;
const FONT: isize = 7;
const SIZE: isize = 8;
const WINDOW: isize = 9;
const CLIPBOARD: isize = 10;
const FILES: isize = 11;
const CHOOSE_FOLDER: isize = 12;
const IMAGE_FOLDER: isize = 13;

thread_local! {
    /// Tags of the controls used since the last [`SettingsWindow::take_changes`].
    static USED: RefCell<Vec<isize>> = const { RefCell::new(Vec::new()) };
    /// Wakes the event loop when a control is used.
    static PROXY: RefCell<Option<EventLoopProxy<()>>> = const { RefCell::new(None) };
}

fn used(sender: &NSView) {
    USED.with(|u| u.borrow_mut().push(sender.tag()));
    PROXY.with(|p| {
        if let Some(proxy) = &*p.borrow() {
            let _ = proxy.send_event(());
        }
    });
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and Target does
    // not implement Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "St80SettingsTarget"]
    struct Target;

    impl Target {
        // Radio buttons with the same action in the same view work as one
        // group, so each group has an action of its own.
        #[unsafe(method(onStartChanged:))]
        fn on_start_changed(&self, sender: &NSView) {
            used(sender);
        }

        #[unsafe(method(scaleChanged:))]
        fn scale_changed(&self, sender: &NSView) {
            used(sender);
        }

        #[unsafe(method(changed:))]
        fn changed(&self, sender: &NSView) {
            used(sender);
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's init, on a freshly allocated object.
        unsafe { msg_send![super(this), init] }
    }
}

pub(crate) struct SettingsWindow {
    window: Retained<NSWindow>,
    // Kept: controls hold their target weakly.
    _target: Retained<Target>,
    ask: Retained<NSButton>,
    last: Retained<NSButton>,
    scales: [Retained<NSButton>; 3],
    smooth: Retained<NSButton>,
    font: Retained<NSPopUpButton>,
    size: Retained<NSPopUpButton>,
    window_size: Retained<NSPopUpButton>,
    clipboard: Retained<NSButton>,
    files: Retained<NSButton>,
    folder: Retained<NSTextField>,
    choose_folder: Retained<NSButton>,
    image_folder: Retained<NSButton>,
    /// The families the font pop-up lists now.
    families: Vec<String>,
}

const WIDTH: f64 = 560.0;
const HEIGHT: f64 = 470.0;
/// Where the controls start, right of the labels.
const CONTROLS_X: f64 = 190.0;

impl SettingsWindow {
    /// Makes the window, hidden. `proxy` wakes the event loop when a
    /// control is used.
    pub(crate) fn new(proxy: EventLoopProxy<()>) -> Option<SettingsWindow> {
        let mtm = MainThreadMarker::new()?;
        PROXY.with(|p| *p.borrow_mut() = Some(proxy));
        let target = Target::new(mtm);
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(WIDTH, HEIGHT));
        // SAFETY: a new window, made on the main thread; it is not released
        // when closed, since it is kept here and shown again.
        let window = unsafe {
            let w = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                frame,
                NSWindowStyleMask::Titled | NSWindowStyleMask::Closable,
                NSBackingStoreType::Buffered,
                false,
            );
            w.setReleasedWhenClosed(false);
            w
        };
        window.setTitle(&NSString::from_str("Settings"));
        let view = window.contentView()?;
        let any: &AnyObject = &target;

        // Rows from the top: (y of the row's top) as the window's height
        // minus the distance from the top.
        let row = |from_top: f64| HEIGHT - from_top;
        let label = |text: &str, from_top: f64| {
            let l = NSTextField::labelWithString(&NSString::from_str(text), mtm);
            l.setAlignment(NSTextAlignment::Right);
            l.setFrame(rect(20.0, row(from_top) - 18.0, CONTROLS_X - 30.0, 18.0));
            view.addSubview(&l);
        };
        let button =
            |make: Kind, title: &str, tag: isize, action: Sel, x: f64, from_top: f64, w: f64| {
                let title = NSString::from_str(title);
                // SAFETY: the target is a Target, which answers `action`.
                let b = unsafe {
                    match make {
                        Kind::Radio => NSButton::radioButtonWithTitle_target_action(
                            &title,
                            Some(any),
                            Some(action),
                            mtm,
                        ),
                        Kind::Check => NSButton::checkboxWithTitle_target_action(
                            &title,
                            Some(any),
                            Some(action),
                            mtm,
                        ),
                        Kind::Push => NSButton::buttonWithTitle_target_action(
                            &title,
                            Some(any),
                            Some(action),
                            mtm,
                        ),
                    }
                };
                b.setTag(tag);
                let h = if matches!(make, Kind::Push) {
                    28.0
                } else {
                    18.0
                };
                b.setFrame(rect(x, row(from_top) - h, w, h));
                view.addSubview(&b);
                b
            };
        let pop_up = |tag: isize, from_top: f64, w: f64| {
            // SAFETY: a new pop-up button on the main thread; the target is
            // a Target, which answers changed:.
            let p = unsafe {
                let p = NSPopUpButton::initWithFrame_pullsDown(
                    NSPopUpButton::alloc(mtm),
                    rect(CONTROLS_X - 3.0, row(from_top) - 25.0, w, 25.0),
                    false,
                );
                p.setTarget(Some(any));
                p.setAction(Some(sel!(changed:)));
                p
            };
            p.setTag(tag);
            view.addSubview(&p);
            p
        };

        label("On start:", 24.0);
        let ask = button(
            Kind::Radio,
            "Ask for an image",
            ASK,
            sel!(onStartChanged:),
            CONTROLS_X,
            24.0,
            300.0,
        );
        let last = button(
            Kind::Radio,
            "Reopen the last image",
            LAST,
            sel!(onStartChanged:),
            CONTROLS_X,
            48.0,
            300.0,
        );
        label("Scale pixels:", 84.0);
        let scales = [(SCALE_1, "1"), (SCALE_2, "2"), (SCALE_4, "4")];
        let scales = scales.map(|(tag, title)| {
            let x = CONTROLS_X + 60.0 * (tag - SCALE_1) as f64;
            button(Kind::Radio, title, tag, sel!(scaleChanged:), x, 84.0, 55.0)
        });
        let smooth = button(
            Kind::Check,
            "Smooth Pixels",
            SMOOTH,
            sel!(changed:),
            CONTROLS_X,
            114.0,
            300.0,
        );
        label("Default font:", 150.0);
        let font = pop_up(FONT, 147.0, 260.0);
        label("Default font size:", 186.0);
        let size = pop_up(SIZE, 183.0, 120.0);
        for p in POINTS {
            size.addItemWithTitle(&NSString::from_str(&format!("{p} points")));
        }
        label("Default window size:", 222.0);
        let window_size = pop_up(WINDOW, 219.0, 260.0);
        window_size.setAutoenablesItems(false);
        label("Clipboard:", 258.0);
        let clipboard = button(
            Kind::Check,
            "The image may use the clipboard",
            CLIPBOARD,
            sel!(changed:),
            CONTROLS_X,
            258.0,
            330.0,
        );
        label("Files:", 288.0);
        let files = button(
            Kind::Check,
            "The image may read and write files in this folder:",
            FILES,
            sel!(changed:),
            CONTROLS_X,
            288.0,
            330.0,
        );
        let folder = NSTextField::labelWithString(&NSString::from_str(""), mtm);
        folder.setLineBreakMode(NSLineBreakMode::ByTruncatingMiddle);
        folder.setFrame(rect(
            CONTROLS_X + 18.0,
            row(310.0) - 18.0,
            WIDTH - CONTROLS_X - 38.0,
            18.0,
        ));
        view.addSubview(&folder);
        let choose_folder = button(
            Kind::Push,
            "Choose Folder\u{2026}",
            CHOOSE_FOLDER,
            sel!(changed:),
            CONTROLS_X + 12.0,
            334.0,
            150.0,
        );
        let image_folder = button(
            Kind::Push,
            "Use the Image\u{2019}s Folder",
            IMAGE_FOLDER,
            sel!(changed:),
            CONTROLS_X + 166.0,
            334.0,
            190.0,
        );
        let note = NSTextField::wrappingLabelWithString(
            &NSString::from_str(
                "On start, Scale pixels, Clipboard and Files take effect the next time \
                 Smalltalk-80 starts. The other settings take effect at once; the font \
                 and its size need an image with smalltalk/HostPreferences.st filed in.",
            ),
            mtm,
        );
        note.setFrame(rect(20.0, 20.0, WIDTH - 40.0, 60.0));
        view.addSubview(&note);
        window.center();
        Some(SettingsWindow {
            window,
            _target: target,
            ask,
            last,
            scales,
            smooth,
            font,
            size,
            window_size,
            clipboard,
            files,
            folder,
            choose_folder,
            image_folder,
            families: Vec::new(),
        })
    }

    /// Shows the window in front, with `state`.
    pub(crate) fn open(&mut self, state: &State) {
        self.show(state);
        self.window.makeKeyAndOrderFront(None);
    }

    /// Whether the window is on the screen.
    pub(crate) fn is_open(&self) -> bool {
        self.window.isVisible()
    }

    /// Shows `state` in the controls.
    pub(crate) fn show(&mut self, state: &State) {
        let on = |b: &NSButton, yes: bool| {
            b.setState(if yes {
                NSControlStateValueOn
            } else {
                NSControlStateValueOff
            })
        };
        on(&self.ask, state.ask_on_start);
        on(&self.last, !state.ask_on_start);
        for (b, s) in self.scales.iter().zip([1, 2, 4]) {
            on(b, state.scale == s);
        }
        on(&self.smooth, state.smooth);

        if self.families != state.families || self.font.numberOfItems() == 0 {
            self.families = state.families.clone();
            self.font.removeAllItems();
            for f in &self.families {
                self.font.addItemWithTitle(&NSString::from_str(f));
            }
            self.font.addItemWithTitle(&NSString::from_str(IMAGE_FONTS));
        }
        let known = !state.families.is_empty();
        self.font.setEnabled(known);
        let index = self
            .families
            .iter()
            .position(|f| *f == state.font)
            .unwrap_or(self.families.len());
        self.font.selectItemAtIndex(index as isize);
        self.size.setEnabled(known && state.font != IMAGE_FONTS);
        let p = state.points.clamp(*POINTS.start(), *POINTS.end());
        self.size.selectItemAtIndex((p - POINTS.start()) as isize);

        self.window_size.removeAllItems();
        for (_, name, w, h) in WINDOW_SIZES {
            self.window_size
                .addItemWithTitle(&NSString::from_str(&format!("{name} ({w} \u{d7} {h})")));
        }
        let (w, h) = state.max;
        self.window_size
            .addItemWithTitle(&NSString::from_str(&format!("Maximum ({w} \u{d7} {h})")));
        for (i, fits) in state.fits.iter().enumerate() {
            if let Some(item) = self.window_size.itemAtIndex(i as isize) {
                item.setEnabled(*fits);
            }
        }
        let index = WINDOW_SIZES
            .iter()
            .position(|(k, ..)| *k == state.window_size)
            .unwrap_or(WINDOW_SIZES.len());
        self.window_size.selectItemAtIndex(index as isize);

        on(&self.clipboard, state.clipboard);
        on(&self.files, state.files);
        // Empty for the image's folder: "Use the Image's Folder" is then
        // dimmed. A long path is cut in the middle; the tooltip shows it whole.
        let folder = state.folder.as_deref().unwrap_or("");
        self.folder.setStringValue(&NSString::from_str(folder));
        self.folder
            .setToolTip(state.folder.as_deref().map(NSString::from_str).as_deref());
        self.folder.setEnabled(state.files);
        self.choose_folder.setEnabled(state.files);
        self.image_folder
            .setEnabled(state.files && state.folder.is_some());
    }

    /// The changes made since the last call, in order.
    pub(crate) fn take_changes(&self) -> Vec<Change> {
        let tags = USED.with(|u| std::mem::take(&mut *u.borrow_mut()));
        let checked = |b: &NSButton| b.state() == NSControlStateValueOn;
        tags.into_iter()
            .filter_map(|tag| {
                Some(match tag {
                    ASK => Change::AskOnStart(true),
                    LAST => Change::AskOnStart(false),
                    SCALE_1 => Change::Scale(1),
                    SCALE_2 => Change::Scale(2),
                    SCALE_4 => Change::Scale(4),
                    SMOOTH => Change::Smooth(checked(&self.smooth)),
                    FONT => Change::Font(self.font.titleOfSelectedItem()?.to_string()),
                    SIZE => {
                        let i = u32::try_from(self.size.indexOfSelectedItem()).ok()?;
                        Change::Points(POINTS.start() + i)
                    }
                    WINDOW => {
                        let i = usize::try_from(self.window_size.indexOfSelectedItem()).ok()?;
                        let key = WINDOW_SIZES.get(i).map_or("max", |s| s.0);
                        Change::WindowSize(key.to_string())
                    }
                    CLIPBOARD => Change::Clipboard(checked(&self.clipboard)),
                    FILES => Change::Files(checked(&self.files)),
                    CHOOSE_FOLDER => Change::ChooseFolder,
                    IMAGE_FOLDER => Change::ImageFolder,
                    _ => return None,
                })
            })
            .collect()
    }
}

#[derive(Clone, Copy)]
enum Kind {
    Radio,
    Check,
    Push,
}

fn rect(x: f64, y: f64, w: f64, h: f64) -> NSRect {
    NSRect::new(NSPoint::new(x, y), NSSize::new(w, h))
}

/// The screen's area for windows (without the menu bar and the Dock), in
/// points, if known.
pub(crate) fn usable_area() -> Option<(f64, f64)> {
    let mtm = MainThreadMarker::new()?;
    let screen = objc2_app_kit::NSScreen::mainScreen(mtm)?;
    let size = screen.visibleFrame().size;
    Some((size.width, size.height))
}
