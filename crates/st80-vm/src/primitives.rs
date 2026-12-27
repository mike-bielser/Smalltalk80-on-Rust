//! Primitive methods (Blue Book chapter 29).
//!
//! Each primitive checks all of its preconditions before touching the stack,
//! so a failing primitive leaves the stack unchanged and the method's
//! Smalltalk code runs instead. Unknown primitive numbers fail the same way.
//!
//! Where each group lives (`primitive_dispatch` below):
//!
//! * 1-18 SmallInteger, 40-54 Float, 60-64 and 68-79 storage, 80-89 control
//!   (blocks, perform, semaphores, processes), 110-116 system: this file.
//! * 21-37 LargePositiveInteger: `largeint.rs` (optional in the book).
//! * 90-96 and 98-102 input, clocks, timer, cursor, display; 96 `copyBits`:
//!   `io.rs` and `bitblt.rs`.
//! * 97 snapshot and 150-161 host files: `files.rs`.
//! * 103-105 text scanning, line drawing, string replace: `scanning.rs`
//!   (optional in the book).
//! * 162-165 VM extensions used only by `smalltalk/HostTime.st` and
//!   `smalltalk/HostVM.st`: host UTC offset, (retired) context recycling,
//!   generational GC, method frames.
//! * 166-168 clipboard: `clipboard.rs`; 169 scroll wheel: `io.rs`. Used only
//!   by `smalltalk/HostClipboard.st` and `smalltalk/HostScrolling.st`.
//! * 170-176 host windows: `windows.rs`, used by `smalltalk/HostWindows.st`.
//! * 177 host settings: `settings.rs`, used by `smalltalk/HostScrolling.st`.
//! * 178 the host's menu bar instead of the display window, 179 a yes-or-no
//!   question in a host dialog, 180 a host pop-up menu, 181 a line of text
//!   from a host dialog, 182 the window a question is about: `windows.rs`,
//!   used by `smalltalk/HostMenuBar.st`.
//! * 187 sets a host setting for the host to take: `settings.rs`, used by
//!   `smalltalk/HostPreferences.st`.
//! * 65-67 (streams) and the Xerox-specific Alto primitives such as 128 are
//!   not implemented; the image's Smalltalk code covers the stream ones.

use crate::interpreter::{Interpreter, Stop, VmError, VmResult, MAX_BODY_WORDS};
use crate::memory::Body;
use crate::oop::{self, extract_bits, idx, int_oop, int_value, is_int, Oop};

/// Floor division, as Smalltalk's `//`.
fn floor_div(a: i32, b: i32) -> i32 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

/// Floor modulo, as Smalltalk's `\\` (the result has the sign of the divisor).
fn floor_mod(a: i32, b: i32) -> i32 {
    a - floor_div(a, b) * b
}

impl Interpreter {
    /// Runs primitive `index`. Returns `Ok(false)` if it failed.
    #[cfg(not(feature = "stats"))]
    #[inline(always)]
    pub(crate) fn primitive(&mut self, index: usize) -> VmResult<bool> {
        self.primitive_checked(index)
    }

    /// Runs primitive `index`, counting calls and failures.
    #[cfg(feature = "stats")]
    pub(crate) fn primitive(&mut self, index: usize) -> VmResult<bool> {
        let result = self.primitive_checked(index);
        if let Some(i) = self.stats.primitive_calls.get_mut(index) {
            *i += 1;
            if matches!(result, Ok(false)) {
                self.stats.primitive_failures[index] += 1;
            }
        }
        result
    }

    fn primitive_checked(&mut self, index: usize) -> VmResult<bool> {
        match self.primitive_inner(index) {
            Ok(done) => Ok(done),
            // A memory error inside a primitive means a bad argument (wrong
            // kind of object, out-of-range index, no space): the primitive
            // fails and the Smalltalk fallback code runs.
            Err(VmError::Memory(_)) if !matches!(index, 80..=88) => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn primitive_inner(&mut self, index: usize) -> VmResult<bool> {
        if matches!(index, 60..=64 | 72..=74) && self.frame_is_operand()? {
            return self.primitive_on_frame(index);
        }
        self.primitive_dispatch(index)
    }

    /// Whether the receiver or an argument of the primitive about to run is
    /// the active context, whose fields are in the buffer.
    fn frame_is_operand(&self) -> VmResult<bool> {
        for i in 0..=self.argument_count {
            if self.stack_value(i)? == self.active_context {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Runs a primitive that reads or writes the active context as an object
    /// (such as `thisContext at: 1`) with the object memory current.
    /// `become:` with the active context fails.
    fn primitive_on_frame(&mut self, index: usize) -> VmResult<bool> {
        if index == 72 {
            return Ok(false);
        }
        let writes = matches!(index, 61 | 64 | 74);
        self.with_memory_current(writes, |vm| vm.primitive_dispatch(index))
    }

    fn primitive_dispatch(&mut self, index: usize) -> VmResult<bool> {
        match index {
            1..=18 => Ok(self.prim_small_integer(index)?
                || (self.large_integer_primitives && self.small_integer_overflow(index)?)),
            40..=54 => self.prim_float(index),
            60 => self.prim_at(false),
            61 => self.prim_at_put(false),
            62 => self.prim_size(),
            63 => self.prim_at(true),
            64 => self.prim_at_put(true),
            68 => self.prim_object_at(),
            69 => self.prim_object_at_put(),
            70 => self.prim_new(),
            71 => self.prim_new_with_arg(),
            72 => self.prim_become(),
            73 => self.prim_inst_var_at(),
            74 => self.prim_inst_var_at_put(),
            75 => self.prim_as_oop(),
            76 => self.prim_as_object(),
            77 => self.prim_some_instance(),
            78 => self.prim_next_instance(),
            79 => self.prim_new_method(),
            80 => self.prim_block_copy(),
            81 => self.prim_value(),
            82 => self.prim_value_with_args(),
            83 => self.prim_perform(),
            84 => self.prim_perform_with_args(),
            85 => self.prim_signal(),
            86 => self.prim_wait(),
            87 => self.prim_resume(),
            88 => self.prim_suspend(),
            89 => {
                self.flush_method_cache();
                Ok(true)
            }
            90..=96 | 98..=102 => self.primitive_io(index),
            21..=37 if self.large_integer_primitives => self.primitive_large_integer(index),
            103..=105 if self.text_primitives => self.primitive_scanning(index),
            97 => self.prim_snapshot(),
            150..=161 => self.primitive_files(index),
            162 => self.prim_utc_offset(),
            166..=168 => self.primitive_clipboard(index),
            169 => self.prim_scroll_delta(),
            170..=176 => self.primitive_windows(index),
            177 => self.prim_host_setting(),
            178..=182 => self.primitive_windows(index),
            186 => self.primitive_windows(index),
            187 => self.prim_set_host_setting(),
            163 => {
                // recycleContexts: aBoolean, from images whose HostVM.st
                // still has context recycling, which method frames replaced:
                // accepted, and answers false (it is never on).
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                self.finish(2, oop::FALSE)
            }
            165 => {
                // stackContexts: aBoolean, answering the old setting
                // (smalltalk/HostVM.st): method frames, see context.rs.
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                let old = self.set_stack_contexts(v == oop::TRUE)?;
                self.finish(2, if old { oop::TRUE } else { oop::FALSE })
            }
            164 => {
                // generationalGC: aBoolean, answering the old setting
                // (smalltalk/HostVM.st; unused by the Xerox image).
                let v = self.stack_value(0)?;
                if v != oop::TRUE && v != oop::FALSE {
                    return Ok(false);
                }
                let old = self.set_generational_gc(v == oop::TRUE);
                self.finish(2, if old { oop::TRUE } else { oop::FALSE })
            }
            110 => {
                let (a, b) = (self.stack_value(1)?, self.stack_value(0)?);
                self.finish(2, if a == b { oop::TRUE } else { oop::FALSE })
            }
            111 => {
                let class = self.mem.class_of(self.stack_value(0)?)?;
                self.finish(1, class)
            }
            112 => {
                let v = self
                    .positive_16bit_for(self.mem.words_free().min(u16::MAX as usize) as u16, &[])?;
                self.finish(1, v)
            }
            113 => {
                self.request_stop(Stop::Quit);
                Ok(true)
            }
            114 => {
                self.request_stop(Stop::ExitToDebugger);
                Ok(true)
            }
            115 => {
                let v = self
                    .positive_16bit_for(self.mem.oops_free().min(u16::MAX as usize) as u16, &[])?;
                self.finish(1, v)
            }
            116 => {
                // signal: aSemaphore atOopsLeft: n wordsLeft: m. The VM signals
                // the semaphore when a collection leaves memory low.
                let sema = self.stack_value(2)?;
                if is_int(sema) {
                    return Ok(false);
                }
                self.low_space_semaphore = sema;
                self.pop_n(3)?;
                Ok(true)
            }
            // 65-67 (streams) are optional in the book and the image has
            // Smalltalk fallbacks.
            _ => Ok(false),
        }
    }

    /// Pops the receiver and `argc - 1` arguments (`count` slots in all) and pushes `result`.
    pub(crate) fn finish(&mut self, count: usize, result: Oop) -> VmResult<bool> {
        self.pop_n(count)?;
        self.push(result)?;
        Ok(true)
    }

    fn int_at(&self, offset: usize) -> VmResult<Option<i32>> {
        let v = self.stack_value(offset)?;
        Ok(is_int(v).then(|| int_value(v)))
    }

    /// A stack value as an index or size: a non-negative SmallInteger or a
    /// 2-byte LargePositiveInteger (Blue Book `positive16BitValueOf:`).
    fn index_at(&self, offset: usize) -> VmResult<Option<i32>> {
        Ok(self
            .positive_16bit_value(self.stack_value(offset)?)?
            .map(i32::from))
    }

    /// Blue Book `positive16BitIntegerFor:`.
    pub(crate) fn positive_16bit_for(&mut self, value: u16, live: &[Oop]) -> VmResult<Oop> {
        if let Some(v) = int_oop(value as i32) {
            return Ok(v);
        }
        self.allocate(
            oop::CLASS_LARGE_POSITIVE_INTEGER,
            Body::Bytes(vec![(value & 0xFF) as u8, (value >> 8) as u8]),
            live,
        )
    }

    /// Blue Book `positive16BitValueOf:`.
    pub(crate) fn positive_16bit_value(&self, v: Oop) -> VmResult<Option<u16>> {
        if is_int(v) {
            let i = int_value(v);
            return Ok((i >= 0).then_some(i as u16));
        }
        if self.mem.class_of(v)? != oop::CLASS_LARGE_POSITIVE_INTEGER || self.mem.length_of(v)? != 2
        {
            return Ok(None);
        }
        Ok(Some(
            self.mem.fetch_byte(v, 0)? as u16 | (self.mem.fetch_byte(v, 1)? as u16) << 8,
        ))
    }

    // --- SmallInteger (1-18) ------------------------------------------------------

    fn prim_small_integer(&mut self, index: usize) -> VmResult<bool> {
        let (Some(a), Some(b)) = (self.int_at(1)?, self.int_at(0)?) else {
            return Ok(false);
        };
        let boolean = |c: bool| Some(if c { oop::TRUE } else { oop::FALSE });
        let result = match index {
            1 => int_oop(a + b),
            2 => int_oop(a - b),
            3 => boolean(a < b),
            4 => boolean(a > b),
            5 => boolean(a <= b),
            6 => boolean(a >= b),
            7 => boolean(a == b),
            8 => boolean(a != b),
            9 => int_oop(a * b),
            10 => (b != 0 && a % b == 0).then(|| int_oop(a / b)).flatten(),
            11 => (b != 0).then(|| int_oop(floor_mod(a, b))).flatten(),
            12 => (b != 0).then(|| int_oop(floor_div(a, b))).flatten(),
            13 => (b != 0).then(|| int_oop(a / b)).flatten(),
            14 => int_oop(a & b),
            15 => int_oop(a | b),
            16 => int_oop(a ^ b),
            17 => {
                if b >= 0 {
                    // Fail if bits would be lost (the result must stay a SmallInteger).
                    if b > 15 {
                        (a == 0).then_some(oop::ZERO)
                    } else {
                        int_oop(a << b)
                    }
                } else {
                    int_oop(a >> (-b).min(31))
                }
            }
            // The Xerox reference VM that produced the trace files used the
            // Blue Book's pre-errata primitiveMakePoint, which tested the raw
            // oops with isIntegerValue: and so failed unless both values were
            // in 0..8191. In trace-compatibility mode we fail the same way;
            // Number>>@ then gives the same Point.
            18 if self.xerox_trace_compat && !(0..8192).contains(&a) | !(0..8192).contains(&b) => {
                None
            }
            18 => {
                let p = self.allocate(
                    oop::CLASS_POINT,
                    Body::Pointers(vec![self.stack_value(1)?, self.stack_value(0)?]),
                    &[],
                )?;
                Some(p)
            }
            _ => None,
        };
        match result {
            Some(r) => self.finish(2, r),
            None => Ok(false),
        }
    }

    // --- Float (40-54) ---------------------------------------------------------------

    /// IEEE single precision in two words, sign and exponent in the first
    /// (Blue Book chapter 29).
    fn float_value(&self, v: Oop) -> VmResult<Option<f32>> {
        if is_int(v) {
            return Ok(Some(int_value(v) as f32));
        }
        if self.mem.class_of(v)? != oop::CLASS_FLOAT {
            return Ok(None);
        }
        let hi = self.mem.fetch_word(v, 0)? as u32;
        let lo = self.mem.fetch_word(v, 1)? as u32;
        Ok(Some(f32::from_bits(hi << 16 | lo)))
    }

    fn new_float(&mut self, f: f32) -> VmResult<Oop> {
        let bits = f.to_bits();
        self.allocate(
            oop::CLASS_FLOAT,
            Body::Words(vec![(bits >> 16) as u16, bits as u16]),
            &[],
        )
    }

    fn prim_float(&mut self, index: usize) -> VmResult<bool> {
        if index == 40 {
            let Some(i) = self.int_at(0)? else {
                return Ok(false);
            };
            let f = self.new_float(i as f32)?;
            return self.finish(1, f);
        }
        let unary = matches!(index, 51..=53);
        let rcv = self.stack_value(if unary { 0 } else { 1 })?;
        if is_int(rcv) || self.mem.class_of(rcv)? != oop::CLASS_FLOAT {
            return Ok(false);
        }
        let Some(a) = self.float_value(rcv)? else {
            return Ok(false);
        };
        if unary {
            let result = match index {
                51 => {
                    let t = a.trunc();
                    if !t.is_finite() || !oop::is_int_value(t as i32) || t.abs() > 1e6 {
                        return Ok(false);
                    }
                    int_oop(t as i32).ok_or(VmError::Fatal("unreachable".into()))?
                }
                52 => self.new_float(a - a.trunc())?,
                _ => {
                    // UNVERIFIED: the unbiased binary exponent, as in IEEE.
                    if a == 0.0 || !a.is_finite() {
                        return Ok(false);
                    }
                    let e = ((a.to_bits() >> 23) & 0xFF) as i32 - 127;
                    int_oop(e).ok_or(VmError::Fatal("unreachable".into()))?
                }
            };
            return self.finish(1, result);
        }
        if index == 54 {
            let Some(n) = self.int_at(0)? else {
                return Ok(false);
            };
            let f = self.new_float(a * 2f32.powi(n))?;
            return self.finish(2, f);
        }
        let Some(b) = self.float_value(self.stack_value(0)?)? else {
            return Ok(false);
        };
        let boolean = |c: bool| if c { oop::TRUE } else { oop::FALSE };
        let result = match index {
            41 => self.new_float(a + b)?,
            42 => self.new_float(a - b)?,
            43 => boolean(a < b),
            44 => boolean(a > b),
            45 => boolean(a <= b),
            46 => boolean(a >= b),
            47 => boolean(a == b),
            48 => boolean(a != b),
            49 => self.new_float(a * b)?,
            50 => {
                if b == 0.0 {
                    return Ok(false);
                }
                self.new_float(a / b)?
            }
            _ => return Ok(false),
        };
        self.finish(2, result)
    }

    // --- Subscripts and size (60-64) ---------------------------------------------------

    /// Converts a 1-based index over the indexable fields of `rcv` into a field
    /// index, checking bounds (Blue Book `checkIndexableBounds:in:`).
    fn indexable_field(&self, rcv: Oop, index: Option<i32>) -> VmResult<Option<usize>> {
        let Some(index) = index else { return Ok(None) };
        if is_int(rcv) || index < 1 {
            return Ok(None);
        }
        let class = self.mem.class_of(rcv)?;
        let fixed = self.fixed_fields_of(class)?;
        let field = index as usize - 1 + fixed;
        Ok((field < self.mem.length_of(rcv)?).then_some(field))
    }

    fn fetch_field(&mut self, rcv: Oop, field: usize) -> VmResult<Oop> {
        match &self.mem.get(rcv)?.body {
            Body::Pointers(v) => Ok(v[field]),
            Body::Words(v) => {
                let w = v[field];
                self.positive_16bit_for(w, &[rcv])
            }
            Body::Bytes(_) | Body::Method { .. } => {
                Ok(int_oop(self.mem.fetch_byte(rcv, field)? as i32).unwrap_or(oop::ZERO))
            }
        }
    }

    /// Stores `value` into a field; returns false if the value does not fit.
    fn store_field(&mut self, rcv: Oop, field: usize, value: Oop) -> VmResult<bool> {
        let word = self.positive_16bit_value(value)?;
        match &mut self.mem.get_mut(rcv)?.body {
            Body::Pointers(v) => v[field] = value,
            Body::Words(v) => match word {
                Some(w) => v[field] = w,
                None => return Ok(false),
            },
            Body::Bytes(_) | Body::Method { .. } => match word {
                Some(w) if w <= 255 => self.mem.store_byte(rcv, field, w as u8)?,
                _ => return Ok(false),
            },
        }
        Ok(true)
    }

    fn prim_at(&mut self, string: bool) -> VmResult<bool> {
        let rcv = self.stack_value(1)?;
        let Some(field) = self.indexable_field(rcv, self.index_at(0)?)? else {
            return Ok(false);
        };
        let result = if string {
            let byte = match &self.mem.get(rcv)?.body {
                Body::Bytes(b) => b[field],
                _ => return Ok(false),
            };
            self.mem
                .fetch_pointer(oop::CHARACTER_TABLE, byte as usize)?
        } else {
            self.fetch_field(rcv, field)?
        };
        self.finish(2, result)
    }

    fn prim_at_put(&mut self, string: bool) -> VmResult<bool> {
        let rcv = self.stack_value(2)?;
        let value = self.stack_value(0)?;
        let Some(field) = self.indexable_field(rcv, self.index_at(1)?)? else {
            return Ok(false);
        };
        if string {
            if self.mem.class_of(value)? != oop::CLASS_CHARACTER {
                return Ok(false);
            }
            let code = self.mem.fetch_pointer(value, idx::CHARACTER_VALUE)?;
            if !is_int(code) || !(0..=255).contains(&int_value(code)) {
                return Ok(false);
            }
            match &mut self.mem.get_mut(rcv)?.body {
                Body::Bytes(b) => b[field] = int_value(code) as u8,
                _ => return Ok(false),
            }
        } else if !self.store_field(rcv, field, value)? {
            return Ok(false);
        }
        self.finish(3, value)
    }

    fn prim_size(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(0)?;
        if is_int(rcv) {
            return Ok(false);
        }
        let fixed = self.fixed_fields_of(self.mem.class_of(rcv)?)?;
        let size = self.mem.length_of(rcv)?.saturating_sub(fixed);
        let Ok(size) = u16::try_from(size) else {
            return Ok(false);
        };
        let v = self.positive_16bit_for(size, &[])?;
        self.finish(1, v)
    }

    // --- CompiledMethod literals (68, 69, 79) -------------------------------------------

    fn method_literal_index(&self, rcv: Oop, index: Option<i32>) -> VmResult<Option<usize>> {
        let Some(i) = index else { return Ok(None) };
        if is_int(rcv) || i < 1 {
            return Ok(None);
        }
        match &self.mem.get(rcv)?.body {
            Body::Method { pointers, .. } if (i as usize) <= pointers.len() => {
                Ok(Some(i as usize - 1))
            }
            _ => Ok(None),
        }
    }

    fn prim_object_at(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(1)?;
        let Some(i) = self.method_literal_index(rcv, self.int_at(0)?)? else {
            return Ok(false);
        };
        let v = self.mem.fetch_pointer(rcv, i)?;
        self.finish(2, v)
    }

    fn prim_object_at_put(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(2)?;
        let value = self.stack_value(0)?;
        let Some(i) = self.method_literal_index(rcv, self.int_at(1)?)? else {
            return Ok(false);
        };
        self.mem.store_pointer(rcv, i, value)?;
        self.finish(3, value)
    }

    fn prim_new_method(&mut self) -> VmResult<bool> {
        let class = self.stack_value(2)?;
        let (Some(bytecodes), header) = (self.int_at(1)?, self.stack_value(0)?) else {
            return Ok(false);
        };
        if !is_int(header) || bytecodes < 0 || is_int(class) {
            return Ok(false);
        }
        let literals = extract_bits(9, 14, header) as usize;
        if literals + 1 + (bytecodes as usize).div_ceil(2) > MAX_BODY_WORDS {
            return Ok(false);
        }
        let mut pointers = vec![oop::NIL; literals + 1];
        pointers[0] = header;
        let m = self.allocate(
            class,
            Body::Method {
                pointers,
                bytecodes: vec![0; bytecodes as usize],
            },
            &[],
        )?;
        self.finish(3, m)
    }

    // --- Instantiation and identity (70-78) ---------------------------------------------

    fn instantiate(&mut self, class: Oop, indexable: usize) -> VmResult<Option<Oop>> {
        let spec = self.instance_spec(class)?;
        if !is_int(spec) || class == oop::CLASS_COMPILED_METHOD {
            return Ok(None);
        }
        let pointers = extract_bits(0, 0, spec) == 1;
        let words = extract_bits(1, 1, spec) == 1;
        let fixed = extract_bits(4, 14, spec) as usize;
        let size = fixed + indexable;
        let body = if pointers {
            Body::Pointers(vec![oop::NIL; size])
        } else if words {
            Body::Words(vec![0; size])
        } else {
            Body::Bytes(vec![0; size])
        };
        if body.word_size() > MAX_BODY_WORDS {
            return Ok(None);
        }
        Ok(Some(self.allocate(class, body, &[])?))
    }

    fn prim_new(&mut self) -> VmResult<bool> {
        let class = self.stack_value(0)?;
        if is_int(class) || extract_bits(2, 2, self.instance_spec(class)?) == 1 {
            return Ok(false);
        }
        match self.instantiate(class, 0)? {
            Some(o) => self.finish(1, o),
            None => Ok(false),
        }
    }

    fn prim_new_with_arg(&mut self) -> VmResult<bool> {
        let class = self.stack_value(1)?;
        let Some(n) = self.index_at(0)? else {
            return Ok(false);
        };
        if is_int(class) || n < 0 || extract_bits(2, 2, self.instance_spec(class)?) == 0 {
            return Ok(false);
        }
        match self.instantiate(class, n as usize)? {
            Some(o) => self.finish(2, o),
            None => Ok(false),
        }
    }

    fn prim_become(&mut self) -> VmResult<bool> {
        let (a, b) = (self.stack_value(1)?, self.stack_value(0)?);
        if is_int(a) || is_int(b) {
            return Ok(false);
        }
        self.mem.swap(a, b)?;
        self.flush_method_cache();
        self.finish(2, a)
    }

    fn inst_var_field(&self, rcv: Oop, index: Option<i32>) -> VmResult<Option<usize>> {
        let Some(i) = index else { return Ok(None) };
        if is_int(rcv) || i < 1 {
            return Ok(None);
        }
        Ok(((i as usize) <= self.mem.length_of(rcv)?).then(|| i as usize - 1))
    }

    fn prim_inst_var_at(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(1)?;
        let Some(field) = self.inst_var_field(rcv, self.index_at(0)?)? else {
            return Ok(false);
        };
        let v = self.fetch_field(rcv, field)?;
        self.finish(2, v)
    }

    fn prim_inst_var_at_put(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(2)?;
        let value = self.stack_value(0)?;
        let Some(field) = self.inst_var_field(rcv, self.index_at(1)?)? else {
            return Ok(false);
        };
        if !self.store_field(rcv, field, value)? {
            return Ok(false);
        }
        self.finish(3, value)
    }

    fn prim_as_oop(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(0)?;
        if is_int(rcv) {
            return Ok(false);
        }
        // The SmallInteger whose value is the object-table index.
        self.finish(1, rcv | 1)
    }

    fn prim_as_object(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(0)?;
        let o = rcv & !1;
        if !is_int(rcv) || !self.mem.exists(o) {
            return Ok(false);
        }
        self.finish(1, o)
    }

    fn prim_some_instance(&mut self) -> VmResult<bool> {
        let class = self.stack_value(0)?;
        match self.mem.next_instance_of(class, None) {
            Some(o) => self.finish(1, o),
            None => Ok(false),
        }
    }

    fn prim_next_instance(&mut self) -> VmResult<bool> {
        let rcv = self.stack_value(0)?;
        if is_int(rcv) {
            return Ok(false);
        }
        let class = self.mem.class_of(rcv)?;
        match self.mem.next_instance_of(class, Some(rcv)) {
            Some(o) => self.finish(1, o),
            None => Ok(false),
        }
    }

    // --- Control (80-84) -----------------------------------------------------------------

    fn prim_block_copy(&mut self) -> VmResult<bool> {
        let context = self.stack_value(1)?;
        let arg_count = self.stack_value(0)?;
        if !is_int(arg_count) {
            return Ok(false);
        }
        // The block's code starts after the 2-byte jump that follows this send.
        let initial_ip =
            int_oop(self.ip as i32 + 3).ok_or_else(|| VmError::Fatal("ip overflow".into()))?;
        let block = self.make_block_context(context, arg_count, initial_ip)?;
        self.finish(2, block)
    }

    fn prim_value(&mut self) -> VmResult<bool> {
        let n = self.argument_count;
        let block = self.stack_value(n)?;
        if !self.block_accepts(block, n)? {
            return Ok(false);
        }
        let args: Vec<Oop> = (0..n)
            .rev()
            .map(|i| self.stack_value(i))
            .collect::<VmResult<_>>()?;
        self.start_block(block, &args, n + 1)?;
        Ok(true)
    }

    fn array_elements(&self, array: Oop) -> VmResult<Option<Vec<Oop>>> {
        if is_int(array) || self.mem.class_of(array)? != oop::CLASS_ARRAY {
            return Ok(None);
        }
        match &self.mem.get(array)?.body {
            Body::Pointers(v) => Ok(Some(v.clone())),
            _ => Ok(None),
        }
    }

    fn prim_value_with_args(&mut self) -> VmResult<bool> {
        let block = self.stack_value(1)?;
        let Some(args) = self.array_elements(self.stack_value(0)?)? else {
            return Ok(false);
        };
        if !self.block_accepts(block, args.len())? {
            return Ok(false);
        }
        self.start_block(block, &args, 2)?;
        Ok(true)
    }

    fn prim_perform(&mut self) -> VmResult<bool> {
        let argc = self.argument_count;
        if argc == 0 {
            return Ok(false);
        }
        let selector = self.stack_value(argc - 1)?;
        let receiver = self.stack_value(argc)?;
        let class = self.mem.class_of(receiver)?;
        let found = self.lookup(class, selector)?;
        if let Some((method, _)) = found {
            if self.argument_count_of(method)? != argc - 1 {
                return Ok(false);
            }
        }
        // Remove the selector from the stack, shifting the arguments down.
        self.remove_stack_value(argc - 1)?;
        self.message_selector = selector;
        self.argument_count = argc - 1;
        self.send_selector_to_class(class)?;
        Ok(true)
    }

    fn prim_perform_with_args(&mut self) -> VmResult<bool> {
        let receiver = self.stack_value(2)?;
        let selector = self.stack_value(1)?;
        let Some(args) = self.array_elements(self.stack_value(0)?)? else {
            return Ok(false);
        };
        if !self.stack_has_room(2, args.len()) {
            return Ok(false);
        }
        let class = self.mem.class_of(receiver)?;
        if let Some((method, _)) = self.lookup(class, selector)? {
            if self.argument_count_of(method)? != args.len() {
                return Ok(false);
            }
        }
        self.pop_n(2)?;
        for &a in &args {
            self.push(a)?;
        }
        self.message_selector = selector;
        self.argument_count = args.len();
        self.send_selector_to_class(class)?;
        Ok(true)
    }

    // --- Processes (85-88) ----------------------------------------------------------------

    fn prim_signal(&mut self) -> VmResult<bool> {
        let sema = self.stack_value(0)?;
        self.synchronous_signal(sema)?;
        Ok(true)
    }

    fn prim_wait(&mut self) -> VmResult<bool> {
        let sema = self.stack_value(0)?;
        let excess = self.mem.fetch_pointer(sema, idx::EXCESS_SIGNALS)?;
        if !is_int(excess) {
            return Ok(false);
        }
        if int_value(excess) > 0 {
            self.mem.store_pointer(
                sema,
                idx::EXCESS_SIGNALS,
                int_oop(int_value(excess) - 1).unwrap_or(oop::ZERO),
            )?;
        } else {
            let active = self.active_process()?;
            self.add_last_link(active, sema)?;
            self.suspend_active()?;
        }
        Ok(true)
    }

    fn prim_resume(&mut self) -> VmResult<bool> {
        let process = self.stack_value(0)?;
        self.resume(process)?;
        Ok(true)
    }

    fn prim_suspend(&mut self) -> VmResult<bool> {
        if self.stack_value(0)? != self.active_process()? {
            return Ok(false);
        }
        self.finish(1, oop::NIL)?;
        self.suspend_active()?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floor_division_matches_smalltalk() {
        assert_eq!(floor_div(7, 2), 3);
        assert_eq!(floor_div(-7, 2), -4);
        assert_eq!(floor_div(7, -2), -4);
        assert_eq!(floor_mod(-7, 2), 1);
        assert_eq!(floor_mod(7, -2), -1);
        assert_eq!(-7 / 2, -3); // quo: truncates
    }
}
