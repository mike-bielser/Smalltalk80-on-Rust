//! Input, clocks, cursor and display (Blue Book chapter 29, primitives
//! 90-102), the host's offset from UTC (primitive 162), and the interface a
//! host program uses to drive them.
//!
//! The VM itself has no window: a host (the `st80-host` crate) reads the
//! display and cursor forms through `Interpreter::display` and
//! `Interpreter::cursor`, and feeds mouse and keyboard events in through
//! `Interpreter::mouse_moved`, `mouse_button`, `key_code` and `type_char`.
//! Requests from the image that need an answer from the host go through the
//! [`Host`](crate::Host) trait.
//!
//! Input reaches the image as a queue of 16-bit words, one Semaphore signal
//! per word (`primInputSemaphore:` and `primInputWord`). The word layout and
//! codes below are the ones the Xerox image's `InputState` decodes (in
//! `Smalltalk-80.sources`, `InputState>>run`, `nextEvent:with:`,
//! `keyAt:put:` and `InputState class>>initialize`):
//!
//! * type in the top 4 bits, parameter in the low 12;
//! * type 1: mouse x, type 2: mouse y;
//! * type 3: key or button down, type 4: key or button up;
//! * type 0 (delta time) and type 5 (absolute time) carry time stamps. The
//!   image keeps them only for `InputState>>currentTime`, which nothing in
//!   the image calls, so this VM does not send them.
//! * Codes below 128 are characters, which the image maps through its own
//!   keyboard table, so the host sends the character it wants typed.
//!   128 + n is mouse or keyset bit n: blue = 128, yellow = 129, red = 130
//!   (`InputSensor>>blueButtonPressed` tests `buttons = 1`, yellow `= 2`,
//!   red `= 4`). Left shift is 136, right shift 137, control 138, lock 139.

use crate::bitblt::{self, FormBits, Params};
use crate::host::{Host, NoHost};
use crate::interpreter::{Interpreter, VmResult};
use crate::memory::Body;
use crate::oop::{self, idx, int_oop, int_value, is_int, Oop};
use std::collections::VecDeque;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

/// Seconds from 1 January 1901 (the Smalltalk-80 epoch) to 1 January 1970.
const SMALLTALK_EPOCH_OFFSET: u64 = 2_177_452_800;
/// Input words kept when the image does not read them; newer ones are dropped.
const MAX_INPUT_WORDS: usize = 4096;
/// Bytecodes between checks of the millisecond timer.
const TIMER_CHECK_INTERVAL: u32 = 1000;
/// Mouse polls in a row, with no input and no drawing on the display in
/// between, after which the image counts as idle (see `Interpreter::is_idle`).
const IDLE_POLLS: u32 = 64;

pub const KEY_LEFT_SHIFT: u16 = 136;
pub const KEY_RIGHT_SHIFT: u16 = 137;
pub const KEY_CONTROL: u16 = 138;
pub const KEY_LOCK: u16 = 139;

/// Smalltalk-80 mouse buttons, named by colour as in the book.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    /// Select; usually the left button.
    Red,
    /// Text and list menus; usually the middle button.
    Yellow,
    /// Window menu; usually the right button.
    Blue,
}

impl MouseButton {
    fn code(self) -> u16 {
        match self {
            MouseButton::Blue => 128,
            MouseButton::Yellow => 129,
            MouseButton::Red => 130,
        }
    }
}

// Field indices (from the class definitions in Smalltalk-80.sources).
const FORM_BITS: usize = 0;
const FORM_WIDTH: usize = 1;
const FORM_HEIGHT: usize = 2;
const FORM_OFFSET: usize = 3;
const BITBLT_DEST_FORM: usize = 0;
const BITBLT_SOURCE_FORM: usize = 1;
const BITBLT_HALFTONE_FORM: usize = 2;
const BITBLT_COMBINATION_RULE: usize = 3;
const BITBLT_SIZE: usize = 14;
// Form erase, under and paint (Form class>>erase, under, paint).
const RULE_ERASE: u16 = 4;
const RULE_UNDER: u16 = 7;
const RULE_PAINT: i32 = 16;

/// Host-side state of the I/O devices.
pub(crate) struct Io {
    pub(crate) input_semaphore: Oop,
    input: VecDeque<u16>,
    mouse: (i32, i32),
    cursor_location: (i32, i32),
    cursor_linked: bool,
    /// Where the image last moved the cursor (primitive 91), until the host
    /// takes it.
    cursor_moved: Option<(i32, i32)>,
    sample_interval_ms: i32,
    pub(crate) timer_semaphore: Oop,
    timer_due: u32,
    timer_countdown: u32,
    start: Instant,
    display_changed: bool,
    /// Mouse-point polls (primitive 90) since the last input word or the
    /// last drawing on the display.
    idle_polls: u32,
    /// The host program's services for requests from the image, such as
    /// the offset from UTC (primitive 162). The VM has no time zone data.
    pub(crate) host: Box<dyn Host>,
    /// Whether the host sends Command-C, -X and -V as key codes
    /// (primitive 168, see `clipboard.rs`).
    pub(crate) command_keys: bool,
    /// Scroll-wheel and trackpad movement not yet read by the image
    /// (primitive 169), in display pixels; positive means the contents
    /// should move down to show what is above.
    scroll_delta: i32,
}

/// Largest scroll movement primitive 169 holds for the image, in pixels
/// either way. An image that never reads it (the Xerox image) loses the rest.
const MAX_SCROLL_DELTA: i32 = 4096;

/// Largest offset from UTC primitive 162 answers, in minutes (the real ones
/// are within -12 and +14 hours).
const MAX_UTC_OFFSET_MINUTES: i32 = 18 * 60;

impl Default for Io {
    fn default() -> Self {
        Io {
            input_semaphore: oop::NIL,
            input: VecDeque::new(),
            mouse: (0, 0),
            cursor_location: (0, 0),
            cursor_linked: true,
            cursor_moved: None,
            sample_interval_ms: 0,
            timer_semaphore: oop::NIL,
            timer_due: 0,
            timer_countdown: TIMER_CHECK_INTERVAL,
            start: Instant::now(),
            display_changed: true,
            idle_polls: 0,
            host: Box::new(NoHost),
            command_keys: false,
            scroll_delta: 0,
        }
    }
}

impl Io {
    /// The millisecond clock: time since the VM started, wrapping at 2^32.
    fn milliseconds(&self) -> u32 {
        self.start.elapsed().as_millis() as u32
    }
}

/// A form as the host sees it: 1 bits are black, 16 pixels per word with the
/// leftmost in the most significant bit, each line padded to whole words.
pub struct FormView<'a> {
    pub width: usize,
    pub height: usize,
    pub bits: &'a [u16],
}

impl FormView<'_> {
    pub fn raster(&self) -> usize {
        self.width.div_ceil(16)
    }

    pub fn pixel(&self, x: usize, y: usize) -> bool {
        let w = self
            .bits
            .get(y * self.raster() + x / 16)
            .copied()
            .unwrap_or(0);
        (w >> (15 - x % 16)) & 1 == 1
    }
}

impl Interpreter {
    // --- Host interface ------------------------------------------------------

    /// The current display form, once the image has sent `beDisplay`.
    pub fn display(&self) -> Option<FormView<'_>> {
        self.form_view(self.display)
    }

    /// The current cursor form, once the image has sent `beCursor`.
    pub fn cursor(&self) -> Option<FormView<'_>> {
        self.form_view(self.cursor)
    }

    /// Where the cursor's top-left corner is, in display coordinates.
    pub fn cursor_location(&self) -> (i32, i32) {
        self.io.cursor_location
    }

    /// The current cursor form's `offset` (Form field 3), or (0, 0) if it
    /// has none. The image treats the mouse point as the cursor's top-left
    /// corner and the point the cursor designates as that corner minus the
    /// offset, so a host showing the cursor natively puts its hot spot at
    /// minus the offset (for example (7, 7) for the crosshair's -7@-7).
    pub fn cursor_offset(&self) -> (i32, i32) {
        self.form_offset(self.cursor).unwrap_or((0, 0))
    }

    /// Whether the cursor follows the mouse (`cursorLink:`, primitive 92).
    /// When it does not, the image places the cursor itself and the host
    /// draws it at `cursor_location`.
    pub fn cursor_linked(&self) -> bool {
        self.io.cursor_linked
    }

    /// Where the image moved the cursor since the last call
    /// (`primCursorLocPut:`, primitive 91), in display coordinates. A host
    /// with a native pointer moves the pointer there.
    pub fn take_cursor_moved(&mut self) -> Option<(i32, i32)> {
        self.io.cursor_moved.take()
    }

    /// Input words queued and not yet read by the image.
    pub fn input_queue_len(&self) -> usize {
        self.io.input.len()
    }

    /// Whether the display may have changed since the last call. Only
    /// `copyBits` into the display form and `beDisplay` set this; writes
    /// into the display bitmap by other means do not.
    pub fn take_display_changed(&mut self) -> bool {
        std::mem::take(&mut self.io.display_changed)
    }

    /// Whether the image looks idle: it has polled the mouse position
    /// `IDLE_POLLS` times in a row with no input arriving and nothing drawn
    /// on the display. The Xerox image has no idle process; its user
    /// interface loop polls the sensor continuously (`Controller>>controlLoop`,
    /// `ControlManager>>searchForActiveController`), so a host that sleeps
    /// while this is true saves the CPU without delaying any work: a running
    /// computation does not poll the mouse, and drawing or input resets it.
    pub fn is_idle(&self) -> bool {
        self.io.idle_polls >= IDLE_POLLS
    }

    /// Sets the host program's services for requests from the image (see
    /// [`Host`]). Until this is called the interpreter has [`NoHost`], and
    /// the primitives that ask the host fail. For example, without an offset
    /// from UTC the image falls back to its own time zone constants; the
    /// seconds clock (primitive 98) stays UTC either way.
    pub fn set_host(&mut self, host: Box<dyn Host>) {
        self.io.host = host;
    }

    /// Reports a new mouse position, in display coordinates.
    pub fn mouse_moved(&mut self, x: i32, y: i32) {
        let x = x.clamp(0, 4095);
        let y = y.clamp(0, 4095);
        let (old_x, old_y) = self.io.mouse;
        self.io.mouse = (x, y);
        if self.io.cursor_linked {
            self.io.cursor_location = (x, y);
        }
        if x != old_x {
            self.post_input_word(1 << 12 | x as u16);
        }
        if y != old_y {
            self.post_input_word(2 << 12 | y as u16);
        }
    }

    /// Reports scroll-wheel or trackpad movement in display pixels: positive
    /// `dy` means the contents should move down, to show what is above. The
    /// image reads the sum with primitive 169 (`smalltalk/HostScrolling.st`);
    /// no input word is posted, but the image stops looking idle, so a host
    /// that sleeps while it is idle runs it again.
    pub fn scroll_wheel(&mut self, dy: i32) {
        self.io.scroll_delta = self
            .io
            .scroll_delta
            .saturating_add(dy)
            .clamp(-MAX_SCROLL_DELTA, MAX_SCROLL_DELTA);
        self.io.idle_polls = 0;
    }

    pub fn mouse_button(&mut self, button: MouseButton, down: bool) {
        self.key_code(button.code(), down);
    }

    /// Reports a key going down or up. `code` is a character code below 128
    /// or one of the `KEY_*` modifier codes.
    pub fn key_code(&mut self, code: u16, down: bool) {
        let kind = if down { 3 } else { 4 };
        self.post_input_word(kind << 12 | (code & 0xFFF));
    }

    /// Types one character: a key down and up with the given code.
    pub fn type_char(&mut self, code: u8) {
        self.key_code(code as u16, true);
        self.key_code(code as u16, false);
    }

    /// Queues one input word and signals the input semaphore for it.
    ///
    /// The image reads one word per signal (`InputState>>run` waits on the
    /// semaphore, then calls primitive 95), so the queue and the signals must
    /// stay in step: every queued word has exactly one signal waiting for it
    /// on the registered semaphore. A full queue therefore drops the new word
    /// unsignalled rather than an old word that was already signalled.
    fn post_input_word(&mut self, word: u16) {
        self.io.idle_polls = 0;
        if self.io.input.len() >= MAX_INPUT_WORDS {
            return;
        }
        self.io.input.push_back(word);
        let sema = self.io.input_semaphore;
        self.signal_semaphore_async(sema);
    }

    /// `form`'s bits, width and height if it is a usable Form.
    pub(crate) fn form_view_of(&self, form: Oop) -> Option<FormView<'_>> {
        self.form_view(form)
    }

    /// `form`'s bitmap, width and height, if it looks like a Form.
    pub(crate) fn form_fields_of(&self, form: Oop) -> Option<(Oop, i32, i32)> {
        self.form_fields(form).ok().flatten()
    }

    /// Notes that something happened for the image, so it no longer looks
    /// idle (see `is_idle`).
    pub(crate) fn io_not_idle(&mut self) {
        self.io.idle_polls = 0;
    }

    fn form_view(&self, form: Oop) -> Option<FormView<'_>> {
        let (bits, width, height) = self.form_fields(form).ok()??;
        match &self.mem.get(bits).ok()?.body {
            Body::Words(v) if bitblt::bits_fit(v.len(), width, height) => Some(FormView {
                width: width as usize,
                height: height as usize,
                bits: v,
            }),
            _ => None,
        }
    }

    /// Signals the timer semaphore if its time has come. Called between
    /// bytecodes; reads the clock only every `TIMER_CHECK_INTERVAL` calls.
    pub(crate) fn poll_timer(&mut self) {
        if self.io.timer_semaphore == oop::NIL {
            return;
        }
        self.io.timer_countdown -= 1;
        if self.io.timer_countdown > 0 {
            return;
        }
        self.io.timer_countdown = TIMER_CHECK_INTERVAL;
        let now = self.io.milliseconds();
        if now.wrapping_sub(self.io.timer_due) as i32 >= 0 {
            let sema = std::mem::replace(&mut self.io.timer_semaphore, oop::NIL);
            self.signal_semaphore_async(sema);
        }
    }

    /// Milliseconds until the timer is due, if one is set (for hosts that
    /// want to sleep while the image is idle).
    pub fn timer_due_in(&self) -> Option<u32> {
        (self.io.timer_semaphore != oop::NIL).then(|| {
            let d = self.io.timer_due.wrapping_sub(self.io.milliseconds()) as i32;
            d.max(0) as u32
        })
    }

    // --- Object access helpers -------------------------------------------------

    /// A Form's bits oop, width and height, if it looks like a Form.
    fn form_fields(&self, form: Oop) -> VmResult<Option<(Oop, i32, i32)>> {
        if is_int(form) || !self.mem.is_pointers(form) || self.mem.length_of(form)? < 3 {
            return Ok(None);
        }
        let bits = self.mem.fetch_pointer(form, FORM_BITS)?;
        let w = self.mem.fetch_pointer(form, FORM_WIDTH)?;
        let h = self.mem.fetch_pointer(form, FORM_HEIGHT)?;
        if is_int(bits) || !is_int(w) || !is_int(h) || int_value(w) < 0 || int_value(h) < 0 {
            return Ok(None);
        }
        Ok(Some((bits, int_value(w), int_value(h))))
    }

    /// A Form's fields, checking that its bits are a word object large
    /// enough for its extent.
    fn checked_form(&self, form: Oop) -> VmResult<Option<(Oop, i32, i32)>> {
        let Some((bits, w, h)) = self.form_fields(form)? else {
            return Ok(None);
        };
        Ok(match &self.mem.get(bits)?.body {
            Body::Words(v) if bitblt::bits_fit(v.len(), w, h) => Some((bits, w, h)),
            _ => None,
        })
    }

    fn point_at(&self, offset: usize) -> VmResult<Option<(i32, i32)>> {
        self.point_value(self.stack_value(offset)?)
    }

    /// The coordinates of a Point of two SmallIntegers.
    fn point_value(&self, p: Oop) -> VmResult<Option<(i32, i32)>> {
        if is_int(p) || self.mem.class_of(p)? != oop::CLASS_POINT {
            return Ok(None);
        }
        let x = self.mem.fetch_pointer(p, idx::X)?;
        let y = self.mem.fetch_pointer(p, idx::Y)?;
        Ok((is_int(x) && is_int(y)).then(|| (int_value(x), int_value(y))))
    }

    /// A Form's `offset`, if it is a Point of two SmallIntegers.
    fn form_offset(&self, form: Oop) -> Option<(i32, i32)> {
        if is_int(form)
            || !self.mem.is_pointers(form)
            || self.mem.length_of(form).ok()? <= FORM_OFFSET
        {
            return None;
        }
        let offset = self.mem.fetch_pointer(form, FORM_OFFSET).ok()?;
        self.point_value(offset).ok()?
    }

    pub(crate) fn is_semaphore_or_nil(&self, v: Oop) -> VmResult<bool> {
        Ok(v == oop::NIL || (!is_int(v) && self.mem.class_of(v)? == oop::CLASS_SEMAPHORE))
    }

    /// Stores `value` into the first four bytes of a byte object, low-order
    /// byte first, as `Time class>>millisecondClockInto:` and
    /// `secondClockInto:` specify.
    fn store_u32_bytes(&mut self, target: Oop, value: u32) -> VmResult<bool> {
        if is_int(target) {
            return Ok(false);
        }
        match &mut self.mem.get_mut(target)?.body {
            Body::Bytes(b) if b.len() >= 4 => {
                b[..4].copy_from_slice(&value.to_le_bytes());
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    // --- Primitives 90-102 -------------------------------------------------------

    pub(crate) fn primitive_io(&mut self, index: usize) -> VmResult<bool> {
        match index {
            90 => {
                // primMousePt
                if self.io.input.is_empty() {
                    self.io.idle_polls = self.io.idle_polls.saturating_add(1);
                }
                let (x, y) = self.io.mouse;
                let p = self.allocate(
                    oop::CLASS_POINT,
                    Body::Pointers(vec![
                        int_oop(x).unwrap_or(oop::ZERO),
                        int_oop(y).unwrap_or(oop::ZERO),
                    ]),
                    &[],
                )?;
                self.pop_n(1)?;
                self.push(p)?;
                Ok(true)
            }
            91 => {
                // primCursorLocPut: aPoint
                let Some((x, y)) = self.point_at(0)? else {
                    return Ok(false);
                };
                self.io.cursor_location = (x, y);
                self.io.cursor_moved = Some((x, y));
                if self.io.cursor_linked {
                    self.io.mouse = (x.clamp(0, 4095), y.clamp(0, 4095));
                }
                self.pop_n(1)?;
                Ok(true)
            }
            92 => {
                // cursorLink: aBoolean
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                self.io.cursor_linked = v == oop::TRUE;
                self.pop_n(1)?;
                Ok(true)
            }
            93 => {
                // primInputSemaphore: aSemaphore
                let s = self.stack_value(0)?;
                if !self.is_semaphore_or_nil(s)? {
                    return Ok(false);
                }
                // Words queued before this registration, such as mouse
                // movement while the image was still starting up, were
                // signalled on no semaphore or on the one being replaced.
                // `InputState>>install` always registers a new Semaphore, so
                // signal it once for each of them; otherwise the queue stays
                // ahead of the signals for good, primitive 90 never sees an
                // empty queue (the image never idles), and each key is read
                // only when later input arrives.
                if s != self.io.input_semaphore && s != oop::NIL {
                    for _ in 0..self.io.input.len() {
                        self.signal_semaphore_async(s);
                    }
                }
                self.io.input_semaphore = s;
                self.pop_n(1)?;
                Ok(true)
            }
            94 => {
                // primSampleInterval: anInteger. The host reports mouse
                // movement at its own frame rate; the interval is kept only
                // to satisfy the protocol.
                let v = self.stack_value(0)?;
                if !is_int(v) {
                    return Ok(false);
                }
                self.io.sample_interval_ms = int_value(v);
                self.pop_n(1)?;
                Ok(true)
            }
            95 => {
                // primInputWord
                let Some(&word) = self.io.input.front() else {
                    return Ok(false);
                };
                let v = self.positive_16bit_for(word, &[])?;
                self.io.input.pop_front();
                self.pop_n(1)?;
                self.push(v)?;
                Ok(true)
            }
            96 => self.prim_copy_bits(),
            98 => {
                // secondClockInto: aByteArray
                let now = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs()) as i64;
                let secs = (now + SMALLTALK_EPOCH_OFFSET as i64) as u32;
                let target = self.stack_value(0)?;
                if !self.store_u32_bytes(target, secs)? {
                    return Ok(false);
                }
                self.pop_n(1)?;
                Ok(true)
            }
            99 => {
                // millisecondClockInto: aByteArray
                let ms = self.io.milliseconds();
                let target = self.stack_value(0)?;
                if !self.store_u32_bytes(target, ms)? {
                    return Ok(false);
                }
                self.pop_n(1)?;
                Ok(true)
            }
            100 => {
                // signal: aSemaphore atMilliseconds: aByteArray
                let sema = self.stack_value(1)?;
                let when = self.stack_value(0)?;
                if !self.is_semaphore_or_nil(sema)? || is_int(when) {
                    return Ok(false);
                }
                let due = match &self.mem.get(when)?.body {
                    Body::Bytes(b) if b.len() >= 4 => u32::from_le_bytes([b[0], b[1], b[2], b[3]]),
                    _ => return Ok(false),
                };
                self.io.timer_semaphore = sema;
                self.io.timer_due = due;
                self.io.timer_countdown = 1;
                self.pop_n(2)?;
                Ok(true)
            }
            101 => {
                // beCursor: the receiver must be a 16x16 Form.
                let form = self.stack_value(0)?;
                match self.checked_form(form)? {
                    Some((_, 16, 16)) => {
                        self.cursor = form;
                        Ok(true)
                    }
                    _ => Ok(false),
                }
            }
            102 => {
                // beDisplay
                let form = self.stack_value(0)?;
                if self.checked_form(form)?.is_none() {
                    return Ok(false);
                }
                self.display = form;
                self.io.display_changed = true;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    /// Primitive 162, `Time class>>hostUtcOffsetMinutes` (from
    /// `smalltalk/HostTime.st`; no method in the Xerox image uses the
    /// number): answers the host's current offset from UTC in minutes east
    /// of UTC, daylight saving time included, or fails if the host gave none.
    pub(crate) fn prim_utc_offset(&mut self) -> VmResult<bool> {
        let Some(minutes) = self.io.host.utc_offset_minutes() else {
            return Ok(false);
        };
        if minutes.abs() > MAX_UTC_OFFSET_MINUTES {
            return Ok(false);
        }
        let Some(v) = int_oop(minutes) else {
            return Ok(false);
        };
        self.pop_n(1)?;
        self.push(v)?;
        Ok(true)
    }

    /// Primitive 169, `HostScrolling class>>primScrollDelta`: the scroll
    /// movement since the last call, in pixels (see `scroll_wheel`), as a
    /// SmallInteger; it starts again from 0.
    pub(crate) fn prim_scroll_delta(&mut self) -> VmResult<bool> {
        let Some(v) = int_oop(self.io.scroll_delta) else {
            return Ok(false);
        };
        self.io.scroll_delta = 0;
        self.pop_n(1)?;
        self.push(v)?;
        Ok(true)
    }

    /// Primitive 96, `BitBlt>>copyBits`. Fails, as the image's fallback
    /// code expects, if a field is not a SmallInteger or a Form, or if the
    /// combination rule is not 0-15 (the fallback then handles `Form paint`
    /// and non-integer coordinates).
    fn prim_copy_bits(&mut self) -> VmResult<bool> {
        let bb = self.stack_value(0)?;
        match self.load_blt(bb)? {
            Some(blt) => self.run_blt(&blt),
            None => Ok(false),
        }
    }

    /// Reads a BitBlt's forms and integer fields, checking everything
    /// `copyBits` needs. `None` if the primitive must fail.
    pub(crate) fn load_blt(&self, bb: Oop) -> VmResult<Option<Blt>> {
        self.load_blt_setting(bb, &[])
    }

    /// `load_blt` for a primitive that sets the fields `set` (indices into
    /// the BitBlt) before every copy: those may hold anything now.
    pub(crate) fn load_blt_setting(&self, bb: Oop, set: &[usize]) -> VmResult<Option<Blt>> {
        if is_int(bb) || !self.mem.is_pointers(bb) || self.mem.length_of(bb)? < BITBLT_SIZE {
            return Ok(None);
        }
        let mut ints = [0i32; BITBLT_SIZE - BITBLT_COMBINATION_RULE];
        for (i, slot) in ints.iter_mut().enumerate() {
            let field = BITBLT_COMBINATION_RULE + i;
            let v = self.mem.fetch_pointer(bb, field)?;
            if is_int(v) {
                *slot = int_value(v);
            } else if !set.contains(&field) {
                return Ok(None);
            }
        }
        // Rule 16 is the image's Form paint, which BitBlt>>paintBits does
        // in two copies; run_blt does the same unless that is turned off.
        if !(0..=15).contains(&ints[0]) && !(ints[0] == RULE_PAINT && self.text_primitives) {
            return Ok(None);
        }
        let p = Params {
            rule: ints[0] as u16,
            dest_x: ints[1],
            dest_y: ints[2],
            width: ints[3],
            height: ints[4],
            source_x: ints[5],
            source_y: ints[6],
            clip_x: ints[7],
            clip_y: ints[8],
            clip_width: ints[9],
            clip_height: ints[10],
        };
        let dest_form = self.mem.fetch_pointer(bb, BITBLT_DEST_FORM)?;
        let Some(dest) = self.checked_form(dest_form)? else {
            return Ok(None);
        };
        let source_form = self.mem.fetch_pointer(bb, BITBLT_SOURCE_FORM)?;
        let source = if source_form == oop::NIL {
            None
        } else {
            match self.checked_form(source_form)? {
                Some(s) => Some(s),
                None => return Ok(None),
            }
        };
        let halftone_form = self.mem.fetch_pointer(bb, BITBLT_HALFTONE_FORM)?;
        let halftone: Option<[u16; 16]> = if halftone_form == oop::NIL {
            None
        } else {
            let Some((bits, _, _)) = self.form_fields(halftone_form)? else {
                return Ok(None);
            };
            match &self.mem.get(bits)?.body {
                Body::Words(v) if v.len() >= 16 => {
                    let mut h = [0u16; 16];
                    h.copy_from_slice(&v[..16]);
                    Some(h)
                }
                _ => return Ok(None),
            }
        };
        let on_display = self.display != oop::NIL
            && matches!(self.form_fields(self.display), Ok(Some((bits, _, _))) if bits == dest.0);
        Ok(Some(Blt {
            p,
            dest,
            source,
            halftone,
            on_display,
        }))
    }

    /// Performs one `copyBits` as set up by `load_blt` (with `blt.p` as it
    /// is now; the BitBlt's own fields are not read or written). Answers
    /// false only if the forms changed shape since `load_blt`.
    pub(crate) fn run_blt(&mut self, blt: &Blt) -> VmResult<bool> {
        if blt.p.rule as i32 == RULE_PAINT {
            return self.paint_blt(blt);
        }
        let (dest_bits, dest_w, dest_h) = blt.dest;
        // Take the destination bits out of memory while copying, so that the
        // source can be borrowed from memory at the same time.
        let mut dest = match &mut self.mem.get_mut(dest_bits)?.body {
            Body::Words(v) => std::mem::take(v),
            _ => return Ok(false),
        };
        let aliased;
        let source_view = match blt.source {
            None => None,
            Some((bits, w, h)) if bits == dest_bits => {
                aliased = dest.clone();
                Some(FormBits {
                    bits: &aliased,
                    width: w,
                    height: h,
                })
            }
            Some((bits, w, h)) => match self.mem.get(bits).map(|o| &o.body) {
                Ok(Body::Words(v)) => Some(FormBits {
                    bits: v,
                    width: w,
                    height: h,
                }),
                _ => None,
            },
        };
        let usable = blt.source.is_none() || source_view.is_some();
        let changed = if usable {
            bitblt::copy_bits(
                &mut dest,
                dest_w,
                dest_h,
                source_view,
                blt.halftone.as_ref().map(|h| &h[..]),
                &blt.p,
            )
        } else {
            None
        };
        if let Body::Words(v) = &mut self.mem.get_mut(dest_bits)?.body {
            *v = dest;
        }
        if !usable {
            return Ok(false);
        }
        if changed.is_some() && blt.on_display {
            self.io.display_changed = true;
            self.io.idle_polls = 0;
        }
        if changed.is_some() {
            self.window_bits_changed(dest_bits);
        }
        Ok(true)
    }
}

impl Interpreter {
    /// `BitBlt>>paintBits` (Smalltalk-80.sources): unless the halftone is
    /// nil or Form black, erase the source's shape without the halftone;
    /// then, unless the halftone is Form white, copy with rule under. Form
    /// black and Form white are compared by their bits, which gives the
    /// same pixels as the image's identity test.
    fn paint_blt(&mut self, blt: &Blt) -> VmResult<bool> {
        let black = blt.halftone.is_none_or(|h| h.iter().all(|&w| w == 0xFFFF));
        let white = blt.halftone.is_some_and(|h| h.iter().all(|&w| w == 0));
        if !black {
            let erase = Blt {
                p: Params {
                    rule: RULE_ERASE,
                    ..blt.p
                },
                halftone: None,
                ..*blt
            };
            if !self.run_blt(&erase)? {
                return Ok(false);
            }
        }
        if !white {
            let under = Blt {
                p: Params {
                    rule: RULE_UNDER,
                    ..blt.p
                },
                ..*blt
            };
            if !self.run_blt(&under)? {
                return Ok(false);
            }
        }
        Ok(true)
    }
}

/// A BitBlt read and checked once, for primitives that copy many times
/// with the same forms (`copyBits`, text scanning, line drawing).
#[derive(Clone, Copy)]
pub(crate) struct Blt {
    pub p: Params,
    /// The destination form's bits, width and height.
    pub dest: (Oop, i32, i32),
    pub source: Option<(Oop, i32, i32)>,
    pub halftone: Option<[u16; 16]>,
    /// Whether the destination is the display's bits.
    pub on_display: bool,
}
