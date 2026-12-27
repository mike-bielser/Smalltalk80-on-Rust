//! The context access layer: the only code that reads or writes the fields
//! of MethodContexts and BlockContexts (Blue Book chapter 27).
//!
//! Everything else in the VM goes through the named accessors below
//! (`sender_of`, `home_of`, `temporary_of`, `push`, ...), so that a context
//! can be held in more than one way without its users knowing. Today there
//! are two: the active context lives in the interpreter's buffer
//! (`Interpreter::frame`), every other context is a heap object.
//!
//! # The active context's buffer
//!
//! While the interpreter runs, the active context's fields live in `frame`,
//! and its body in the object memory may be stale. The memory copy is
//! brought up to date (`sync_out`) at these sync points:
//!
//! * a context switch: a send, a return, a block starting, a process switch
//!   (the outgoing context is written back, the incoming one loaded);
//! * a garbage collection (`gc_roots`), which a snapshot also does;
//! * a primitive that reads or writes the active context as an object
//!   (`at:`, `at:put:`, `size`, `instVarAt:`, `instVarAt:put:`), see
//!   `with_memory_current`;
//! * `run` and `step` returning, so that code outside the interpreter sees
//!   a current memory; they load the buffer again when called.
//!
//! Debug builds make the object memory refuse `fetch_pointer` and
//! `store_pointer` on the buffered context, to find any access that misses
//! the buffer.
//!
//! # Method frames (stack contexts)
//!
//! With stack contexts on (primitive 165, `HostVM stackContexts:`), a send
//! that activates a method makes no MethodContext object. The new context
//! is a *frame*: its fields live in the buffer while it runs, and in
//! `frames` while it waits for a callee to return. A frame has no oop:
//! `active_context` is `VIRTUAL` (0, never an object) while a frame runs,
//! and a frame's sender field holds `VIRTUAL` when its sender is the frame
//! below it in `frames`.
//!
//! So the active context is either a heap context or the top of a chain of
//! frames, and the frames always sit above the heap contexts: the bottom
//! frame's sender is a heap context (or nil), and no heap context has a
//! frame as its sender.
//!
//! A frame turns into a heap context when the image could see it:
//! `thisContext`, starting a block (which
//! records the caller), a process switch, a snapshot, `cannotReturn:`.
//! `materialize` then makes heap contexts for the active frame and every
//! frame below it, with the right sender links, and empties `frames`; the
//! image never sees a frame. Frames are garbage collection roots
//! (`gc_roots`). Contexts the image enumerates (`someInstance`) are only
//! heap contexts, so a running frame is not among them.
//!
//! Between `run` calls the frames are not in the object memory, and
//! `Interpreter::active_context` answers `VIRTUAL` while a frame runs.

use super::{Interpreter, VmError, VmResult};

/// The `active_context` of a running frame, and the sender field of a frame
/// whose sender is the frame below it. Oop 0 is never an object.
pub(crate) const VIRTUAL: Oop = 0;

/// A method frame waiting for a callee to return: its fields, and the
/// registers it had when it made the send (its instruction and stack
/// pointers go into the fields only when it is made a heap context).
pub(crate) struct Suspended {
    fields: Vec<Oop>,
    ip: usize,
    sp: usize,
    receiver: Oop,
    method: Oop,
}

/// Frames kept before the whole chain is turned into heap contexts, so
/// that a runaway recursion meets the object memory's limits as before.
const MAX_FRAMES: usize = 4096;

/// Frame bodies kept for reuse, per size.
const POOL_LIMIT: usize = 64;

use crate::memory::{Body, MemError};
use crate::oop::{self, idx, int_oop, int_value, is_int, Oop};

impl Interpreter {
    // --- Buffer and sync points ----------------------------------------------

    /// Loads the active context's fields into the buffer.
    pub(crate) fn load_frame(&mut self) -> VmResult<()> {
        debug_assert_ne!(self.active_context, VIRTUAL, "a frame has no heap copy");
        if self.active_context == oop::NIL {
            self.frame.clear();
            return Ok(());
        }
        self.mem
            .copy_pointers_out(self.active_context, &mut self.frame)?;
        self.guard_frame();
        Ok(())
    }

    /// Writes the buffer back into the active context's body (the
    /// instruction and stack pointers only as last stored in the buffer).
    fn flush_frame(&mut self) -> VmResult<()> {
        if self.active_context == oop::NIL || self.active_context == VIRTUAL {
            return Ok(());
        }
        self.mem
            .copy_pointers_in(self.active_context, &self.frame)?;
        Ok(())
    }

    /// Brings the object memory up to date: the instruction and stack
    /// pointers into the buffer, and the buffer into the active context.
    pub(crate) fn sync_out(&mut self) -> VmResult<()> {
        self.store_context_registers()?;
        self.flush_frame()
    }

    /// Starts running from the object memory: loads the buffer and the
    /// registers from the active context.
    pub(crate) fn acquire_frame(&mut self) -> VmResult<()> {
        // A running frame lives only in the buffer, which stays current.
        if self.active_context == oop::NIL || self.active_context == VIRTUAL {
            return Ok(());
        }
        self.load_frame()?;
        self.fetch_context_registers()
    }

    /// Debug builds: lets the object memory serve the active context again,
    /// once it is current.
    pub(crate) fn release_frame(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.mem.frame_guard = 0;
        }
    }

    /// Debug builds: makes the object memory refuse the buffered context.
    fn guard_frame(&mut self) {
        #[cfg(debug_assertions)]
        {
            self.mem.frame_guard = self.active_context;
        }
    }

    /// Runs `f`, a primitive whose receiver or argument is the active
    /// context, with the object memory current: a sync point. If the
    /// primitive `writes` into objects, the buffer is loaded again
    /// afterwards, keeping the result the primitive pushed.
    pub(crate) fn with_memory_current(
        &mut self,
        writes: bool,
        f: impl FnOnce(&mut Self) -> VmResult<bool>,
    ) -> VmResult<bool> {
        self.sync_out()?;
        self.release_frame();
        let result = f(self);
        let reloaded = if writes {
            let top = self.frame_field(self.sp);
            self.load_frame().and_then(|_| match (&result, top) {
                (Ok(true), Ok(v)) => self.set_frame_field(self.sp, v),
                _ => Ok(()),
            })
        } else {
            self.guard_frame();
            Ok(())
        };
        let done = result?;
        reloaded?;
        Ok(done)
    }

    // --- Field access (private: users call the named accessors) --------------

    #[inline]
    fn ctx_fetch(&self, context: Oop, index: usize) -> VmResult<Oop> {
        if context == self.active_context {
            self.frame_field(index)
        } else {
            Ok(self.mem.fetch_pointer(context, index)?)
        }
    }

    #[inline]
    fn ctx_store(&mut self, context: Oop, index: usize, value: Oop) -> VmResult<()> {
        if context == self.active_context {
            self.set_frame_field(index, value)
        } else {
            Ok(self.mem.store_pointer(context, index, value)?)
        }
    }

    #[inline]
    fn frame_field(&self, index: usize) -> VmResult<Oop> {
        match self.frame.get(index) {
            Some(&v) => Ok(v),
            None => Err(self.frame_bounds(index)),
        }
    }

    #[inline]
    fn set_frame_field(&mut self, index: usize, value: Oop) -> VmResult<()> {
        match self.frame.get_mut(index) {
            Some(slot) => {
                *slot = value;
                Ok(())
            }
            None => Err(self.frame_bounds(index)),
        }
    }

    #[cold]
    fn frame_bounds(&self, index: usize) -> VmError {
        VmError::Memory(MemError::IndexOutOfBounds {
            oop: self.active_context,
            index,
        })
    }

    fn ctx_small_int(&self, context: Oop, index: usize) -> VmResult<i32> {
        let v = self.ctx_fetch(context, index)?;
        if is_int(v) {
            Ok(int_value(v))
        } else {
            Err(VmError::Fatal(format!(
                "field {index} of {context:#06x} is not a SmallInteger"
            )))
        }
    }

    // --- Named accessors ------------------------------------------------------

    /// The number of fields of `context`.
    pub(crate) fn context_size(&self, context: Oop) -> VmResult<usize> {
        if context == self.active_context {
            Ok(self.frame.len())
        } else {
            Ok(self.mem.length_of(context)?)
        }
    }

    /// A method context's sender, or a block context's caller.
    #[inline]
    pub(crate) fn sender_of(&self, context: Oop) -> VmResult<Oop> {
        self.ctx_fetch(context, idx::SENDER)
    }

    /// The instruction pointer field (nil once the context has returned).
    pub(crate) fn instruction_pointer_of(&self, context: Oop) -> VmResult<Oop> {
        self.ctx_fetch(context, idx::INSTRUCTION_POINTER)
    }

    /// Whether `context` is a BlockContext: its method field holds the
    /// argument count, a SmallInteger.
    pub(crate) fn is_block_context(&self, context: Oop) -> VmResult<bool> {
        Ok(is_int(self.ctx_fetch(context, idx::METHOD)?))
    }

    /// A block context's home context.
    pub(crate) fn home_of(&self, block: Oop) -> VmResult<Oop> {
        self.ctx_fetch(block, idx::HOME)
    }

    /// Field `field` of `object`, which may be the active context (for a
    /// quick "return instance variable" method).
    pub(crate) fn field_of(&self, object: Oop, field: usize) -> VmResult<Oop> {
        self.ctx_fetch(object, field)
    }

    /// Temporary `index` of the active method (in its home context).
    #[inline]
    pub(crate) fn temporary(&self, index: usize) -> VmResult<Oop> {
        self.ctx_fetch(self.home_context, idx::TEMP_FRAME_START + index)
    }

    /// Stores into temporary `index` of the active method.
    #[inline]
    pub(crate) fn store_temporary(&mut self, index: usize, value: Oop) -> VmResult<()> {
        self.ctx_store(self.home_context, idx::TEMP_FRAME_START + index, value)
    }

    /// Whether `block` is a BlockContext that takes `n` arguments and has
    /// room for them.
    pub(crate) fn block_accepts(&self, block: Oop, n: usize) -> VmResult<bool> {
        if is_int(block) || self.mem.class_of(block)? != oop::CLASS_BLOCK_CONTEXT {
            return Ok(false);
        }
        let expected = self.ctx_fetch(block, idx::BLOCK_ARGUMENT_COUNT)?;
        Ok(is_int(expected)
            && int_value(expected) == n as i32
            && idx::TEMP_FRAME_START + n <= self.context_size(block)?)
    }

    // --- Context registers ---------------------------------------------------

    /// Loads the registers (home, receiver, method, ip, sp) from the active
    /// context.
    pub(crate) fn fetch_context_registers(&mut self) -> VmResult<()> {
        let ctx = self.active_context;
        self.home_context = if self.is_block_context(ctx)? {
            self.frame_field(idx::HOME)?
        } else {
            ctx
        };
        self.receiver = self.ctx_fetch(self.home_context, idx::RECEIVER)?;
        self.method = self.ctx_fetch(self.home_context, idx::METHOD)?;
        let ip = self.ctx_small_int(ctx, idx::INSTRUCTION_POINTER)? - 1;
        let sp = self.ctx_small_int(ctx, idx::STACK_POINTER)? + idx::TEMP_FRAME_START as i32 - 1;
        if ip < 0 || sp < idx::TEMP_FRAME_START as i32 - 1 {
            return Err(VmError::Fatal(format!(
                "context {ctx:#06x} has invalid ip {ip} or sp {sp}"
            )));
        }
        self.ip = ip as usize;
        self.sp = sp as usize;
        Ok(())
    }

    /// Stores the instruction and stack pointers into the buffer.
    pub(crate) fn store_context_registers(&mut self) -> VmResult<()> {
        if self.active_context == oop::NIL {
            return Ok(());
        }
        let ip = Self::ip_oop(self.ip)?;
        let sp = Self::sp_oop(self.sp)?;
        self.set_frame_field(idx::INSTRUCTION_POINTER, ip)?;
        self.set_frame_field(idx::STACK_POINTER, sp)
    }

    /// The instruction pointer field for the register value `ip`.
    fn ip_oop(ip: usize) -> VmResult<Oop> {
        int_oop(ip as i32 + 1).ok_or_else(|| VmError::Fatal("ip overflow".into()))
    }

    /// The stack pointer field for the register value `sp`.
    fn sp_oop(sp: usize) -> VmResult<Oop> {
        int_oop((sp + 1 - idx::TEMP_FRAME_START) as i32)
            .ok_or_else(|| VmError::Fatal("sp overflow".into()))
    }

    /// Switches to `context`: writes the outgoing context back and loads
    /// the incoming one.
    pub(crate) fn new_active_context(&mut self, context: Oop) -> VmResult<()> {
        self.sync_out()?;
        self.enter_context(context)
    }

    /// Makes `context` active after the outgoing context was written back.
    pub(crate) fn enter_context(&mut self, context: Oop) -> VmResult<()> {
        self.active_context = context;
        self.load_frame()?;
        self.fetch_context_registers()
    }

    // --- Stack -----------------------------------------------------------------

    #[inline]
    pub(crate) fn push(&mut self, value: Oop) -> VmResult<()> {
        self.sp += 1;
        self.set_frame_field(self.sp, value)
    }

    #[inline]
    pub(crate) fn pop(&mut self) -> VmResult<Oop> {
        let v = self.stack_value(0)?;
        self.sp -= 1;
        Ok(v)
    }

    #[inline]
    pub(crate) fn pop_n(&mut self, n: usize) -> VmResult<()> {
        if self.sp + 1 < idx::TEMP_FRAME_START + n {
            return Err(VmError::Fatal("stack underflow".into()));
        }
        self.sp -= n;
        Ok(())
    }

    #[inline]
    pub(crate) fn stack_value(&self, offset: usize) -> VmResult<Oop> {
        let i = self
            .sp
            .checked_sub(offset)
            .filter(|&i| i >= idx::TEMP_FRAME_START)
            .ok_or_else(|| VmError::Fatal("stack underflow".into()))?;
        self.frame_field(i)
    }

    /// Removes the stack value `offset` below the top, moving the values
    /// above it down.
    pub(crate) fn remove_stack_value(&mut self, offset: usize) -> VmResult<()> {
        let removed = self
            .sp
            .checked_sub(offset)
            .filter(|&i| i >= idx::TEMP_FRAME_START)
            .ok_or_else(|| VmError::Fatal("stack underflow".into()))?;
        for i in removed..self.sp {
            let v = self.frame_field(i + 1)?;
            self.set_frame_field(i, v)?;
        }
        self.sp -= 1;
        Ok(())
    }

    /// Whether the active context's stack has room for `push` values after
    /// popping `pop`.
    pub(crate) fn stack_has_room(&self, pop: usize, push: usize) -> bool {
        self.sp + push < self.frame.len() + pop
    }

    // --- Making, starting and leaving contexts --------------------------------

    /// Activates `self.new_method` for the receiver and arguments on the
    /// stack (Blue Book `activateNewMethod`).
    pub(crate) fn activate_new_method(&mut self) -> VmResult<()> {
        let header = self.header_of(self.new_method)?;
        let stack_size = if oop::extract_bits(8, 8, header) == 1 {
            32
        } else {
            12
        };
        let temp_count = oop::extract_bits(3, 7, header) as usize;
        let literal_count = oop::extract_bits(9, 14, header) as usize;
        let argc = self.argument_count;
        let size = idx::TEMP_FRAME_START + stack_size.max(temp_count);
        let mut fields = self.new_context_fields(size);
        fields[idx::SENDER] = self.active_context;
        fields[idx::INSTRUCTION_POINTER] =
            int_oop(((literal_count + idx::LITERAL_START) * 2 + 1) as i32)
                .ok_or_else(|| VmError::Fatal("method too large".into()))?;
        fields[idx::STACK_POINTER] = int_oop(temp_count as i32).unwrap_or(oop::ZERO);
        fields[idx::METHOD] = self.new_method;
        if argc > temp_count {
            return Err(VmError::Fatal(
                "method has fewer temporaries than arguments".into(),
            ));
        }
        for i in 0..=argc {
            fields[idx::RECEIVER + i] = self.stack_value(argc - i)?;
        }
        if self.stack_contexts {
            self.pop_n(argc + 1)?;
            let ip = (literal_count + idx::LITERAL_START) * 2;
            let sp = idx::TEMP_FRAME_START + temp_count - 1;
            return self.push_frame(fields, ip, sp);
        }
        let context = self.allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields), &[])?;
        self.pop_n(argc + 1)?;
        self.new_active_context(context)
    }

    /// Suspends the active context and runs `fields` as a new frame, with
    /// the instruction and stack pointers `ip` and `sp`. Its sender field
    /// is already the active context (`VIRTUAL` for a frame).
    fn push_frame(&mut self, mut fields: Vec<Oop>, ip: usize, sp: usize) -> VmResult<()> {
        if self.frames.len() >= MAX_FRAMES {
            self.materialize()?;
            fields[idx::SENDER] = self.active_context;
        }
        if self.active_context == VIRTUAL {
            let caller = std::mem::replace(&mut self.frame, fields);
            self.frames.push(Suspended {
                fields: caller,
                ip: self.ip,
                sp: self.sp,
                receiver: self.receiver,
                method: self.method,
            });
        } else {
            // A heap context (it has no frames below it): write it back.
            self.sync_out()?;
            let caller = std::mem::replace(&mut self.frame, fields);
            self.pool_context_body(caller);
            self.active_context = VIRTUAL;
            self.release_frame();
        }
        self.home_context = VIRTUAL;
        self.receiver = self.frame[idx::RECEIVER];
        self.method = self.frame[idx::METHOD];
        self.ip = ip;
        self.sp = sp;
        Ok(())
    }

    /// Turns the running frame and every frame below it into heap
    /// contexts, so that the active context has an oop that the image may
    /// hold. Does nothing when the active context is a heap context.
    pub(crate) fn materialize(&mut self) -> VmResult<()> {
        if self.active_context != VIRTUAL {
            return Ok(());
        }
        self.store_context_registers()?;
        // Bottom up, so each frame's sender has an oop when it is made. A
        // frame waiting in `frames` stays a garbage collection root until
        // it is taken; the one being made is a root through `allocate`.
        #[cfg(debug_assertions)]
        let mut check = FrameCheck::new(self);
        let mut below = VIRTUAL;
        for i in 0..self.frames.len() {
            let s = &mut self.frames[i];
            let mut fields = std::mem::take(&mut s.fields);
            let (ip, sp) = (s.ip, s.sp);
            fields[idx::INSTRUCTION_POINTER] = Self::ip_oop(ip)?;
            fields[idx::STACK_POINTER] = Self::sp_oop(sp)?;
            if fields[idx::SENDER] == VIRTUAL {
                fields[idx::SENDER] = below;
            }
            below = self.allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields), &[])?;
            #[cfg(debug_assertions)]
            check.made.push(below);
        }
        self.frames.clear();
        if self.frame[idx::SENDER] == VIRTUAL {
            self.frame[idx::SENDER] = below;
        }
        let fields = self.frame.clone();
        let context = self.allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields), &[])?;
        self.active_context = context;
        // A method frame is its own home.
        self.home_context = context;
        #[cfg(debug_assertions)]
        {
            check.made.push(context);
            check.verify(self);
        }
        self.guard_frame();
        Ok(())
    }

    /// The active context as an object the image may hold: a running
    /// frame is made a heap context.
    pub(crate) fn escape_active(&mut self) -> VmResult<Oop> {
        self.materialize()?;
        Ok(self.active_context)
    }

    /// The fields of a new context of `size` fields, all nil, reusing the
    /// storage of a returned frame when there is one.
    pub(crate) fn new_context_fields(&mut self, size: usize) -> Vec<Oop> {
        let pool = if size == self.context_sizes[0] {
            &mut self.context_pool[0]
        } else if size == self.context_sizes[1] {
            &mut self.context_pool[1]
        } else {
            return vec![oop::NIL; size];
        };
        match pool.pop() {
            Some(mut v) => {
                v.clear();
                v.resize(size, oop::NIL);
                v
            }
            None => vec![oop::NIL; size],
        }
    }

    /// Keeps the storage of a frame that has gone for `new_context_fields`.
    fn pool_context_body(&mut self, v: Vec<Oop>) {
        for k in 0..2 {
            if v.len() == self.context_sizes[k] && self.context_pool[k].len() < POOL_LIMIT {
                self.context_pool[k].push(v);
                return;
            }
        }
    }

    /// Turns method frames on or off, and answers the old setting. Turning
    /// them off makes heap contexts of the frames there are.
    pub fn set_stack_contexts(&mut self, on: bool) -> VmResult<bool> {
        let old = self.stack_contexts;
        if !on {
            self.materialize()?;
        }
        self.stack_contexts = on;
        Ok(old)
    }

    /// Whether sends make method frames instead of heap contexts.
    pub fn stack_contexts(&self) -> bool {
        self.stack_contexts
    }

    /// Adds the oops held by frames to `roots`.
    pub(crate) fn frame_roots(&self, roots: &mut Vec<Oop>) {
        if self.active_context == VIRTUAL {
            roots.extend(self.frame.iter().copied().filter(|&o| o != VIRTUAL));
        }
        for f in &self.frames {
            roots.extend(f.fields.iter().copied().filter(|&o| o != VIRTUAL));
        }
    }

    /// Makes a method context with no sender and a nil receiver that runs
    /// `method` (which has `literal_count` literals) from its start, for
    /// evaluating code in a new process.
    pub(crate) fn make_doit_context(&mut self, method: Oop, literal_count: usize) -> VmResult<Oop> {
        let mut fields = vec![oop::NIL; idx::TEMP_FRAME_START + 12];
        fields[idx::INSTRUCTION_POINTER] =
            int_oop(((literal_count + idx::LITERAL_START) * 2 + 1) as i32)
                .ok_or_else(|| VmError::Fatal("method too large".into()))?;
        fields[idx::STACK_POINTER] = oop::ZERO;
        fields[idx::METHOD] = method;
        self.allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields), &[method])
    }

    /// Makes a BlockContext for `context` (a method or block context) whose
    /// code starts at `initial_ip` (Blue Book `primitiveBlockCopy`).
    pub(crate) fn make_block_context(
        &mut self,
        context: Oop,
        arg_count: Oop,
        initial_ip: Oop,
    ) -> VmResult<Oop> {
        let home = if self.is_block_context(context)? {
            self.home_of(context)?
        } else {
            context
        };
        let size = self.context_size(home)?;
        let mut fields = vec![oop::NIL; size];
        fields[idx::INITIAL_IP] = initial_ip;
        fields[idx::INSTRUCTION_POINTER] = initial_ip;
        fields[idx::STACK_POINTER] = oop::ZERO;
        fields[idx::BLOCK_ARGUMENT_COUNT] = arg_count;
        fields[idx::HOME] = home;
        self.allocate(oop::CLASS_BLOCK_CONTEXT, Body::Pointers(fields), &[])
    }

    /// Starts `block` with `args`, which the caller has already checked,
    /// after popping `pop` values.
    pub(crate) fn start_block(&mut self, block: Oop, args: &[Oop], pop: usize) -> VmResult<()> {
        self.pop_n(pop)?;
        // The block records its caller, which so escapes.
        let caller = self.escape_active()?;
        // Write the caller back first: `block` may be the active context
        // itself (a block that starts itself again).
        self.sync_out()?;
        for (i, &a) in args.iter().enumerate() {
            self.ctx_store(block, idx::TEMP_FRAME_START + i, a)?;
        }
        let initial_ip = self.ctx_fetch(block, idx::INITIAL_IP)?;
        self.ctx_store(block, idx::INSTRUCTION_POINTER, initial_ip)?;
        let sp = int_oop(args.len() as i32)
            .ok_or_else(|| VmError::Fatal("too many block arguments".into()))?;
        self.ctx_store(block, idx::STACK_POINTER, sp)?;
        self.ctx_store(block, idx::CALLER, caller)?;
        if block == self.active_context {
            self.flush_frame()?;
        }
        self.enter_context(block)
    }

    /// Leaves the active context for `context`, which receives `value`
    /// (Blue Book `returnToActiveContext:` with the exited context's sender
    /// and instruction pointer set to nil).
    pub(crate) fn leave_context(&mut self, value: Oop, context: Oop) -> VmResult<()> {
        if self.active_context == VIRTUAL {
            return self.pop_frame(value, context);
        }
        self.set_frame_field(idx::SENDER, oop::NIL)?;
        self.set_frame_field(idx::INSTRUCTION_POINTER, oop::NIL)?;
        self.flush_frame()?;
        self.enter_context(context)?;
        self.push(value)
    }

    /// Leaves the running frame for `context` (`VIRTUAL`: the frame below),
    /// which receives `value`. Nothing can refer to the frame, so it is
    /// simply dropped.
    fn pop_frame(&mut self, value: Oop, context: Oop) -> VmResult<()> {
        let exited = if context == VIRTUAL {
            let caller = self
                .frames
                .pop()
                .ok_or_else(|| VmError::Fatal("frame returns to a missing frame".into()))?;
            self.ip = caller.ip;
            self.sp = caller.sp;
            self.receiver = caller.receiver;
            self.method = caller.method;
            self.home_context = VIRTUAL;
            std::mem::replace(&mut self.frame, caller.fields)
        } else {
            let exited = std::mem::take(&mut self.frame);
            self.enter_context(context)?;
            exited
        };
        self.pool_context_body(exited);
        self.push(value)
    }
}

/// Debug builds: what `materialize` must produce, taken from the frames
/// before it runs, and checked against the heap contexts it made.
#[cfg(debug_assertions)]
struct FrameCheck {
    /// Every frame's fields, bottom first, with the instruction and stack
    /// pointers it held; the sender of a frame above another is `VIRTUAL`.
    expected: Vec<Vec<Oop>>,
    /// The registers of every waiting frame, bottom first.
    registers: Vec<(Oop, Oop)>,
    /// The contexts made, bottom first.
    made: Vec<Oop>,
}

#[cfg(debug_assertions)]
impl FrameCheck {
    fn new(vm: &Interpreter) -> Self {
        let mut expected = Vec::new();
        let mut registers = Vec::new();
        for s in &vm.frames {
            let mut f = s.fields.clone();
            f[idx::INSTRUCTION_POINTER] = Interpreter::ip_oop(s.ip).expect("ip");
            f[idx::STACK_POINTER] = Interpreter::sp_oop(s.sp).expect("sp");
            expected.push(f);
            registers.push((s.receiver, s.method));
        }
        // The running frame: its pointers are already in its fields.
        expected.push(vm.frame.clone());
        registers.push((vm.receiver, vm.method));
        FrameCheck {
            expected,
            registers,
            made: Vec::new(),
        }
    }

    /// Panics unless every context made holds exactly what its frame held,
    /// is a MethodContext, and links to the context made below it (the
    /// bottom one to the frames' original sender), and unless each frame's
    /// receiver and method registers matched its fields.
    fn verify(&self, vm: &Interpreter) {
        assert_eq!(self.made.len(), self.expected.len(), "a frame was lost");
        for (i, (&context, want)) in self.made.iter().zip(&self.expected).enumerate() {
            assert_eq!(
                vm.mem.class_of(context),
                Ok(oop::CLASS_METHOD_CONTEXT),
                "frame {i} made a wrong class"
            );
            let got = match &vm.mem.get(context).expect("context exists").body {
                Body::Pointers(v) => v.clone(),
                _ => panic!("frame {i} made a non-pointer object"),
            };
            assert_eq!(got.len(), want.len(), "frame {i} changed size");
            for (j, (&g, &w)) in got.iter().zip(want).enumerate() {
                if j == idx::SENDER && w == VIRTUAL {
                    let below = self.made[i.checked_sub(1).expect("bottom frame has a sender")];
                    assert_eq!(g, below, "frame {i} links to the wrong sender");
                } else {
                    assert_eq!(g, w, "frame {i} field {j} differs");
                }
            }
            let (receiver, method) = self.registers[i];
            assert_eq!(receiver, want[idx::RECEIVER], "frame {i} receiver register");
            assert_eq!(method, want[idx::METHOD], "frame {i} method register");
        }
    }
}
