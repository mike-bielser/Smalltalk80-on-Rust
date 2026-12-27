//! Host windows (primitives 170-176 and 178-182, used by
//! `smalltalk/HostWindows.st` and `smalltalk/HostMenuBar.st`;
//! unused by the Xerox image): extra windows on the host's screen, each
//! showing one Form of the image.
//!
//! The VM only keeps the list: which windows the image asked for, the form
//! and title of each, which ones changed since the host last drew them, and
//! the events the host reported for them. The host program opens, draws and
//! closes the real windows to match (`st80-host` does this once a frame),
//! and reports input, resizing and close requests back with
//! [`Interpreter::post_window_event`]. The image reads the events with
//! primitive 174, woken by the semaphore it registered with primitive 175.
//!
//! A window can instead feed the image's ordinary input (primitive 176):
//! then the host reports its mouse and keys as input words, in the window's
//! form coordinates, as it does for the display window, and only close
//! requests, resizing and focus come as window events. The display window
//! itself is window 0 for focus events, posted only once the image has
//! registered the window semaphore.
//!
//! With primitive 178 the image asks for the host's menu bar instead of
//! the display window (step W6 of `docs/design/native-windows.md`): the
//! host hides the display window, and reports each choice from the menu
//! bar as a menu event for window 0 ([`Interpreter::post_menu_choice`]).
//!
//! Primitive 179 asks a yes-or-no question in a dialog of the host's own
//! ([`crate::Host::confirm`]), for Smalltalk's `confirm:`, and primitive
//! 180 shows a pop-up menu of the host's own ([`crate::Host::pop_up_menu`])
//! for Smalltalk's `PopUpMenu` (step W7). Primitive 181 asks for a line
//! of text in a dialog of the host's ([`crate::Host::request`]), for
//! Smalltalk's `FillInTheBlank`. Primitive 182 names the window the next
//! question is about, so that the host can ask on that window, and
//! primitive 186 the item of the next pop-up menu to show checked.
//!
//! A form shown in a window is drawn on by the image as usual; `copyBits`
//! into it marks the window changed. The host only ever reads the forms.
//!
//! The list is not saved in a snapshot: after a restart it is empty, and the
//! image opens its windows again.

use crate::clipboard::{image_to_text, text_to_image};
use crate::interpreter::{Interpreter, VmResult};
use crate::io::{FormView, MouseButton};
use crate::memory::Body;
use crate::oop::{self, int_oop, int_value, is_int, Oop};
use std::collections::VecDeque;

/// Most host windows open at once.
pub const MAX_WINDOWS: usize = 32;
/// Most events waiting for the image; later ones are dropped.
pub const MAX_WINDOW_EVENTS: usize = 256;
/// Longest window title kept, in bytes.
pub const MAX_TITLE_BYTES: usize = 200;
/// Longest question kept for a confirmation dialog, in bytes.
pub const MAX_QUESTION_BYTES: usize = 1000;
/// The most items a host pop-up menu shows (primitive 180).
pub const MAX_MENU_ITEMS: usize = 100;
/// Largest form a window shows, in pixels either way.
pub const MAX_WINDOW_SIDE: i32 = 4096;

/// What happened in a host window, as the image reads it: the first element
/// of the event array is the kind's number (see [`WindowEvent::words`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEvent {
    /// 1: the user asked to close the window (its close button). The window
    /// stays open until the image closes it.
    CloseRequested,
    /// 2: the window's inside is now this many form pixels wide and high.
    /// The window keeps showing the old form, stretched, until the image
    /// gives it one of the new size (primitive 173).
    Resized { width: i32, height: i32 },
    /// 3: the pointer moved to this point of the form.
    MouseMoved { x: i32, y: i32 },
    /// 4 and 5: a mouse button went down or up at this point: 1 red (left),
    /// 2 yellow (right), 3 blue (middle).
    Button {
        button: i32,
        down: bool,
        x: i32,
        y: i32,
    },
    /// 6: a character was typed (a code the image's fonts show, or 8
    /// backspace, 13 return).
    Key { code: i32 },
    /// 7: the window became the active one (1) or stopped being it (0).
    Focus { active: bool },
    /// 8: an item of the host's menu bar was chosen, by its number (see
    /// [`MenuItem`]). Always for window 0.
    Menu { item: i32 },
}

/// The items of the host's menu bar that the image carries out, by the
/// number a menu event gives them: the screen menu's commands of the Xerox
/// image (`ScreenController`), less the project ones, and saving. The host
/// handles the rest of its menu bar itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    RestoreDisplay = 1,
    FileList = 2,
    Browser = 3,
    Workspace = 4,
    Transcript = 5,
    SystemWorkspace = 6,
    /// Save the image under the name the host gives as its "ImageName"
    /// setting, without asking.
    Save = 7,
    /// Quit without saving.
    Quit = 8,
    /// Save as for [`MenuItem::Save`], then quit.
    SaveAndQuit = 9,
    /// Format menu (`HostFonts.st`): the text one point larger.
    BiggerText = 10,
    /// Format menu: the text one point smaller.
    SmallerText = 11,
    /// Format menu: choose the font family of the text.
    ChooseFont = 12,
    /// The host changed settings the image follows (Settings window): read
    /// them again (`smalltalk/HostPreferences.st`).
    ApplySettings = 13,
}

impl WindowEvent {
    /// The event's kind and its three values, as the image reads them.
    pub fn words(self) -> [i32; 4] {
        match self {
            WindowEvent::CloseRequested => [1, 0, 0, 0],
            WindowEvent::Resized { width, height } => [2, width, height, 0],
            WindowEvent::MouseMoved { x, y } => [3, x, y, 0],
            WindowEvent::Button { button, down, x, y } => [if down { 4 } else { 5 }, button, x, y],
            WindowEvent::Key { code } => [6, code, 0, 0],
            WindowEvent::Focus { active } => [7, active as i32, 0, 0],
            WindowEvent::Menu { item } => [8, item, 0, 0],
        }
    }
}

struct Window {
    id: u32,
    form: Oop,
    title: String,
    changed: bool,
    /// Whether its mouse and keys go to the image's input words.
    input: bool,
}

pub(crate) struct Windows {
    list: Vec<Window>,
    next_id: u32,
    /// Window number and event, oldest first.
    events: VecDeque<(u32, WindowEvent)>,
    /// Signalled once for each event posted (primitive 175).
    pub(crate) semaphore: Oop,
    /// Whether the image asked for the menu bar instead of the display
    /// window (primitive 178).
    menu_bar: bool,
    /// Whether the host has a menu bar to offer ([`Interpreter::set_has_menu_bar`]).
    has_menu_bar: bool,
    /// The window the next question is about (primitive 182), taken by the
    /// question (primitives 179 and 181).
    asking: Option<u32>,
    /// The item the next pop-up menu shows checked (primitive 186), taken
    /// by the menu (primitive 180).
    checked: Option<usize>,
}

impl Default for Windows {
    fn default() -> Self {
        Windows {
            list: Vec::new(),
            next_id: 0,
            events: VecDeque::new(),
            // None registered yet.
            semaphore: oop::NIL,
            menu_bar: false,
            has_menu_bar: false,
            asking: None,
            checked: None,
        }
    }
}

impl Windows {
    /// The forms of the open windows and the semaphore: garbage collector
    /// roots.
    pub(crate) fn roots(&self) -> impl Iterator<Item = Oop> + '_ {
        self.list
            .iter()
            .map(|w| w.form)
            .chain(std::iter::once(self.semaphore))
    }

    fn get_mut(&mut self, id: u32) -> Option<&mut Window> {
        self.list.iter_mut().find(|w| w.id == id)
    }
}

/// One open host window, as the host sees it.
pub struct WindowInfo<'a> {
    pub id: u32,
    pub title: &'a str,
}

impl Interpreter {
    /// The host windows the image has open, in the order it opened them.
    pub fn host_windows(&self) -> Vec<WindowInfo<'_>> {
        self.windows
            .list
            .iter()
            .map(|w| WindowInfo {
                id: w.id,
                title: &w.title,
            })
            .collect()
    }

    /// The form host window `id` shows, if it is open and the form is
    /// usable.
    pub fn window_form(&self, id: u32) -> Option<FormView<'_>> {
        let w = self.windows.list.iter().find(|w| w.id == id)?;
        self.form_view_of(w.form)
    }

    /// Whether host window `id`'s mouse and keys go to the image's input
    /// words (primitive 176) rather than its window events.
    pub fn window_input(&self, id: u32) -> bool {
        self.windows.list.iter().any(|w| w.id == id && w.input)
    }

    /// Reports that the display window became the active window or stopped
    /// being it, as a focus event for window 0. Dropped until the image has
    /// registered the window semaphore (primitive 175), so an image that
    /// does not use host windows never gets these.
    pub fn post_display_focus(&mut self, active: bool) {
        if self.windows.semaphore == oop::NIL || self.windows.events.len() >= MAX_WINDOW_EVENTS {
            return;
        }
        self.post_display_event(WindowEvent::Focus { active });
    }

    fn post_display_event(&mut self, event: WindowEvent) {
        self.windows.events.push_back((0, event));
        self.io_not_idle();
        let sema = self.windows.semaphore;
        self.signal_semaphore_async(sema);
    }

    /// Whether the image asked for the host's menu bar in place of the
    /// display window (primitive 178): the host then hides the display
    /// window and reports menu choices with [`Self::post_menu_choice`].
    pub fn menu_bar(&self) -> bool {
        self.windows.menu_bar
    }

    /// Tells the VM whether the host has a menu bar to offer in place of
    /// the display window; without one, primitive 178 fails.
    pub fn set_has_menu_bar(&mut self, has: bool) {
        self.windows.has_menu_bar = has;
        if !has {
            self.windows.menu_bar = false;
        }
    }

    /// Reports that `item` of the host's menu bar was chosen, as a menu
    /// event for window 0. Dropped unless the image asked for the menu bar
    /// and registered the window semaphore.
    pub fn post_menu_choice(&mut self, item: MenuItem) {
        if !self.windows.menu_bar
            || self.windows.semaphore == oop::NIL
            || self.windows.events.len() >= MAX_WINDOW_EVENTS
        {
            return;
        }
        self.post_display_event(WindowEvent::Menu { item: item as i32 });
    }

    /// Whether host window `id`'s form changed since the last call (drawn on
    /// with `copyBits`, replaced, or the window just opened).
    pub fn take_window_changed(&mut self, id: u32) -> bool {
        self.windows
            .get_mut(id)
            .is_some_and(|w| std::mem::take(&mut w.changed))
    }

    /// Reports an event in host window `id`. Events for windows the image
    /// has closed are dropped, and so are events beyond
    /// [`MAX_WINDOW_EVENTS`] waiting.
    pub fn post_window_event(&mut self, id: u32, event: WindowEvent) {
        if self.windows.list.iter().all(|w| w.id != id)
            || self.windows.events.len() >= MAX_WINDOW_EVENTS
        {
            return;
        }
        self.windows.events.push_back((id, event));
        self.io_not_idle();
        let sema = self.windows.semaphore;
        self.signal_semaphore_async(sema);
    }

    /// Marks the windows showing a form whose bitmap is `bits` as changed
    /// (called after `copyBits` changed `bits`).
    pub(crate) fn window_bits_changed(&mut self, bits: Oop) {
        if self.windows.list.is_empty() {
            return;
        }
        for i in 0..self.windows.list.len() {
            let form = self.windows.list[i].form;
            if matches!(self.form_fields_of(form), Some((b, _, _)) if b == bits) {
                self.windows.list[i].changed = true;
            }
        }
    }

    pub(crate) fn primitive_windows(&mut self, index: usize) -> VmResult<bool> {
        match index {
            170 => {
                // primOpenWindow: aForm title: aString, answering its number.
                if self.windows.list.len() >= MAX_WINDOWS {
                    return Ok(false);
                }
                let form = self.stack_value(1)?;
                let Some(title) = self.title_at(0)? else {
                    return Ok(false);
                };
                if !self.window_form_ok(form) {
                    return Ok(false);
                }
                self.windows.next_id = self.windows.next_id.wrapping_add(1).max(1);
                let id = self.windows.next_id;
                let Some(answer) = int_oop(id as i32) else {
                    return Ok(false);
                };
                self.windows.list.push(Window {
                    id,
                    form,
                    title,
                    changed: true,
                    input: false,
                });
                self.finish(3, answer)
            }
            171 => {
                // primCloseWindow: anInteger
                let Some(id) = self.window_id_at(0)? else {
                    return Ok(false);
                };
                self.windows.list.retain(|w| w.id != id);
                self.windows.events.retain(|(w, _)| *w != id);
                self.finish(2, oop::TRUE)
            }
            172 => {
                // primWindow: anInteger title: aString
                let Some(id) = self.window_id_at(1)? else {
                    return Ok(false);
                };
                let Some(title) = self.title_at(0)? else {
                    return Ok(false);
                };
                if let Some(w) = self.windows.get_mut(id) {
                    w.title = title;
                }
                self.finish(3, oop::TRUE)
            }
            173 => {
                // primWindow: anInteger form: aForm
                let Some(id) = self.window_id_at(1)? else {
                    return Ok(false);
                };
                let form = self.stack_value(0)?;
                if !self.window_form_ok(form) {
                    return Ok(false);
                }
                if let Some(w) = self.windows.get_mut(id) {
                    w.form = form;
                    w.changed = true;
                }
                self.finish(3, oop::TRUE)
            }
            174 => {
                // primNextWindowEvent: anArray, filling in the window's
                // number, the kind and three values; false if none waits.
                let array = self.stack_value(0)?;
                if is_int(array)
                    || self.mem.class_of(array)? != oop::CLASS_ARRAY
                    || self.mem.length_of(array)? < 5
                {
                    return Ok(false);
                }
                let Some((id, event)) = self.windows.events.pop_front() else {
                    return self.finish(2, oop::FALSE);
                };
                let [kind, a, b, c] = event.words();
                for (i, v) in [id as i32, kind, a, b, c].into_iter().enumerate() {
                    let v = int_oop(v).unwrap_or(oop::ZERO);
                    self.mem.store_pointer(array, i, v)?;
                }
                self.finish(2, oop::TRUE)
            }
            175 => {
                // primWindowSemaphore: aSemaphore (or nil)
                let s = self.stack_value(0)?;
                if !self.is_semaphore_or_nil(s)? {
                    return Ok(false);
                }
                // Events already waiting get their signals on the new one.
                if s != self.windows.semaphore && s != oop::NIL {
                    for _ in 0..self.windows.events.len() {
                        self.signal_semaphore_async(s);
                    }
                }
                self.windows.semaphore = s;
                self.finish(2, oop::TRUE)
            }
            176 => {
                // primWindow: anInteger input: aBoolean
                let Some(id) = self.window_id_at(1)? else {
                    return Ok(false);
                };
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                // Fails for a window that is not open, which tells the image
                // that a restart closed its windows.
                let Some(w) = self.windows.get_mut(id) else {
                    return Ok(false);
                };
                w.input = v == oop::TRUE;
                self.finish(3, oop::TRUE)
            }
            179 => {
                // primConfirm: aString, answering the user's yes or no from
                // a dialog of the host's (fails without one).
                let Some(question) =
                    self.printable_string(self.stack_value(0)?, MAX_QUESTION_BYTES)?
                else {
                    return Ok(false);
                };
                let window = self.windows.asking.take();
                let Some(yes) = self.io.host.confirm(&question, window) else {
                    return Ok(false);
                };
                self.finish(2, if yes { oop::TRUE } else { oop::FALSE })
            }
            180 => {
                // primPopUp: labelString lines: lineArray heading: aString,
                // answering the number of the item chosen from a pop-up menu
                // of the host's, 0 for none (fails without one).
                let Some(labels) = self.printable_lines(self.stack_value(2)?)? else {
                    return Ok(false);
                };
                if labels.is_empty() || labels.len() > MAX_MENU_ITEMS {
                    return Ok(false);
                }
                let lines_oop = self.stack_value(1)?;
                let mut lines = Vec::new();
                if lines_oop != oop::NIL {
                    if is_int(lines_oop) || self.mem.class_of(lines_oop)? != oop::CLASS_ARRAY {
                        return Ok(false);
                    }
                    let Body::Pointers(items) = &self.mem.get(lines_oop)?.body else {
                        return Ok(false);
                    };
                    for &line in items.iter().take(MAX_MENU_ITEMS) {
                        if !is_int(line) {
                            return Ok(false);
                        }
                        // A line after the last item draws nothing.
                        match usize::try_from(int_value(line)) {
                            Ok(n) if (1..labels.len()).contains(&n) => lines.push(n),
                            _ => {}
                        }
                    }
                }
                let heading_oop = self.stack_value(0)?;
                let heading = if heading_oop == oop::NIL {
                    None
                } else {
                    let Some(h) = self.printable_string(heading_oop, MAX_TITLE_BYTES)? else {
                        return Ok(false);
                    };
                    Some(h)
                };
                let checked = self
                    .windows
                    .checked
                    .take()
                    .filter(|n| (1..=labels.len()).contains(n));
                let Some(chosen) =
                    self.io
                        .host
                        .pop_up_menu(&labels, &lines, heading.as_deref(), checked)
                else {
                    return Ok(false);
                };
                // The menu took the button's release: report it, so that
                // the image does not see the button still down and open the
                // menu again.
                for button in [MouseButton::Red, MouseButton::Yellow, MouseButton::Blue] {
                    self.mouse_button(button, false);
                }
                let chosen = if chosen <= labels.len() { chosen } else { 0 };
                self.finish(4, int_oop(chosen as i32).unwrap_or(oop::ZERO))
            }
            181 => {
                // primRequest: aString initialAnswer: anotherString,
                // answering what the user typed in a text field of the
                // host's (fails without one).
                let Some(prompt) = self.host_text(self.stack_value(1)?, MAX_QUESTION_BYTES)? else {
                    return Ok(false);
                };
                let Some(initial) = self.host_text(self.stack_value(0)?, MAX_QUESTION_BYTES)?
                else {
                    return Ok(false);
                };
                let window = self.windows.asking.take();
                let Some(answer) = self.io.host.request(&prompt, &initial, window) else {
                    return Ok(false);
                };
                let mut bytes = text_to_image(&answer).unwrap_or_default();
                bytes.truncate(MAX_QUESTION_BYTES);
                let s = self.allocate(oop::CLASS_STRING, Body::Bytes(bytes), &[])?;
                self.finish(3, s)
            }
            182 => {
                // primAskAbout: anInteger (or nil): the host window the next
                // question (primitive 179 or 181) is about, so that the host
                // can ask on that window.
                let v = self.stack_value(0)?;
                self.windows.asking = if v == oop::NIL {
                    None
                } else if is_int(v) && int_value(v) > 0 {
                    Some(int_value(v) as u32)
                } else {
                    return Ok(false);
                };
                self.finish(2, oop::TRUE)
            }
            186 => {
                // primPopUpCheck: anInteger (or nil): the item of the next
                // pop-up menu (primitive 180) to show checked, as the
                // current choice.
                let v = self.stack_value(0)?;
                self.windows.checked = if v == oop::NIL {
                    None
                } else if is_int(v) && int_value(v) > 0 {
                    Some(int_value(v) as usize)
                } else {
                    return Ok(false);
                };
                self.finish(2, oop::TRUE)
            }
            178 => {
                // primMenuBar: aBoolean, answering whether the host has a
                // menu bar (fails without one, so the image keeps its screen
                // menu).
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                if !self.windows.has_menu_bar {
                    return Ok(false);
                }
                self.windows.menu_bar = v == oop::TRUE;
                self.finish(2, oop::TRUE)
            }
            _ => Ok(false),
        }
    }

    /// The bytes of `v`, a String, as text with every character that is not
    /// printable ASCII made a space, cut to `max` bytes; `None` if `v` is no
    /// String.
    fn printable_string(&self, v: Oop, max: usize) -> VmResult<Option<String>> {
        if is_int(v) || self.mem.class_of(v)? != oop::CLASS_STRING {
            return Ok(None);
        }
        let Body::Bytes(b) = &self.mem.get(v)?.body else {
            return Ok(None);
        };
        Ok(Some(
            b.iter()
                .take(max)
                .map(|&c| match c {
                    b' '..=b'~' => c as char,
                    _ => ' ',
                })
                .collect(),
        ))
    }

    /// `v`, a String, as host text (carriage returns as line feeds), cut to
    /// `max` bytes; `None` if `v` is no String.
    fn host_text(&self, v: Oop, max: usize) -> VmResult<Option<String>> {
        if is_int(v) || self.mem.class_of(v)? != oop::CLASS_STRING {
            return Ok(None);
        }
        let Body::Bytes(b) = &self.mem.get(v)?.body else {
            return Ok(None);
        };
        Ok(Some(image_to_text(&b[..b.len().min(max)])))
    }

    /// The lines of `v`, a String with a carriage return after each line but
    /// the last (a pop-up menu's labels), as printable text, each cut to
    /// [`MAX_TITLE_BYTES`]; `None` if `v` is no String.
    fn printable_lines(&self, v: Oop) -> VmResult<Option<Vec<String>>> {
        if is_int(v) || self.mem.class_of(v)? != oop::CLASS_STRING {
            return Ok(None);
        }
        let Body::Bytes(b) = &self.mem.get(v)?.body else {
            return Ok(None);
        };
        Ok(Some(
            b.split(|&c| c == b'\r')
                .take(MAX_MENU_ITEMS + 1)
                .map(|line| {
                    line.iter()
                        .take(MAX_TITLE_BYTES)
                        .map(|&c| match c {
                            b' '..=b'~' => c as char,
                            _ => ' ',
                        })
                        .collect()
                })
                .collect(),
        ))
    }

    /// The window number at stack `offset`, if it is a positive SmallInteger.
    /// A number of a window that is not open is accepted (closing it or
    /// changing it does nothing), so that the image can forget windows a
    /// restart closed.
    fn window_id_at(&self, offset: usize) -> VmResult<Option<u32>> {
        let v = self.stack_value(offset)?;
        Ok((is_int(v) && int_value(v) > 0).then(|| int_value(v) as u32))
    }

    /// The String at stack `offset`, printable ASCII kept, other bytes as
    /// `?`, cut at [`MAX_TITLE_BYTES`].
    fn title_at(&self, offset: usize) -> VmResult<Option<String>> {
        let v = self.stack_value(offset)?;
        if is_int(v) || self.mem.class_of(v)? != oop::CLASS_STRING {
            return Ok(None);
        }
        Ok(match &self.mem.get(v)?.body {
            Body::Bytes(b) => Some(
                b.iter()
                    .take(MAX_TITLE_BYTES)
                    .map(|&c| {
                        if (b' '..=b'~').contains(&c) {
                            c as char
                        } else {
                            '?'
                        }
                    })
                    .collect(),
            ),
            _ => None,
        })
    }

    /// Whether `form` is a usable Form no larger than [`MAX_WINDOW_SIDE`]
    /// either way and not empty.
    fn window_form_ok(&self, form: Oop) -> bool {
        self.form_view_of(form).is_some_and(|f| {
            (1..=MAX_WINDOW_SIDE as usize).contains(&f.width)
                && (1..=MAX_WINDOW_SIDE as usize).contains(&f.height)
        })
    }
}
