//! The `Host` trait: what the VM asks of the program it runs in while the
//! image is running.
//!
//! The VM talks to its host in two directions:
//!
//! * **Display and input** go through methods on [`Interpreter`]: the host
//!   reads the display and cursor forms (`Interpreter::display`, `cursor`,
//!   `cursor_location`, `take_display_changed`) and pushes mouse and
//!   keyboard input in (`mouse_moved`, `mouse_button`, `key_code`,
//!   `type_char`), between calls to `Interpreter::run`. The host decides
//!   when; the VM never waits for it.
//! * **Requests from the image** come in the middle of a primitive and need
//!   an answer at once. Those go through this trait. Every method has a
//!   default that offers nothing, which makes the primitive fail, so the
//!   image falls back to its own Smalltalk code.
//!
//! Host windows (`docs/design/host-integration.md`, part 3) will add
//! methods here.
//!
//! Host files are not part of this trait: they stay in the VM
//! ([`crate::HostFiles`]), confined to one directory, so that a host
//! cannot widen what the image may reach by accident.
//!
//! [`Interpreter`]: crate::Interpreter

/// Services a host program offers the image. See the module documentation.
pub trait Host {
    /// The host's current offset from UTC, in minutes east of UTC, daylight
    /// saving time included (primitive 162). Asked each time the image wants
    /// it, so a change to or from daylight saving time is followed. `None`
    /// makes the primitive fail and the image uses its own time zone
    /// constants.
    fn utc_offset_minutes(&mut self) -> Option<i32> {
        None
    }

    /// The text on the host's clipboard (primitive 166), or `None` if there
    /// is none or the host offers no clipboard. The VM converts it for the
    /// image (see [`crate::clipboard`]).
    fn clipboard_text(&mut self) -> Option<String> {
        None
    }

    /// Puts `text` on the host's clipboard (primitive 167). Answers whether
    /// it did.
    fn set_clipboard_text(&mut self, _text: &str) -> bool {
        false
    }

    /// Asks the user `question` with a yes and a no button, in a dialog of
    /// the host's own (primitive 179, Smalltalk's `confirm:`). `window` is
    /// the host window the question is about, if the image named one
    /// (primitive 182). Answers the choice, or `None` if
    /// the host has no such dialog.
    fn confirm(&mut self, _question: &str, _window: Option<u32>) -> Option<bool> {
        None
    }

    /// Asks the user for a line of text with `prompt`, in a dialog of the
    /// host's own with a text field holding `initial` (primitive 181,
    /// Smalltalk's `FillInTheBlank`). Answers what the user typed, an empty
    /// string if they cancelled, or `None` if the host has no such dialog.
    /// `window` as for [`Host::confirm`].
    fn request(&mut self, _prompt: &str, _initial: &str, _window: Option<u32>) -> Option<String> {
        None
    }

    /// Shows a pop-up menu of the host's own at the mouse (primitive 180,
    /// Smalltalk's `PopUpMenu`): `items` in order, a line after each item
    /// numbered in `lines` (counted from 1), and `heading`, if any, above
    /// them. Waits for the user's choice and answers its number, counted
    /// from 1, or 0 if none was chosen; `None` if the host has no such menus.
    fn pop_up_menu(
        &mut self,
        _items: &[String],
        _lines: &[usize],
        _heading: Option<&str>,
        _checked: Option<usize>,
    ) -> Option<usize> {
        None
    }
}

/// A host that offers nothing: every primitive that asks the host fails.
/// The interpreter starts with this one.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHost;

impl Host for NoHost {}
