//! Native pop-up menus (macOS only, step W7 of
//! `docs/design/native-windows.md`): Smalltalk's `PopUpMenu`, the yellow-
//! and blue-button menus among them, as an NSMenu at the mouse (primitive
//! 180, `smalltalk/HostMenuBar.st`).
//!
//! The menu is built with `muda` and shown on the Smalltalk window the
//! user works in, the one alerts appear on (`dialogs.rs`). Showing it waits
//! until the user has chosen or dismissed it, and the chosen item comes
//! through `muda`'s menu event handler, which the menu bar sets
//! (`menubar.rs`): it hands items of a pop-up menu, by their ids, to
//! [`chosen`] instead of the menu bar.
//!
//! The menu takes the mouse button's release, so the window never reports
//! it: the frame loop forgets the buttons after a menu ([`take_shown`]),
//! and the VM reports their release to the image.

use muda::{CheckMenuItem, ContextMenu, Menu, MenuItem, PredefinedMenuItem};
use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Ids of pop-up menu items: this, then the item's number.
const ID_PREFIX: &str = "st80-popup-";

/// The item chosen from the menu showing now, 0 for none.
static CHOSEN: AtomicUsize = AtomicUsize::new(0);
/// Whether the menu event handler is set, so that choices arrive.
static HANDLED: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Whether a menu was shown since the frame loop last asked.
    static SHOWN: Cell<bool> = const { Cell::new(false) };
}

/// Called once the menu event handler is set.
pub(crate) fn handler_set() {
    HANDLED.store(true, Ordering::Relaxed);
}

/// Takes a chosen item's id if it belongs to a pop-up menu; answers
/// whether it did.
pub(crate) fn chosen(id: &str) -> bool {
    let Some(n) = id.strip_prefix(ID_PREFIX) else {
        return false;
    };
    if let Ok(n) = n.parse() {
        CHOSEN.store(n, Ordering::Relaxed);
    }
    true
}

/// Whether a menu was shown since the last call.
pub(crate) fn take_shown() -> bool {
    SHOWN.with(|s| s.replace(false))
}

/// Shows `items` as a pop-up menu at the mouse, with a line after each item
/// numbered in `lines`, `heading`, if any, as a dimmed first item, and the
/// item numbered `checked`, if any, with a checkmark.
/// Answers the number of the item chosen (from 1), 0 for none, or `None`
/// if no menu can be shown (no Smalltalk window, or no menu event handler).
pub fn pop_up_menu(
    items: &[String],
    lines: &[usize],
    heading: Option<&str>,
    checked: Option<usize>,
) -> Option<usize> {
    if !HANDLED.load(Ordering::Relaxed) {
        return None;
    }
    let window = crate::dialogs::parent()?;
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
        return None;
    };
    let menu = Menu::new();
    // `muda` reads a single & as a mnemonic marker; && is a plain &.
    let text = |s: &str| s.replace('&', "&&");
    if let Some(h) = heading {
        menu.append(&MenuItem::new(text(h), false, None)).ok()?;
        menu.append(&PredefinedMenuItem::separator()).ok()?;
    }
    for (i, label) in items.iter().enumerate() {
        let n = i + 1;
        let id = format!("{ID_PREFIX}{n}");
        if checked == Some(n) {
            menu.append(&CheckMenuItem::with_id(id, text(label), true, true, None))
                .ok()?;
        } else {
            menu.append(&MenuItem::with_id(id, text(label), true, None))
                .ok()?;
        }
        if lines.contains(&n) {
            menu.append(&PredefinedMenuItem::separator()).ok()?;
        }
    }
    CHOSEN.store(0, Ordering::Relaxed);
    SHOWN.with(|s| s.set(true));
    // SAFETY: `ns_view` is the NSView of `window`, a winit window this
    // thread (the main thread, where the event loop runs) owns and keeps
    // open for the whole call: `window` holds a reference to it.
    #[allow(unsafe_code)]
    unsafe {
        menu.show_context_menu_for_nsview(appkit.ns_view.as_ptr(), None);
    }
    Some(CHOSEN.swap(0, Ordering::Relaxed))
}
