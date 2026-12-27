//! The Mac menu bar (step W6 of `docs/design/native-windows.md`): the
//! Xerox image's screen menu as native menus, so that the gray display
//! window is not needed once the image asks for the menu bar (primitive
//! 178, `smalltalk/HostMenuBar.st`), and an Image menu to open, save and
//! close images, and a Format menu for the text's font and size
//! (`smalltalk/HostFonts.st`). The Edit menu sends the text being edited the key codes
//! of its commands, as Command-C, -X and -V do.
//!
//! The menus are built with `muda`. A chosen item reaches the frame loop
//! through a channel, and wakes it through the event loop's proxy. The
//! frame loop hands the Smalltalk commands to the image as menu events
//! ([`MenuItem`]) and handles the Image menu and Quit itself, with native
//! dialogs (`dialogs.rs`); the image does the saving. Hide, the Window
//! menu and full screen are the system's own items. The same handler takes
//! the choices from pop-up menus (`popup.rs`).

use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem as Item, PredefinedMenuItem, Submenu};
use st80_vm::MenuItem;
use std::sync::mpsc::{channel, Receiver};
use std::sync::{Arc, Mutex};
use winit::event_loop::EventLoopProxy;

/// What a chosen item asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Choice {
    /// A command for the image.
    Smalltalk(MenuItem),
    /// Quit (Command-Q): asks whether to save first.
    Quit,
    /// Image menu: open another image in place of this one.
    OpenImage,
    /// Image menu: save under the current name, without asking.
    SaveImage,
    /// Image menu: save under a name from the save panel.
    SaveImageAs,
    /// Image menu: quit without saving and without asking.
    CloseImage,
    /// Edit menu: this key code for the text being edited, as Command-C,
    /// -X and -V send (`HostClipboard.st`, `HostMenuBar.st`).
    Key(u8),
    /// Format menu: show the Smalltalk windows smoothed, or not
    /// (`smooth.rs`). The host's own; the image is not told.
    SmoothPixels,
    /// App menu: open the Settings window (`settings_window.rs`).
    Settings,
    /// App menu: show the About window (`dialogs.rs`).
    About,
}

/// Which menu an item is in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum In {
    File,
    Edit,
    Find,
    Format,
    Image,
    Smalltalk,
}

/// A shortcut: a key with modifiers.
type Shortcut = Option<(Code, Modifiers)>;

const CMD: Modifiers = Modifiers::META;
const SHIFT_CMD: Modifiers = Modifiers::META.union(Modifiers::SHIFT);
const OPTION_SHIFT_CMD: Modifiers = SHIFT_CMD.union(Modifiers::ALT);

/// The menus' own items, in order: menu, title, what it does, shortcut,
/// and whether a separator comes before it.
const COMMANDS: [(In, &str, Choice, Shortcut, bool); 23] = [
    (
        In::File,
        "New Workspace",
        Choice::Smalltalk(MenuItem::Workspace),
        Some((Code::KeyN, CMD)),
        false,
    ),
    (
        In::File,
        "File List",
        Choice::Smalltalk(MenuItem::FileList),
        None,
        false,
    ),
    (
        In::Edit,
        "Undo",
        Choice::Key(UNDO),
        Some((Code::KeyZ, CMD)),
        false,
    ),
    (
        In::Edit,
        "Redo",
        Choice::Key(REDO),
        Some((Code::KeyZ, SHIFT_CMD)),
        false,
    ),
    (
        In::Edit,
        "Cut",
        Choice::Key(CUT),
        Some((Code::KeyX, CMD)),
        true,
    ),
    (
        In::Edit,
        "Copy",
        Choice::Key(COPY),
        Some((Code::KeyC, CMD)),
        false,
    ),
    (
        In::Edit,
        "Paste",
        Choice::Key(PASTE),
        Some((Code::KeyV, CMD)),
        false,
    ),
    (
        In::Edit,
        "Paste and Match Style",
        Choice::Key(PASTE),
        Some((Code::KeyV, OPTION_SHIFT_CMD)),
        false,
    ),
    (In::Edit, "Delete", Choice::Key(DELETE), None, false),
    (
        In::Edit,
        "Select All",
        Choice::Key(SELECT_ALL),
        Some((Code::KeyA, CMD)),
        false,
    ),
    (
        In::Find,
        "Find\u{2026}",
        Choice::Key(FIND),
        Some((Code::KeyF, CMD)),
        false,
    ),
    (
        In::Find,
        "Find Next",
        Choice::Key(FIND_NEXT),
        Some((Code::KeyG, CMD)),
        false,
    ),
    (
        In::Format,
        "Choose Font\u{2026}",
        Choice::Smalltalk(MenuItem::ChooseFont),
        Some((Code::KeyT, CMD)),
        false,
    ),
    (
        In::Format,
        "Bigger",
        Choice::Smalltalk(MenuItem::BiggerText),
        Some((Code::Equal, CMD)),
        true,
    ),
    (
        In::Format,
        "Smaller",
        Choice::Smalltalk(MenuItem::SmallerText),
        Some((Code::Minus, CMD)),
        false,
    ),
    (
        In::Image,
        "Open Image\u{2026}",
        Choice::OpenImage,
        Some((Code::KeyO, CMD)),
        false,
    ),
    (
        In::Image,
        "Save Image",
        Choice::SaveImage,
        Some((Code::KeyS, CMD)),
        true,
    ),
    (
        In::Image,
        "Save Image As\u{2026}",
        Choice::SaveImageAs,
        Some((Code::KeyS, SHIFT_CMD)),
        false,
    ),
    (In::Image, "Close Image", Choice::CloseImage, None, true),
    (
        In::Smalltalk,
        "Browser",
        Choice::Smalltalk(MenuItem::Browser),
        Some((Code::KeyB, CMD)),
        false,
    ),
    (
        In::Smalltalk,
        "System Transcript",
        Choice::Smalltalk(MenuItem::Transcript),
        None,
        false,
    ),
    (
        In::Smalltalk,
        "System Workspace",
        Choice::Smalltalk(MenuItem::SystemWorkspace),
        None,
        false,
    ),
    (
        In::Smalltalk,
        "Restore Display",
        Choice::Smalltalk(MenuItem::RestoreDisplay),
        None,
        true,
    ),
];

/// The Edit menu's key codes. Cut (127, the Alto keyboard's Cut), paste
/// (10, its Paste) and copy (2) are the codes Command-X, -V and -C send
/// (`HostClipboard.st`); the others are `HostMenuBar.st`'s own.
const CUT: u8 = 127;
const PASTE: u8 = 10;
const COPY: u8 = 2;
const UNDO: u8 = 3;
const REDO: u8 = 4;
const DELETE: u8 = 5;
const SELECT_ALL: u8 = 6;
const FIND: u8 = 14;
const FIND_NEXT: u8 = 16;

pub(crate) struct MenuBar {
    // Kept for as long as the menu bar is shown.
    _menu: Menu,
    /// The items, and whether each needs an image that uses the menu bar
    /// (enabled only then).
    items: Vec<(Item, Choice, bool)>,
    /// Format menu, Smooth Pixels: checked while smoothing is on.
    smooth: CheckMenuItem,
    chosen: Receiver<MenuId>,
    enabled: bool,
}

impl MenuBar {
    /// Builds the menu bar and makes it the application's. Call once the
    /// event loop runs (from `resumed`).
    /// `smooth_on` checks Smooth Pixels from the start.
    pub(crate) fn install(proxy: EventLoopProxy<()>, smooth_on: bool) -> Result<MenuBar, String> {
        let fail = |e: muda::Error| format!("cannot make the menu bar: {e}");
        let (send, chosen) = channel();
        let proxy = Mutex::new(proxy);
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            // An item of a pop-up menu goes to the menu showing now.
            if crate::popup::chosen(event.id.as_ref()) {
                return;
            }
            let _ = send.send(event.id);
            if let Ok(p) = proxy.lock() {
                let _ = p.send_event(());
            }
        })));
        crate::popup::handler_set();

        let command = |(key, mods): (Code, Modifiers)| Some(Accelerator::new(mods, key));
        let quit = Item::new("Quit Smalltalk-80", true, command((Code::KeyQ, CMD)));
        let settings = Item::new("Settings\u{2026}", true, command((Code::Comma, CMD)));
        let about = Item::new("About Smalltalk-80", true, None);
        let app = Submenu::with_items(
            "Smalltalk-80",
            true,
            &[
                &about,
                &PredefinedMenuItem::separator(),
                &settings,
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::services(None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::hide(None),
                &PredefinedMenuItem::hide_others(None),
                &PredefinedMenuItem::show_all(None),
                &PredefinedMenuItem::separator(),
                &quit,
            ],
        )
        .map_err(fail)?;
        let file = Submenu::new("File", true);
        let edit = Submenu::new("Edit", true);
        let find = Submenu::new("Find", true);
        let format = Submenu::new("Format", true);
        let image = Submenu::new("Image", true);
        let smalltalk = Submenu::new("Smalltalk", true);
        let mut items = vec![
            (quit, Choice::Quit, false),
            (settings, Choice::Settings, false),
            (about, Choice::About, false),
        ];
        for (menu, title, choice, key, separated) in COMMANDS {
            // Opening and closing work for any image; the rest needs an
            // image that uses the menu bar.
            let needs_image = !matches!(choice, Choice::OpenImage | Choice::CloseImage);
            let entry = Item::new(title, !needs_image, key.and_then(command));
            let into = match menu {
                In::File => &file,
                In::Edit => &edit,
                In::Find => &find,
                In::Format => &format,
                In::Image => &image,
                In::Smalltalk => &smalltalk,
            };
            if separated {
                into.append(&PredefinedMenuItem::separator())
                    .map_err(fail)?;
            }
            into.append(&entry).map_err(fail)?;
            items.push((entry, choice, needs_image));
        }
        file.append_items(&[
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::close_window(None),
        ])
        .map_err(fail)?;
        // Works for any image: the host does it.
        let smooth = CheckMenuItem::new("Smooth Pixels", true, smooth_on, None);
        format
            .append_items(&[&PredefinedMenuItem::separator(), &smooth])
            .map_err(fail)?;
        edit.append_items(&[&PredefinedMenuItem::separator(), &find])
            .map_err(fail)?;
        let window = Submenu::with_items(
            "Window",
            true,
            &[
                &PredefinedMenuItem::minimize(None),
                &PredefinedMenuItem::zoom(None),
                &PredefinedMenuItem::fullscreen(None),
                &PredefinedMenuItem::separator(),
                &PredefinedMenuItem::bring_all_to_front(None),
            ],
        )
        .map_err(fail)?;
        let menu = Menu::with_items(&[&app, &file, &edit, &format, &image, &smalltalk, &window])
            .map_err(fail)?;
        menu.init_for_nsapp();
        window.set_as_windows_menu_for_nsapp();
        Ok(MenuBar {
            _menu: menu,
            items,
            smooth,
            chosen,
            enabled: false,
        })
    }

    /// Enables the items that need an image that uses the menu bar.
    pub(crate) fn enable(&mut self, on: bool) {
        if on != self.enabled {
            self.enabled = on;
            for (entry, _, needs_image) in &self.items {
                if *needs_image {
                    entry.set_enabled(on);
                }
            }
        }
    }

    /// Checks Smooth Pixels or not. (Choosing it checks it or not by
    /// itself; this keeps it in step with the windows.)
    pub(crate) fn set_smooth(&self, on: bool) {
        self.smooth.set_checked(on);
    }

    /// The next item chosen since the last call, if any.
    pub(crate) fn next_choice(&self) -> Option<Choice> {
        loop {
            let id = self.chosen.try_recv().ok()?;
            if *self.smooth.id() == id {
                return Some(Choice::SmoothPixels);
            }
            if let Some((_, choice, _)) = self.items.iter().find(|(e, _, _)| *e.id() == id) {
                return Some(*choice);
            }
        }
    }
}
