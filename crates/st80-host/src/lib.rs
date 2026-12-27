//! The host side of the `st80-vm` Smalltalk-80 virtual machine: the display
//! window, mouse and keyboard input, the native cursor and the clipboard
//! (see `docs/design/host-integration.md`).
//!
//! The VM crate stays host-independent and free of dependencies. This crate
//! drives it through the interpreter's display and input methods, and
//! answers requests from the image through [`st80_vm::Host`].
//!
//! * [`window`]: the window and its frame loop (`winit` and `softbuffer`).
//! * `extra`: the image's other host windows (primitives 170-176).
//! * `menubar`: the Mac menu bar (primitive 178), macOS only.
//! * `dialogs`: native Mac alerts, a text field alert, and open and save
//!   panels, macOS only.
//! * `popup`: native Mac pop-up menus (primitive 180), macOS only.
//! * `smooth`: optional smoothing of the one-bit forms on the screen.
//! * [`clipboard`]: the host clipboard, plain text.
//! * [`trace`]: the per-frame timing trace (`st80 --trace`).
// Unsafe code only where a window's NSView is handed to `muda` (`popup.rs`)
// or AppKit, to set the application icon (`dialogs.rs`), and for the
// application delegate that receives files opened from Finder (`launch.rs`),
// and the Settings window (`settings_window.rs`).
#![deny(unsafe_code)]

pub mod clipboard;
#[cfg(target_os = "macos")]
pub mod dialogs;
mod extra;
pub mod launch;
#[cfg(target_os = "macos")]
mod menubar;
#[cfg(target_os = "macos")]
pub mod popup;
pub mod prefs;
#[cfg(target_os = "macos")]
mod settings_window;
mod smooth;
pub mod trace;
pub mod window;

pub use clipboard::Clipboard;
pub use launch::Launch;
pub use prefs::{NoPrefs, Prefs};
pub use trace::Trace;
pub use window::{run, IMAGE_NAME, IMAGE_PATH, SMOOTH};
