//! The bytecode interpreter (Blue Book chapters 27 and 28).
//!
//! It runs all 256 bytecodes of the book, looks methods up through the
//! class's method dictionaries with a global method cache, sends
//! `doesNotUnderstand:`, `cannotReturn:` and `mustBeBoolean` as the book
//! does, and switches processes at safe points (between bytecodes) when a
//! semaphore is signalled, an input word or timer arrives, or the image
//! asks for it. Garbage collection also runs only at safe points.
//!
//! Contexts are heap objects as in the book, but only the context access
//! layer (`context.rs`) touches their fields; it keeps the active context
//! in a buffer, with its instruction and stack pointers cached in `ip` and
//! `sp`. With method frames on (primitive 165), a method runs as a frame
//! and becomes a heap context only when the image could see it; see
//! `context.rs`.

mod context;

use crate::io::Io;
use crate::memory::{Body, MemError, Memory};
use crate::oop::{self, extract_bits, idx, int_oop, int_value, is_int, Oop};
use crate::stats::count;
use std::fmt;

/// Number of entries in the global method cache (a power of two).
const METHOD_CACHE_SIZE: usize = 1024;
/// Run a garbage collection at the next safe point when fewer object-table
/// entries or words than these remain.
const LOW_OOPS: usize = 2048;
const LOW_WORDS: usize = 128 * 1024;
/// With generational collection: after a young collection, collect
/// everything when fewer object-table entries or words than these are free
/// (old garbage piles up between full collections).
const FULL_GC_OOPS: usize = 8192;
const FULL_GC_WORDS: usize = 256 * 1024;
/// Largest body a primitive may allocate, in words. The Blue Book's 16-bit
/// size field (which includes the 2-word header) bounds objects to this.
pub const MAX_BODY_WORDS: usize = 65533;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmError {
    Memory(MemError),
    /// The image or the interpreter reached a state it cannot continue from.
    Fatal(String),
}

impl fmt::Display for VmError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            VmError::Memory(e) => write!(f, "{e}"),
            VmError::Fatal(s) => write!(f, "{s}"),
        }
    }
}

impl std::error::Error for VmError {}

impl From<MemError> for VmError {
    fn from(e: MemError) -> Self {
        VmError::Memory(e)
    }
}

pub type VmResult<T> = Result<T, VmError>;

/// Why `run` stopped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Stop {
    /// The image called the quit primitive (113).
    Quit,
    /// The image called the exitToDebugger primitive (114).
    ExitToDebugger,
    /// A context returned to a nil sender while `halt_on_nil_return` was set.
    Returned(Oop),
    /// The bytecode budget given to `run` was used up.
    BudgetExhausted,
}

#[derive(Clone, Copy, Default)]
struct CacheEntry {
    selector: Oop,
    class: Oop,
    method: Oop,
    primitive: u16,
}

pub struct Interpreter {
    pub mem: Memory,
    // Context registers.
    pub(crate) active_context: Oop,
    pub(crate) home_context: Oop,
    pub(crate) method: Oop,
    pub(crate) receiver: Oop,
    pub(crate) ip: usize,
    pub(crate) sp: usize,
    /// The fields of the active context while it runs (see `context.rs`):
    /// pushes, pops and temporaries of the
    /// running method use this buffer instead of the object memory, whose
    /// copy of the context is brought up to date only at sync points.
    frame: Vec<Oop>,
    /// Method frames waiting for a callee to return, bottom first (see
    /// `context.rs`).
    frames: Vec<context::Suspended>,
    /// Whether sends make method frames instead of heap contexts.
    stack_contexts: bool,
    // Send registers.
    pub(crate) message_selector: Oop,
    pub(crate) argument_count: usize,
    pub(crate) new_method: Oop,
    pub(crate) primitive_index: usize,
    method_cache: Vec<CacheEntry>,
    // Process scheduling (chapter 29).
    pub(crate) new_process_waiting: bool,
    pub(crate) new_process: Oop,
    pub(crate) pending_signals: Vec<Oop>,
    pub(crate) low_space_semaphore: Oop,
    pub(crate) display: Oop,
    pub(crate) cursor: Oop,
    pub(crate) io: Io,
    /// Host windows the image opened (primitives 170-175, `windows.rs`).
    pub(crate) windows: crate::windows::Windows,
    /// Host settings for the image (primitive 177, `settings.rs`).
    pub(crate) host_settings: Vec<(String, String)>,
    /// Names of the settings the image set (primitive 187) since the host
    /// last took them.
    pub(crate) host_settings_changed: Vec<String>,
    pub(crate) files: Option<crate::files::HostFiles>,
    pub(crate) snapshot_name: Vec<u8>,
    pub(crate) stop: Option<Stop>,
    /// When set, returning to a nil sender stops `run` with `Stop::Returned`
    /// instead of sending `cannotReturn:`. Used for headless evaluation.
    pub halt_on_nil_return: bool,
    pub bytecodes_executed: u64,
    /// When set, every executed bytecode is appended (for comparing against
    /// the Xerox trace files).
    pub trace: Option<Vec<u8>>,
    /// When set, every message send is appended as (bytecode count,
    /// selector, whether it was a super send).
    pub send_trace: Option<Vec<(u64, Oop, bool)>>,
    in_super_send: bool,
    /// Reproduce quirks of the Xerox reference VM so that execution matches
    /// its trace files exactly. Off by default.
    pub xerox_trace_compat: bool,
    /// Whether the optional text primitives 103-105 run (`scanning.rs`);
    /// off, the image's Smalltalk code does the work.
    pub(crate) text_primitives: bool,
    /// Whether the LargePositiveInteger primitives 21-37 run (`largeint.rs`).
    pub(crate) large_integer_primitives: bool,
    /// Storage of returned frames for reuse, for the two usual context sizes.
    pub(crate) context_pool: [Vec<Vec<Oop>>; 2],
    pub(crate) context_sizes: [usize; 2],
    /// Performance counters (only with the `stats` feature).
    #[cfg(feature = "stats")]
    pub stats: crate::stats::Stats,
}

impl Interpreter {
    fn blank(mem: Memory) -> Self {
        Interpreter {
            mem,
            active_context: oop::NIL,
            home_context: oop::NIL,
            method: oop::NIL,
            receiver: oop::NIL,
            ip: 0,
            sp: 0,
            frame: Vec::with_capacity(idx::TEMP_FRAME_START + 32),
            frames: Vec::new(),
            stack_contexts: false,
            message_selector: oop::NIL,
            argument_count: 0,
            new_method: oop::NIL,
            primitive_index: 0,
            method_cache: vec![CacheEntry::default(); METHOD_CACHE_SIZE],
            new_process_waiting: false,
            new_process: oop::NIL,
            pending_signals: Vec::new(),
            low_space_semaphore: oop::NIL,
            display: oop::NIL,
            cursor: oop::NIL,
            io: Io::default(),
            windows: Default::default(),
            host_settings: Vec::new(),
            host_settings_changed: Vec::new(),
            files: None,
            snapshot_name: crate::files::DEFAULT_SNAPSHOT_NAME.to_vec(),
            stop: None,
            halt_on_nil_return: false,
            bytecodes_executed: 0,
            trace: None,
            send_trace: None,
            in_super_send: false,
            xerox_trace_compat: false,
            text_primitives: true,
            large_integer_primitives: true,
            context_pool: [Vec::new(), Vec::new()],
            context_sizes: [idx::TEMP_FRAME_START + 12, idx::TEMP_FRAME_START + 32],
            #[cfg(feature = "stats")]
            stats: crate::stats::Stats::default(),
        }
    }

    /// Starts the interpreter on the active process of a loaded image.
    pub fn from_image(mem: Memory) -> VmResult<Self> {
        let mut vm = Self::blank(mem);
        let process = vm.active_process()?;
        let context = vm.mem.fetch_pointer(process, idx::SUSPENDED_CONTEXT)?;
        vm.active_context = context;
        vm.acquire_frame()?;
        vm.release_frame();
        Ok(vm)
    }

    /// Starts the interpreter on a given context (used for tests and for
    /// evaluating expressions headless).
    pub fn with_context(mem: Memory, context: Oop) -> VmResult<Self> {
        let mut vm = Self::blank(mem);
        vm.active_context = context;
        vm.acquire_frame()?;
        vm.release_frame();
        Ok(vm)
    }

    /// The active context; with stack contexts on, 0 while a method frame
    /// runs (see `context.rs`).
    pub fn active_context(&self) -> Oop {
        self.active_context
    }

    /// Runs until the image stops or `budget` bytecodes have executed.
    ///
    /// Between calls the object memory is current: `run` loads the active
    /// context into its buffer when it starts and writes it back when it
    /// returns, so code outside the interpreter may read and change any
    /// object through `mem`, the active context included.
    pub fn run(&mut self, budget: Option<u64>) -> VmResult<Stop> {
        self.acquire_frame()?;
        let result = self.run_loaded(budget);
        let synced = self.sync_out();
        self.release_frame();
        let stop = result?;
        synced?;
        Ok(stop)
    }

    fn run_loaded(&mut self, budget: Option<u64>) -> VmResult<Stop> {
        let limit = budget.map(|b| self.bytecodes_executed.saturating_add(b));
        loop {
            if let Some(stop) = self.stop.take() {
                return Ok(stop);
            }
            if limit.is_some_and(|l| self.bytecodes_executed >= l) {
                return Ok(Stop::BudgetExhausted);
            }
            self.cycle()?;
        }
    }

    /// Executes one bytecode; like `run`, it leaves the object memory
    /// current.
    pub fn step(&mut self) -> VmResult<()> {
        self.acquire_frame()?;
        let result = self.cycle();
        let synced = self.sync_out();
        self.release_frame();
        result?;
        synced
    }

    /// Executes one bytecode (Blue Book `cycle`).
    fn cycle(&mut self) -> VmResult<()> {
        if self.mem.oops_free() < LOW_OOPS || self.mem.words_free() < LOW_WORDS {
            self.collect_for_space()?;
        }
        self.poll_timer();
        if self.new_process_waiting || !self.pending_signals.is_empty() {
            self.check_process_switch()?;
        }
        let bytecode = self.fetch_byte()?;
        self.bytecodes_executed += 1;
        if let Some(t) = &mut self.trace {
            t.push(bytecode);
        }
        self.dispatch(bytecode)
    }

    // --- Memory management --------------------------------------------------

    /// Collects garbage. Safe to call between bytecodes, or inside one as long
    /// as every oop the caller still holds is passed in `extra_roots`.
    pub fn collect_garbage(&mut self, extra_roots: &[Oop]) -> VmResult<usize> {
        let roots = self.gc_roots(extra_roots)?;
        #[cfg(feature = "stats")]
        let started = std::time::Instant::now();
        let freed = self.mem.collect_garbage(roots);
        #[cfg(feature = "stats")]
        {
            self.stats.gcs += 1;
            self.stats.gc_time += started.elapsed();
        }
        // Freed oops may be reused, so drop cached lookups that name one.
        self.prune_method_cache();
        if (self.mem.oops_free() < LOW_OOPS || self.mem.words_free() < LOW_WORDS)
            && self.low_space_semaphore != oop::NIL
        {
            let sema = std::mem::replace(&mut self.low_space_semaphore, oop::NIL);
            self.pending_signals.push(sema);
        }
        Ok(freed)
    }

    /// Collects garbage when space runs low: with generational collection on,
    /// the young generation first, and everything only if that did not free
    /// enough.
    fn collect_for_space(&mut self) -> VmResult<()> {
        if self.mem.generational() {
            self.collect_young()?;
            if self.mem.oops_free() >= FULL_GC_OOPS && self.mem.words_free() >= FULL_GC_WORDS {
                return Ok(());
            }
        }
        self.collect_garbage(&[])?;
        Ok(())
    }

    /// Collects the young generation (see `Memory::collect_young`).
    pub fn collect_young(&mut self) -> VmResult<crate::memory::YoungCollection> {
        let roots = self.gc_roots(&[])?;
        #[cfg(feature = "stats")]
        let started = std::time::Instant::now();
        #[cfg(feature = "stats")]
        let verify = {
            self.stats.young_gcs += 1;
            let every = self.stats.check_young_every;
            every > 0 && self.stats.young_gcs.is_multiple_of(every)
        };
        #[cfg(not(feature = "stats"))]
        let verify = false;
        let result = self.mem.collect_young(&roots, verify);
        #[cfg(feature = "stats")]
        {
            self.stats.young_gc_time += started.elapsed();
            if verify {
                self.stats.young_checks += 1;
                self.stats.young_check_misses += result.missed as u64;
            }
        }
        self.prune_method_cache();
        Ok(result)
    }

    /// Whether generational garbage collection is on.
    pub fn generational_gc(&self) -> bool {
        self.mem.generational()
    }

    /// Turns generational garbage collection on or off, and answers the old
    /// setting.
    pub fn set_generational_gc(&mut self, on: bool) -> bool {
        let old = self.mem.generational();
        if old != on {
            self.mem.set_generational(on);
        }
        old
    }

    /// Turns the text primitives 103-105 on (the default) or off, for
    /// comparing them with the image's Smalltalk code.
    pub fn set_text_primitives(&mut self, on: bool) {
        self.text_primitives = on;
    }

    /// Turns the LargePositiveInteger primitives 21-37 on (the default) or
    /// off, for comparing them with the image's Smalltalk code.
    pub fn set_large_integer_primitives(&mut self, on: bool) {
        self.large_integer_primitives = on;
    }

    /// The garbage collector's roots, after writing the active context's
    /// buffer and registers back into the object memory.
    pub(crate) fn gc_roots(&mut self, extra_roots: &[Oop]) -> VmResult<Vec<Oop>> {
        self.sync_out()?;
        let mut roots: Vec<Oop> = (0..=oop::LAST_SPECIAL_OOP).step_by(2).collect();
        roots.extend_from_slice(&[
            self.new_process,
            self.message_selector,
            self.new_method,
            self.low_space_semaphore,
            self.display,
            self.cursor,
            self.io.input_semaphore,
            self.io.timer_semaphore,
        ]);
        if self.active_context != context::VIRTUAL {
            roots.push(self.active_context);
        }
        self.frame_roots(&mut roots);
        roots.extend(self.windows.roots());
        roots.extend_from_slice(&self.pending_signals);
        roots.extend_from_slice(extra_roots);
        Ok(roots)
    }

    /// Allocates, collecting garbage once and retrying if memory is exhausted.
    pub(crate) fn allocate(&mut self, class: Oop, body: Body, live: &[Oop]) -> VmResult<Oop> {
        count!(self, allocations);
        #[cfg(feature = "stats")]
        if class == oop::CLASS_METHOD_CONTEXT || class == oop::CLASS_BLOCK_CONTEXT {
            self.stats.contexts += 1;
        }
        let o = match self.mem.try_allocate(class, body) {
            Err((MemError::OutOfMemory, body)) => {
                let mut roots = live.to_vec();
                roots.push(class);
                if let Body::Pointers(v) | Body::Method { pointers: v, .. } = &body {
                    roots.extend_from_slice(v);
                }
                self.collect_garbage(&roots)?;
                self.mem.allocate(class, body)?
            }
            other => other.map_err(|(e, _)| e)?,
        };
        Ok(o)
    }

    /// Drops the method-cache entries whose selector, class or method no
    /// longer exists. An entry whose three objects all survived a garbage
    /// collection still describes the same lookup.
    fn prune_method_cache(&mut self) {
        let mem = &self.mem;
        for e in self.method_cache.iter_mut() {
            if e.method != 0
                && !(mem.exists(e.selector) && mem.exists(e.class) && mem.exists(e.method))
            {
                *e = CacheEntry::default();
            }
        }
    }

    pub(crate) fn flush_method_cache(&mut self) {
        self.method_cache.fill(CacheEntry::default());
    }

    /// A SmallInteger field of an object that is not a context.
    pub(crate) fn small_int_field(&self, obj: Oop, index: usize) -> VmResult<i32> {
        let v = self.mem.fetch_pointer(obj, index)?;
        if is_int(v) {
            Ok(int_value(v))
        } else {
            Err(VmError::Fatal(format!(
                "field {index} of {obj:#06x} is not a SmallInteger"
            )))
        }
    }

    #[inline]
    fn top(&self) -> VmResult<Oop> {
        self.stack_value(0)
    }

    // --- Bytecode fetch ------------------------------------------------------

    #[inline]
    fn fetch_byte(&mut self) -> VmResult<u8> {
        let b = self.mem.fetch_byte(self.method, self.ip)?;
        self.ip += 1;
        Ok(b)
    }

    fn literal(&self, index: usize) -> VmResult<Oop> {
        Ok(self
            .mem
            .fetch_pointer(self.method, idx::LITERAL_START + index)?)
    }

    fn jump(&mut self, offset: i32) -> VmResult<()> {
        let target = self.ip as i64 + offset as i64;
        if target < 0 {
            return Err(VmError::Fatal("jump before start of method".into()));
        }
        self.ip = target as usize;
        Ok(())
    }

    // --- Method headers (chapter 27) ------------------------------------------

    pub(crate) fn header_of(&self, method: Oop) -> VmResult<u16> {
        Ok(self.mem.fetch_pointer(method, idx::HEADER)?)
    }

    pub(crate) fn literal_count_of(&self, method: Oop) -> VmResult<usize> {
        Ok(extract_bits(9, 14, self.header_of(method)?) as usize)
    }

    fn header_extension_of(&self, method: Oop) -> VmResult<u16> {
        let count = self.literal_count_of(method)?;
        let index = count.checked_sub(2).ok_or_else(|| {
            VmError::Fatal(format!("method {method:#06x} lacks a header extension"))
        })?;
        Ok(self.mem.fetch_pointer(method, idx::LITERAL_START + index)?)
    }

    pub(crate) fn argument_count_of(&self, method: Oop) -> VmResult<usize> {
        let header = self.header_of(method)?;
        Ok(match extract_bits(0, 2, header) {
            f @ 0..=4 => f as usize,
            5 | 6 => 0,
            _ => extract_bits(2, 6, self.header_extension_of(method)?) as usize,
        })
    }

    fn primitive_index_of(&self, method: Oop) -> VmResult<usize> {
        let header = self.header_of(method)?;
        if extract_bits(0, 2, header) == 7 {
            Ok(extract_bits(7, 14, self.header_extension_of(method)?) as usize)
        } else {
            Ok(0)
        }
    }

    fn method_class_of(&self, method: Oop) -> VmResult<Oop> {
        let count = self.literal_count_of(method)?;
        let index = count
            .checked_sub(1)
            .ok_or_else(|| VmError::Fatal(format!("method {method:#06x} has no class literal")))?;
        let association = self.mem.fetch_pointer(method, idx::LITERAL_START + index)?;
        Ok(self.mem.fetch_pointer(association, idx::VALUE)?)
    }

    // --- Instance specification ---------------------------------------------

    pub(crate) fn instance_spec(&self, class: Oop) -> VmResult<u16> {
        Ok(self.mem.fetch_pointer(class, idx::INSTANCE_SPECIFICATION)?)
    }

    pub(crate) fn fixed_fields_of(&self, class: Oop) -> VmResult<usize> {
        Ok(extract_bits(4, 14, self.instance_spec(class)?) as usize)
    }

    // --- Dispatch (chapter 28) -------------------------------------------------

    fn dispatch(&mut self, b: u8) -> VmResult<()> {
        match b {
            0..=15 => {
                let v = self.mem.fetch_pointer(self.receiver, (b & 15) as usize)?;
                self.push(v)
            }
            16..=31 => {
                let v = self.temporary((b & 15) as usize)?;
                self.push(v)
            }
            32..=63 => {
                let v = self.literal((b & 31) as usize)?;
                self.push(v)
            }
            64..=95 => {
                let assoc = self.literal((b & 31) as usize)?;
                let v = self.mem.fetch_pointer(assoc, idx::VALUE)?;
                self.push(v)
            }
            96..=103 => {
                let v = self.pop()?;
                Ok(self.mem.store_pointer(self.receiver, (b & 7) as usize, v)?)
            }
            104..=111 => {
                let v = self.pop()?;
                self.store_temporary((b & 7) as usize, v)
            }
            112 => self.push(self.receiver),
            113 => self.push(oop::TRUE),
            114 => self.push(oop::FALSE),
            115 => self.push(oop::NIL),
            116 => self.push(oop::MINUS_ONE),
            117 => self.push(oop::ZERO),
            118 => self.push(oop::ONE),
            119 => self.push(oop::TWO),
            120 => self.return_from_message(self.receiver),
            121 => self.return_from_message(oop::TRUE),
            122 => self.return_from_message(oop::FALSE),
            123 => self.return_from_message(oop::NIL),
            124 => {
                let v = self.pop()?;
                self.return_from_message(v)
            }
            125 => {
                let v = self.pop()?;
                let caller = self.sender_of(self.active_context)?;
                self.return_value(v, caller)
            }
            128 => {
                let d = self.fetch_byte()?;
                let i = (d & 63) as usize;
                let v = match d >> 6 {
                    0 => self.mem.fetch_pointer(self.receiver, i)?,
                    1 => self.temporary(i)?,
                    2 => self.literal(i)?,
                    _ => self.mem.fetch_pointer(self.literal(i)?, idx::VALUE)?,
                };
                self.push(v)
            }
            129 | 130 => {
                let d = self.fetch_byte()?;
                let i = (d & 63) as usize;
                let v = self.top()?;
                match d >> 6 {
                    0 => self.mem.store_pointer(self.receiver, i, v)?,
                    1 => self.store_temporary(i, v)?,
                    2 => {
                        return Err(VmError::Fatal(
                            "illegal store into a literal constant".into(),
                        ))
                    }
                    _ => {
                        let assoc = self.literal(i)?;
                        self.mem.store_pointer(assoc, idx::VALUE, v)?
                    }
                }
                if b == 130 {
                    self.pop()?;
                }
                Ok(())
            }
            131 => {
                let d = self.fetch_byte()?;
                let selector = self.literal((d & 31) as usize)?;
                self.send_selector(selector, (d >> 5) as usize)
            }
            132 => {
                let count = self.fetch_byte()? as usize;
                let lit = self.fetch_byte()? as usize;
                let selector = self.literal(lit)?;
                self.send_selector(selector, count)
            }
            133 => {
                let d = self.fetch_byte()?;
                let selector = self.literal((d & 31) as usize)?;
                self.send_super(selector, (d >> 5) as usize)
            }
            134 => {
                let count = self.fetch_byte()? as usize;
                let lit = self.fetch_byte()? as usize;
                let selector = self.literal(lit)?;
                self.send_super(selector, count)
            }
            135 => self.pop().map(|_| ()),
            136 => {
                let v = self.top()?;
                self.push(v)
            }
            137 => {
                let context = self.escape_active()?;
                self.push(context)
            }
            144..=151 => self.jump((b & 7) as i32 + 1),
            152..=159 => self.jump_if(false, (b & 7) as i32 + 1),
            160..=167 => {
                let low = self.fetch_byte()? as i32;
                self.jump(((b & 7) as i32 - 4) * 256 + low)
            }
            168..=171 => {
                let low = self.fetch_byte()? as i32;
                self.jump_if(true, (b & 3) as i32 * 256 + low)
            }
            172..=175 => {
                let low = self.fetch_byte()? as i32;
                self.jump_if(false, (b & 3) as i32 * 256 + low)
            }
            176..=191 => self.arithmetic_selector(b),
            192..=207 => self.common_selector(b),
            208..=255 => {
                let selector = self.literal((b & 15) as usize)?;
                self.send_selector(selector, ((b - 208) >> 4) as usize)
            }
            // 126, 127, 138-143 are unused in the Blue Book.
            _ => Err(VmError::Fatal(format!("unused bytecode {b}"))),
        }
    }

    fn jump_if(&mut self, condition: bool, offset: i32) -> VmResult<()> {
        let v = self.pop()?;
        let (when, otherwise) = if condition {
            (oop::TRUE, oop::FALSE)
        } else {
            (oop::FALSE, oop::TRUE)
        };
        if v == when {
            self.jump(offset)
        } else if v == otherwise {
            Ok(())
        } else {
            self.push(v)?;
            self.send_selector(oop::MUST_BE_BOOLEAN_SELECTOR, 0)
        }
    }

    // --- Returns ---------------------------------------------------------------

    fn return_from_message(&mut self, value: Oop) -> VmResult<()> {
        let sender = self.sender_of(self.home_context)?;
        self.return_value(value, sender)
    }

    fn return_value(&mut self, value: Oop, context: Oop) -> VmResult<()> {
        if context == oop::NIL && self.halt_on_nil_return {
            self.stop = Some(Stop::Returned(value));
            return Ok(());
        }
        // A frame's sender (`VIRTUAL`, the frame below) is always live.
        if context == oop::NIL
            || (context != context::VIRTUAL && self.instruction_pointer_of(context)? == oop::NIL)
        {
            let active = self.escape_active()?;
            self.push(active)?;
            self.push(value)?;
            return self.send_selector(oop::CANNOT_RETURN_SELECTOR, 1);
        }
        self.leave_context(value, context)
    }

    // --- Sends -------------------------------------------------------------------

    fn arithmetic_selector(&mut self, b: u8) -> VmResult<()> {
        // Primitive numbers for + - < > <= >= = ~= * / \\ @ bitShift: // bitAnd: bitOr:
        const PRIMS: [usize; 16] = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 18, 17, 12, 14, 15];
        self.argument_count = 1;
        if self.primitive(PRIMS[(b - 176) as usize])? {
            return Ok(());
        }
        self.send_special(b)
    }

    fn common_selector(&mut self, b: u8) -> VmResult<()> {
        let argc = self.special_selector_argc(b)?;
        self.argument_count = argc;
        let receiver_class = self.mem.class_of(self.stack_value(argc)?)?;
        let done = match b {
            198 => self.primitive(110)?,
            199 => self.primitive(111)?,
            200 if receiver_class == oop::CLASS_METHOD_CONTEXT
                || receiver_class == oop::CLASS_BLOCK_CONTEXT =>
            {
                self.primitive(80)?
            }
            201 | 202 if receiver_class == oop::CLASS_BLOCK_CONTEXT => self.primitive(81)?,
            _ => false,
        };
        if done {
            Ok(())
        } else {
            self.send_special(b)
        }
    }

    fn special_selector_argc(&self, b: u8) -> VmResult<usize> {
        let i = (b - 176) as usize * 2;
        let n = self.mem.fetch_pointer(oop::SPECIAL_SELECTORS, i + 1)?;
        if !is_int(n) || int_value(n) < 0 {
            return Err(VmError::Fatal("bad special selector argument count".into()));
        }
        Ok(int_value(n) as usize)
    }

    fn send_special(&mut self, b: u8) -> VmResult<()> {
        let selector = self
            .mem
            .fetch_pointer(oop::SPECIAL_SELECTORS, (b - 176) as usize * 2)?;
        let argc = self.special_selector_argc(b)?;
        self.send_selector(selector, argc)
    }

    pub(crate) fn send_selector(&mut self, selector: Oop, argc: usize) -> VmResult<()> {
        self.message_selector = selector;
        self.argument_count = argc;
        let receiver = self.stack_value(argc)?;
        let class = self.mem.class_of(receiver)?;
        self.send_selector_to_class(class)
    }

    fn send_super(&mut self, selector: Oop, argc: usize) -> VmResult<()> {
        self.message_selector = selector;
        self.argument_count = argc;
        let method_class = self.method_class_of(self.method)?;
        let superclass = self.mem.fetch_pointer(method_class, idx::SUPERCLASS)?;
        self.in_super_send = true;
        let result = self.send_selector_to_class(superclass);
        self.in_super_send = false;
        result
    }

    pub(crate) fn send_selector_to_class(&mut self, class: Oop) -> VmResult<()> {
        if let Some(t) = &mut self.send_trace {
            t.push((
                self.bytecodes_executed,
                self.message_selector,
                self.in_super_send,
            ));
        }
        self.find_new_method_in_class(class)?;
        self.execute_new_method()
    }

    /// Looks up `selector` starting at `class` without handling
    /// doesNotUnderstand:. Uses and fills the method cache.
    pub(crate) fn lookup(&mut self, class: Oop, selector: Oop) -> VmResult<Option<(Oop, usize)>> {
        let h = (((selector ^ class) >> 1) as usize) & (METHOD_CACHE_SIZE - 1);
        count!(self, lookups);
        let e = self.method_cache[h];
        if e.selector == selector && e.class == class && e.method != 0 {
            return Ok(Some((e.method, e.primitive as usize)));
        }
        count!(self, cache_misses);
        let mut current = class;
        while current != oop::NIL {
            let dict = self.mem.fetch_pointer(current, idx::MESSAGE_DICTIONARY)?;
            if let Some(method) = self.lookup_in_dictionary(dict, selector)? {
                let primitive = self.primitive_index_of(method)?;
                self.method_cache[h] = CacheEntry {
                    selector,
                    class,
                    method,
                    primitive: primitive as u16,
                };
                return Ok(Some((method, primitive)));
            }
            current = self.mem.fetch_pointer(current, idx::SUPERCLASS)?;
        }
        Ok(None)
    }

    /// Blue Book `lookupMethodInDictionary:`: open hashing on the selector's
    /// object pointer, linear probing, stopping at nil.
    fn lookup_in_dictionary(&self, dict: Oop, selector: Oop) -> VmResult<Option<Oop>> {
        let length = self.mem.word_length_of(dict)?;
        if length <= idx::SELECTOR_START {
            return Ok(None);
        }
        let mask = length - idx::SELECTOR_START - 1;
        let mut index = (mask & (selector >> 1) as usize) + idx::SELECTOR_START;
        let mut wrapped = false;
        loop {
            let next = self.mem.fetch_pointer(dict, index)?;
            if next == oop::NIL {
                return Ok(None);
            }
            if next == selector {
                let methods = self.mem.fetch_pointer(dict, idx::METHOD_ARRAY)?;
                return Ok(Some(
                    self.mem
                        .fetch_pointer(methods, index - idx::SELECTOR_START)?,
                ));
            }
            index += 1;
            if index == length {
                if wrapped {
                    return Ok(None);
                }
                wrapped = true;
                index = idx::SELECTOR_START;
            }
        }
    }

    fn find_new_method_in_class(&mut self, class: Oop) -> VmResult<()> {
        if let Some((method, primitive)) = self.lookup(class, self.message_selector)? {
            self.new_method = method;
            self.primitive_index = primitive;
            return Ok(());
        }
        if self.message_selector == oop::DOES_NOT_UNDERSTAND_SELECTOR {
            return Err(VmError::Fatal(
                "recursive not understood error encountered".into(),
            ));
        }
        self.create_actual_message()?;
        self.message_selector = oop::DOES_NOT_UNDERSTAND_SELECTOR;
        self.find_new_method_in_class(class)
    }

    fn create_actual_message(&mut self) -> VmResult<()> {
        let argc = self.argument_count;
        let mut args = Vec::with_capacity(argc);
        for i in (0..argc).rev() {
            args.push(self.stack_value(i)?);
        }
        let array = self.allocate(oop::CLASS_ARRAY, Body::Pointers(args), &[])?;
        let message = self.allocate(
            oop::CLASS_MESSAGE,
            Body::Pointers(vec![self.message_selector, array]),
            &[array],
        )?;
        self.pop_n(argc)?;
        self.push(message)?;
        self.argument_count = 1;
        Ok(())
    }

    pub(crate) fn execute_new_method(&mut self) -> VmResult<()> {
        if !self.primitive_response()? {
            self.activate_new_method()?;
        }
        Ok(())
    }

    fn primitive_response(&mut self) -> VmResult<bool> {
        if self.primitive_index == 0 {
            let header = self.header_of(self.new_method)?;
            match extract_bits(0, 2, header) {
                5 => Ok(true), // return self: the receiver is already on top
                6 => {
                    let field = extract_bits(3, 7, header) as usize;
                    let receiver = self.top()?;
                    let Ok(v) = self.field_of(receiver, field) else {
                        return Ok(false);
                    };
                    self.pop()?;
                    self.push(v)?;
                    Ok(true)
                }
                _ => Ok(false),
            }
        } else {
            self.primitive(self.primitive_index)
        }
    }

    // --- Process scheduling (chapter 29) ----------------------------------------

    pub(crate) fn scheduler(&self) -> VmResult<Oop> {
        Ok(self
            .mem
            .fetch_pointer(oop::SCHEDULER_ASSOCIATION, idx::VALUE)?)
    }

    pub(crate) fn active_process(&self) -> VmResult<Oop> {
        if self.new_process_waiting {
            Ok(self.new_process)
        } else {
            Ok(self
                .mem
                .fetch_pointer(self.scheduler()?, idx::ACTIVE_PROCESS)?)
        }
    }

    /// Queues a Semaphore signal from outside the interpreter (timer, input).
    pub fn signal_semaphore_async(&mut self, semaphore: Oop) {
        if semaphore != oop::NIL {
            self.pending_signals.push(semaphore);
        }
    }

    fn check_process_switch(&mut self) -> VmResult<()> {
        let signals = std::mem::take(&mut self.pending_signals);
        for s in signals {
            self.synchronous_signal(s)?;
        }
        if self.new_process_waiting {
            self.new_process_waiting = false;
            let scheduler = self.scheduler()?;
            let old = self.mem.fetch_pointer(scheduler, idx::ACTIVE_PROCESS)?;
            let active = self.escape_active()?;
            self.sync_out()?;
            self.mem
                .store_pointer(old, idx::SUSPENDED_CONTEXT, active)?;
            self.mem
                .store_pointer(scheduler, idx::ACTIVE_PROCESS, self.new_process)?;
            let context = self
                .mem
                .fetch_pointer(self.new_process, idx::SUSPENDED_CONTEXT)?;
            self.new_process = oop::NIL;
            self.enter_context(context)?;
        }
        Ok(())
    }

    pub(crate) fn synchronous_signal(&mut self, semaphore: Oop) -> VmResult<()> {
        if self.is_empty_list(semaphore)? {
            let excess = self.small_int_field(semaphore, idx::EXCESS_SIGNALS)?;
            if let Some(v) = int_oop(excess + 1) {
                self.mem.store_pointer(semaphore, idx::EXCESS_SIGNALS, v)?;
            }
            Ok(())
        } else {
            let process = self.remove_first_link(semaphore)?;
            self.resume(process)
        }
    }

    pub(crate) fn transfer_to(&mut self, process: Oop) {
        self.new_process_waiting = true;
        self.new_process = process;
    }

    fn wake_highest_priority(&mut self) -> VmResult<Oop> {
        let lists = self
            .mem
            .fetch_pointer(self.scheduler()?, idx::PROCESS_LISTS)?;
        let mut priority = self.mem.length_of(lists)?;
        while priority > 0 {
            let list = self.mem.fetch_pointer(lists, priority - 1)?;
            if !self.is_empty_list(list)? {
                return self.remove_first_link(list);
            }
            priority -= 1;
        }
        Err(VmError::Fatal("no runnable process".into()))
    }

    pub(crate) fn suspend_active(&mut self) -> VmResult<()> {
        let p = self.wake_highest_priority()?;
        self.transfer_to(p);
        Ok(())
    }

    pub(crate) fn sleep(&mut self, process: Oop) -> VmResult<()> {
        let priority = self.small_int_field(process, idx::PRIORITY)?;
        let lists = self
            .mem
            .fetch_pointer(self.scheduler()?, idx::PROCESS_LISTS)?;
        let index = usize::try_from(priority - 1)
            .map_err(|_| VmError::Fatal("bad process priority".into()))?;
        let list = self.mem.fetch_pointer(lists, index)?;
        self.add_last_link(process, list)
    }

    pub(crate) fn resume(&mut self, process: Oop) -> VmResult<()> {
        let active = self.active_process()?;
        let active_priority = self.small_int_field(active, idx::PRIORITY)?;
        let new_priority = self.small_int_field(process, idx::PRIORITY)?;
        if new_priority > active_priority {
            self.sleep(active)?;
            self.transfer_to(process);
            Ok(())
        } else {
            self.sleep(process)
        }
    }

    pub(crate) fn is_empty_list(&self, list: Oop) -> VmResult<bool> {
        Ok(self.mem.fetch_pointer(list, idx::FIRST_LINK)? == oop::NIL)
    }

    pub(crate) fn add_last_link(&mut self, link: Oop, list: Oop) -> VmResult<()> {
        if self.is_empty_list(list)? {
            self.mem.store_pointer(list, idx::FIRST_LINK, link)?;
        } else {
            let last = self.mem.fetch_pointer(list, idx::LAST_LINK)?;
            self.mem.store_pointer(last, idx::NEXT_LINK, link)?;
        }
        self.mem.store_pointer(list, idx::LAST_LINK, link)?;
        self.mem.store_pointer(link, idx::MY_LIST, list)?;
        Ok(())
    }

    pub(crate) fn remove_first_link(&mut self, list: Oop) -> VmResult<Oop> {
        let first = self.mem.fetch_pointer(list, idx::FIRST_LINK)?;
        let last = self.mem.fetch_pointer(list, idx::LAST_LINK)?;
        if first == last {
            self.mem.store_pointer(list, idx::FIRST_LINK, oop::NIL)?;
            self.mem.store_pointer(list, idx::LAST_LINK, oop::NIL)?;
        } else {
            let next = self.mem.fetch_pointer(first, idx::NEXT_LINK)?;
            self.mem.store_pointer(list, idx::FIRST_LINK, next)?;
        }
        self.mem.store_pointer(first, idx::NEXT_LINK, oop::NIL)?;
        Ok(first)
    }

    pub(crate) fn request_stop(&mut self, stop: Stop) {
        self.stop = Some(stop);
    }
}
