//! Object memory: the object table and object bodies.
//!
//! The Blue Book (chapter 30) stores objects in a segmented 16-bit heap with an
//! object table of 2-word entries and reference counting. This implementation
//! keeps the parts the image can observe (16-bit object pointers, a 32K-entry
//! object table, object-table order for `someInstance`/`nextInstance`, identity
//! via `become:`) and replaces the rest with a safe representation: each entry
//! owns its body, and garbage is reclaimed by mark-and-sweep at safe points.
//!
//! Every access is bounds-checked and returns an error instead of panicking, so
//! a malformed image or a bad primitive argument cannot corrupt memory.

use crate::oop::{self, Oop};
use std::fmt;

/// Number of object-table entries addressable by 16-bit even object pointers.
pub const OBJECT_TABLE_SIZE: usize = 32768;

/// Default limit on the total size of all object bodies, in 16-bit words.
pub const DEFAULT_WORD_LIMIT: usize = 8 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MemError {
    /// The oop is a SmallInteger where an object was required.
    NotAnObject(Oop),
    /// The oop does not name a live object.
    InvalidOop(Oop),
    /// The field index is outside the object.
    IndexOutOfBounds { oop: Oop, index: usize },
    /// A field of the wrong kind was accessed (for example a word in a pointer object).
    WrongFormat(Oop),
    /// No free object-table entry or the word limit was reached.
    OutOfMemory,
}

impl fmt::Display for MemError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            MemError::NotAnObject(o) => write!(f, "SmallInteger {o:#06x} used as an object"),
            MemError::InvalidOop(o) => write!(f, "invalid object pointer {o:#06x}"),
            MemError::IndexOutOfBounds { oop, index } => {
                write!(f, "field index {index} out of bounds in object {oop:#06x}")
            }
            MemError::WrongFormat(o) => write!(f, "wrong field format for object {o:#06x}"),
            MemError::OutOfMemory => write!(f, "out of object memory"),
        }
    }
}

impl std::error::Error for MemError {}

pub type MemResult<T> = Result<T, MemError>;

/// The body of an object.
#[derive(Debug, Clone, PartialEq)]
pub enum Body {
    /// Fields are object pointers.
    Pointers(Vec<Oop>),
    /// Fields are unsigned 16-bit words.
    Words(Vec<u16>),
    /// Fields are unsigned bytes.
    Bytes(Vec<u8>),
    /// A CompiledMethod: the header and literals are object pointers, followed
    /// by bytecodes. Byte indices address the whole object, as in the Blue
    /// Book, so bytecode `i` is at byte index `2 * pointers.len() + i`.
    Method {
        pointers: Vec<Oop>,
        bytecodes: Vec<u8>,
    },
}

impl Body {
    /// Size of the body in 16-bit words (bytes rounded up), as the Blue Book counts it.
    pub fn word_size(&self) -> usize {
        match self {
            Body::Pointers(v) => v.len(),
            Body::Words(v) => v.len(),
            Body::Bytes(v) => v.len().div_ceil(2),
            Body::Method {
                pointers,
                bytecodes,
            } => pointers.len() + bytecodes.len().div_ceil(2),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Object {
    pub class: Oop,
    pub body: Body,
}

pub struct Memory {
    table: Vec<Option<Object>>,
    /// Free object-table indices, popped from the end. A collection leaves
    /// them sorted descending, so that the lowest free index is reused
    /// first; a young collection pushes the indices it frees.
    free: Vec<u16>,
    /// Whether `free` may still list entries that `put_at` filled since.
    /// Taking them out one at a time made loading an image quadratic, so
    /// they are taken out together before the list is next used.
    free_stale: bool,
    words_used: usize,
    word_limit: usize,
    /// Mark bits and mark stack, kept between garbage collections so that a
    /// collection does not allocate them again.
    marked: Vec<bool>,
    mark_stack: Vec<Oop>,
    /// Generational collection (see `collect_young`): whether it is on, which
    /// oops are old (survived a collection) and which are young (allocated
    /// since the last one, also listed in `young_list`), and the remembered
    /// set: old objects whose bodies may have changed since the last
    /// collection, so may point to young objects.
    generational: bool,
    old: Vec<bool>,
    young: Vec<bool>,
    young_list: Vec<u16>,
    remembered: Vec<bool>,
    remembered_list: Vec<u16>,
    /// Debug builds only: the context whose fields the interpreter keeps in
    /// its own buffer (see `Interpreter::frame`), so that its body here may
    /// be stale. `fetch_pointer` and `store_pointer` refuse it, which finds
    /// any access that bypasses the buffer. 0 (never an object) when none.
    #[cfg(debug_assertions)]
    pub(crate) frame_guard: Oop,
}

/// What a young-generation collection did.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct YoungCollection {
    /// Young objects freed.
    pub freed: usize,
    /// Young objects that survived and are now old.
    pub promoted: usize,
    /// With verification: young objects a full trace reached but the young
    /// collection did not (each one would be a hole in the write barrier).
    pub missed: usize,
}

impl Default for Memory {
    fn default() -> Self {
        Self::new(DEFAULT_WORD_LIMIT)
    }
}

impl Memory {
    /// An empty memory. Entry 0 (oop 0) is never used.
    pub fn new(word_limit: usize) -> Self {
        let mut table = Vec::with_capacity(OBJECT_TABLE_SIZE);
        table.resize_with(OBJECT_TABLE_SIZE, || None);
        let free = (1..OBJECT_TABLE_SIZE as u16).rev().collect();
        Memory {
            table,
            free,
            free_stale: false,
            words_used: 0,
            word_limit,
            marked: vec![false; OBJECT_TABLE_SIZE],
            mark_stack: Vec::new(),
            generational: false,
            old: vec![false; OBJECT_TABLE_SIZE],
            young: vec![false; OBJECT_TABLE_SIZE],
            young_list: Vec::new(),
            remembered: vec![false; OBJECT_TABLE_SIZE],
            remembered_list: Vec::new(),
            #[cfg(debug_assertions)]
            frame_guard: 0,
        }
    }

    #[inline]
    fn index_of(oop: Oop) -> MemResult<usize> {
        if oop::is_int(oop) {
            Err(MemError::NotAnObject(oop))
        } else {
            Ok((oop >> 1) as usize)
        }
    }

    #[inline]
    pub fn get(&self, oop: Oop) -> MemResult<&Object> {
        let i = Self::index_of(oop)?;
        self.table
            .get(i)
            .and_then(|e| e.as_ref())
            .ok_or(MemError::InvalidOop(oop))
    }

    /// Mutable access to an object. This is the write barrier of generational
    /// collection: every change to an object's body goes through here (or
    /// through `put_at` and `swap`, which do the same), and an old
    /// object accessed this way is remembered, since it may now point to a
    /// young one.
    #[inline]
    pub fn get_mut(&mut self, oop: Oop) -> MemResult<&mut Object> {
        let i = Self::index_of(oop)?;
        if self.generational {
            self.remember(i);
        }
        self.table
            .get_mut(i)
            .and_then(|e| e.as_mut())
            .ok_or(MemError::InvalidOop(oop))
    }

    #[inline]
    fn remember(&mut self, i: usize) {
        if i < OBJECT_TABLE_SIZE && self.old[i] && !self.remembered[i] {
            self.remembered[i] = true;
            self.remembered_list.push(i as u16);
        }
    }

    pub fn exists(&self, oop: Oop) -> bool {
        self.get(oop).is_ok()
    }

    pub fn words_used(&self) -> usize {
        self.words_used
    }

    pub fn words_free(&self) -> usize {
        self.word_limit.saturating_sub(self.words_used)
    }

    pub fn oops_free(&self) -> usize {
        if self.free_stale {
            return self
                .free
                .iter()
                .filter(|&&f| self.table[f as usize].is_none())
                .count();
        }
        self.free.len()
    }

    /// Places an object at a fixed oop (used by the image loader and tests).
    pub fn put_at(&mut self, oop: Oop, object: Object) -> MemResult<()> {
        let i = Self::index_of(oop)?;
        if i == 0 || i >= OBJECT_TABLE_SIZE {
            return Err(MemError::InvalidOop(oop));
        }
        let size = object.body.word_size();
        if self.words_used + size > self.word_limit {
            return Err(MemError::OutOfMemory);
        }
        if let Some(old) = self.table[i].replace(object) {
            self.words_used -= old.body.word_size();
        } else {
            self.free_stale = true;
        }
        self.words_used += size;
        if self.generational {
            self.remember(i);
        }
        Ok(())
    }

    /// Takes the entries `put_at` filled out of the free list.
    fn tidy_free(&mut self) {
        if self.free_stale {
            let table = &self.table;
            self.free.retain(|&f| table[f as usize].is_none());
            self.free_stale = false;
        }
    }

    /// Allocates a new object and returns its oop.
    pub fn allocate(&mut self, class: Oop, body: Body) -> MemResult<Oop> {
        self.try_allocate(class, body).map_err(|(e, _)| e)
    }

    /// Like `allocate`, but gives the body back when there is no room, so
    /// that the caller can collect garbage and try again without having
    /// copied it.
    pub fn try_allocate(&mut self, class: Oop, body: Body) -> Result<Oop, (MemError, Body)> {
        let size = body.word_size();
        if self.words_used + size > self.word_limit {
            return Err((MemError::OutOfMemory, body));
        }
        self.tidy_free();
        let Some(i) = self.free.pop() else {
            return Err((MemError::OutOfMemory, body));
        };
        self.table[i as usize] = Some(Object { class, body });
        self.words_used += size;
        if self.generational {
            let i = i as usize;
            self.old[i] = false;
            if !self.young[i] {
                self.young[i] = true;
                self.young_list.push(i as u16);
            }
        }
        Ok(i << 1)
    }

    // --- Field access ----------------------------------------------------

    /// The class of any oop, including SmallIntegers.
    #[inline]
    pub fn class_of(&self, oop: Oop) -> MemResult<Oop> {
        if oop::is_int(oop) {
            Ok(oop::CLASS_SMALL_INTEGER)
        } else {
            Ok(self.get(oop)?.class)
        }
    }

    #[inline]
    pub fn fetch_pointer(&self, oop: Oop, index: usize) -> MemResult<Oop> {
        #[cfg(debug_assertions)]
        assert_ne!(oop, self.frame_guard, "read of a buffered context");
        let oob = MemError::IndexOutOfBounds { oop, index };
        match &self.get(oop)?.body {
            Body::Pointers(v) => v.get(index).copied().ok_or(oob),
            Body::Method { pointers, .. } => pointers.get(index).copied().ok_or(oob),
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    #[inline]
    pub fn store_pointer(&mut self, oop: Oop, index: usize, value: Oop) -> MemResult<()> {
        #[cfg(debug_assertions)]
        assert_ne!(oop, self.frame_guard, "write to a buffered context");
        let oob = MemError::IndexOutOfBounds { oop, index };
        let slot = match &mut self.get_mut(oop)?.body {
            Body::Pointers(v) => v.get_mut(index),
            Body::Method { pointers, .. } => pointers.get_mut(index),
            _ => return Err(MemError::WrongFormat(oop)),
        };
        *slot.ok_or(oob)? = value;
        Ok(())
    }

    /// Copies all pointer fields of `oop` into `dst`, replacing its contents.
    pub(crate) fn copy_pointers_out(&self, oop: Oop, dst: &mut Vec<Oop>) -> MemResult<()> {
        match &self.get(oop)?.body {
            Body::Pointers(v) => {
                dst.clear();
                dst.extend_from_slice(v);
                Ok(())
            }
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    /// Overwrites all pointer fields of `oop` with `src`, which must have
    /// the same length.
    pub(crate) fn copy_pointers_in(&mut self, oop: Oop, src: &[Oop]) -> MemResult<()> {
        match &mut self.get_mut(oop)?.body {
            Body::Pointers(v) if v.len() == src.len() => {
                v.copy_from_slice(src);
                Ok(())
            }
            Body::Pointers(_) => Err(MemError::IndexOutOfBounds {
                oop,
                index: src.len(),
            }),
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    pub fn fetch_word(&self, oop: Oop, index: usize) -> MemResult<u16> {
        match &self.get(oop)?.body {
            Body::Words(v) => v
                .get(index)
                .copied()
                .ok_or(MemError::IndexOutOfBounds { oop, index }),
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    pub fn store_word(&mut self, oop: Oop, index: usize, value: u16) -> MemResult<()> {
        match &mut self.get_mut(oop)?.body {
            Body::Words(v) => {
                *v.get_mut(index)
                    .ok_or(MemError::IndexOutOfBounds { oop, index })? = value;
                Ok(())
            }
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    /// Fetches a byte by index over the whole object. For a CompiledMethod the
    /// bytes of the header and literals come first (big-endian), then bytecodes.
    #[inline]
    pub fn fetch_byte(&self, oop: Oop, index: usize) -> MemResult<u8> {
        let oob = MemError::IndexOutOfBounds { oop, index };
        match &self.get(oop)?.body {
            Body::Bytes(v) => v.get(index).copied().ok_or(oob),
            Body::Method {
                pointers,
                bytecodes,
            } => {
                let lit_bytes = pointers.len() * 2;
                if index < lit_bytes {
                    let w = pointers[index / 2];
                    Ok(if index.is_multiple_of(2) {
                        (w >> 8) as u8
                    } else {
                        w as u8
                    })
                } else {
                    bytecodes.get(index - lit_bytes).copied().ok_or(oob)
                }
            }
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    pub fn store_byte(&mut self, oop: Oop, index: usize, value: u8) -> MemResult<()> {
        let oob = MemError::IndexOutOfBounds { oop, index };
        match &mut self.get_mut(oop)?.body {
            Body::Bytes(v) => {
                *v.get_mut(index).ok_or(oob)? = value;
                Ok(())
            }
            Body::Method {
                pointers,
                bytecodes,
            } => {
                let lit_bytes = pointers.len() * 2;
                if index < lit_bytes {
                    // Writing into the header or literals as bytes is not allowed.
                    Err(MemError::WrongFormat(oop))
                } else {
                    *bytecodes.get_mut(index - lit_bytes).ok_or(oob)? = value;
                    Ok(())
                }
            }
            _ => Err(MemError::WrongFormat(oop)),
        }
    }

    /// Number of fields: bytes for byte objects and methods, otherwise words.
    pub fn length_of(&self, oop: Oop) -> MemResult<usize> {
        Ok(match &self.get(oop)?.body {
            Body::Pointers(v) => v.len(),
            Body::Words(v) => v.len(),
            Body::Bytes(v) => v.len(),
            Body::Method {
                pointers,
                bytecodes,
            } => pointers.len() * 2 + bytecodes.len(),
        })
    }

    /// Number of 16-bit words in the body (Blue Book `fetchWordLengthOf:`).
    pub fn word_length_of(&self, oop: Oop) -> MemResult<usize> {
        Ok(self.get(oop)?.body.word_size())
    }

    pub fn is_pointers(&self, oop: Oop) -> bool {
        matches!(self.get(oop).map(|o| &o.body), Ok(Body::Pointers(_)))
    }

    /// Exchanges the identities of two objects (`become:`).
    pub fn swap(&mut self, a: Oop, b: Oop) -> MemResult<()> {
        let ia = Self::index_of(a)?;
        let ib = Self::index_of(b)?;
        self.get(a)?;
        self.get(b)?;
        self.table.swap(ia, ib);
        if self.generational {
            // Each slot now holds the other's body, which may point to young
            // objects; and a young body may now sit in an old slot.
            self.remember(ia);
            self.remember(ib);
        }
        Ok(())
    }

    /// The first object in object-table order after `after` (exclusive) whose
    /// class is `class`. Pass `None` to start at the beginning.
    pub fn next_instance_of(&self, class: Oop, after: Option<Oop>) -> Option<Oop> {
        let start = after.map_or(1, |o| (o >> 1) as usize + 1);
        (start..OBJECT_TABLE_SIZE)
            .find(|&i| matches!(&self.table[i], Some(obj) if obj.class == class))
            .map(|i| (i as u16) << 1)
    }

    /// Iterates over the oops of all live objects in object-table order.
    pub fn oops(&self) -> impl Iterator<Item = Oop> + '_ {
        self.table
            .iter()
            .enumerate()
            .filter(|(_, e)| e.is_some())
            .map(|(i, _)| (i as u16) << 1)
    }

    // --- Garbage collection ------------------------------------------------

    /// Every object reachable from `roots`, by the garbage collector's rules,
    /// as mark bits by object-table index. Slow: a full trace.
    fn reachable(&self, roots: &[Oop]) -> Vec<bool> {
        let mut marked = vec![false; OBJECT_TABLE_SIZE];
        let mut stack: Vec<Oop> = roots.to_vec();
        while let Some(o) = stack.pop() {
            if oop::is_int(o) {
                continue;
            }
            let i = (o >> 1) as usize;
            if marked[i] {
                continue;
            }
            marked[i] = true;
            let Some(obj) = &self.table[i] else { continue };
            stack.push(obj.class);
            if let Body::Pointers(v) | Body::Method { pointers: v, .. } = &obj.body {
                stack.extend_from_slice(v);
            }
        }
        marked
    }

    /// Whether generational collection is on.
    pub fn generational(&self) -> bool {
        self.generational
    }

    /// Turns generational collection on or off. Either way every object
    /// there is now counts as old and the remembered set starts empty: with
    /// no young objects, no old object can point to one.
    pub fn set_generational(&mut self, on: bool) {
        for i in 0..OBJECT_TABLE_SIZE {
            self.old[i] = on && self.table[i].is_some();
        }
        self.young.fill(false);
        self.young_list.clear();
        self.remembered.fill(false);
        self.remembered_list.clear();
        self.generational = on;
    }

    /// Young objects (allocated since the last collection).
    pub fn young_count(&self) -> usize {
        self.young_list.len()
    }

    /// Collects the young generation only (generation scavenging, after
    /// Ungar 1984, but in place: this memory has an object table, so nothing
    /// moves). The young objects reachable from `roots` or from a remembered
    /// old object survive and become old; the other young objects are
    /// freed. Old objects are not traced, so old garbage stays until the
    /// next full collection (`collect_garbage`).
    ///
    /// This is sound because every survivor becomes old, so an old object
    /// can only point to a young one if its body changed after the young
    /// one was made, and every change goes through the write barrier in
    /// `get_mut`, `put_at` and `swap`.
    ///
    /// With `verify`, a full trace from `roots` checks the result before
    /// anything is freed, and `missed` counts young objects it reaches that
    /// the young collection would free (they are kept).
    pub fn collect_young(&mut self, roots: &[Oop], verify: bool) -> YoungCollection {
        debug_assert!(self.generational);
        // Freed indices are pushed below; none may be listed already.
        self.tidy_free();
        let marked = &mut self.marked;
        let stack = &mut self.mark_stack;
        let young = &self.young;
        marked.fill(false);
        stack.clear();
        let push = |oop: Oop, stack: &mut Vec<Oop>, marked: &mut Vec<bool>| {
            if !oop::is_int(oop) {
                let i = (oop >> 1) as usize;
                if young[i] && !marked[i] {
                    marked[i] = true;
                    stack.push(oop);
                }
            }
        };
        for &oop in roots {
            push(oop, stack, marked);
        }
        for &i in &self.remembered_list {
            let i = i as usize;
            if !self.remembered[i] {
                continue;
            }
            self.remembered[i] = false;
            let Some(obj) = &self.table[i] else { continue };
            push(obj.class, stack, marked);
            if let Body::Pointers(v) | Body::Method { pointers: v, .. } = &obj.body {
                for &p in v {
                    push(p, stack, marked);
                }
            }
        }
        self.remembered_list.clear();
        while let Some(oop) = stack.pop() {
            let Some(obj) = &self.table[(oop >> 1) as usize] else {
                continue;
            };
            push(obj.class, stack, marked);
            if let Body::Pointers(v) | Body::Method { pointers: v, .. } = &obj.body {
                for &p in v {
                    push(p, stack, marked);
                }
            }
        }
        let mut result = YoungCollection::default();
        if verify {
            let full = self.reachable(roots);
            for &i in &self.young_list {
                let i = i as usize;
                if self.young[i] && full[i] && !self.marked[i] {
                    result.missed += 1;
                    self.marked[i] = true;
                }
            }
        }
        let mut list = std::mem::take(&mut self.young_list);
        for &i in &list {
            let i = i as usize;
            if !self.young[i] {
                continue; // listed twice (freed and allocated again)
            }
            self.young[i] = false;
            if self.table[i].is_none() {
                continue; // no longer in use
            }
            if self.marked[i] {
                self.old[i] = true;
                result.promoted += 1;
            } else if let Some(obj) = self.table[i].take() {
                self.words_used -= obj.body.word_size();
                self.free.push(i as u16);
                result.freed += 1;
            }
        }
        list.clear();
        self.young_list = list;
        result
    }

    /// Mark-and-sweep collection of all objects. Every object reachable from
    /// `roots` (through pointer fields, method literals and class fields)
    /// survives. Returns the number of objects freed.
    pub fn collect_garbage(&mut self, roots: impl IntoIterator<Item = Oop>) -> usize {
        let marked = &mut self.marked;
        let stack = &mut self.mark_stack;
        marked.fill(false);
        stack.clear();
        // Only objects not yet marked go on the stack, each marked as it is
        // pushed, so every live object is pushed and scanned once.
        let push = |oop: Oop, stack: &mut Vec<Oop>, marked: &mut Vec<bool>| {
            if !oop::is_int(oop) {
                let i = (oop >> 1) as usize;
                if !marked[i] {
                    marked[i] = true;
                    stack.push(oop);
                }
            }
        };
        for oop in roots {
            push(oop, stack, marked);
        }
        while let Some(oop) = stack.pop() {
            let Some(obj) = &self.table[(oop >> 1) as usize] else {
                continue;
            };
            push(obj.class, stack, marked);
            match &obj.body {
                Body::Pointers(v) | Body::Method { pointers: v, .. } => {
                    for &p in v {
                        push(p, stack, marked);
                    }
                }
                _ => {}
            }
        }
        // Sweep from the top down, building the free list (sorted descending,
        // so that the lowest free index is reused first) in the same pass.
        let mut freed = 0;
        self.free.clear();
        self.free_stale = false;
        for i in (1..OBJECT_TABLE_SIZE).rev() {
            let entry = &mut self.table[i];
            if !marked[i] {
                if let Some(obj) = entry.take() {
                    self.words_used -= obj.body.word_size();
                    freed += 1;
                }
            }
            if entry.is_none() {
                self.free.push(i as u16);
            }
        }
        if self.generational {
            self.set_generational(true);
        }
        freed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oop::*;

    #[test]
    fn allocation_skips_entries_put_at_filled() {
        for generational in [false, true] {
            let mut m = Memory::default();
            m.set_generational(generational);
            let total = m.oops_free();
            // Fill the entries the next allocations would take.
            let next = [2u16, 4, 6];
            for &o in &next {
                m.put_at(
                    o,
                    Object {
                        class: CLASS_ARRAY,
                        body: Body::Pointers(vec![]),
                    },
                )
                .unwrap();
            }
            assert_eq!(m.oops_free(), total - 3);
            let mut seen = std::collections::HashSet::new();
            for _ in 0..100 {
                let o = m.allocate(CLASS_ARRAY, Body::Pointers(vec![])).unwrap();
                assert!(!next.contains(&o), "allocated over a placed object");
                assert!(seen.insert(o), "allocated {o} twice");
            }
            assert_eq!(m.oops_free(), total - 103);
            if generational {
                // A young collection frees the 100 and lists each once.
                m.collect_young(&next, false);
                assert_eq!(m.oops_free(), total - 3);
            }
        }
    }

    #[test]
    fn allocate_access_and_bounds() {
        let mut m = Memory::default();
        let a = m
            .allocate(CLASS_ARRAY, Body::Pointers(vec![NIL; 3]))
            .unwrap();
        assert_eq!(a & 1, 0);
        m.store_pointer(a, 2, TRUE).unwrap();
        assert_eq!(m.fetch_pointer(a, 2), Ok(TRUE));
        assert!(matches!(
            m.fetch_pointer(a, 3),
            Err(MemError::IndexOutOfBounds { .. })
        ));
        assert!(matches!(m.fetch_word(a, 0), Err(MemError::WrongFormat(_))));
        assert!(matches!(
            m.fetch_pointer(ONE, 0),
            Err(MemError::NotAnObject(_))
        ));
        assert!(matches!(
            m.fetch_pointer(0x1234, 0),
            Err(MemError::InvalidOop(_))
        ));
    }

    #[test]
    fn method_bytes_span_literals_and_bytecodes() {
        let mut m = Memory::default();
        let meth = m
            .allocate(
                CLASS_COMPILED_METHOD,
                Body::Method {
                    pointers: vec![0x1234, 0xABCD],
                    bytecodes: vec![7, 8],
                },
            )
            .unwrap();
        assert_eq!(m.fetch_byte(meth, 0), Ok(0x12));
        assert_eq!(m.fetch_byte(meth, 1), Ok(0x34));
        assert_eq!(m.fetch_byte(meth, 3), Ok(0xCD));
        assert_eq!(m.fetch_byte(meth, 4), Ok(7));
        assert_eq!(m.length_of(meth), Ok(6));
        assert!(m.fetch_byte(meth, 6).is_err());
    }

    #[test]
    fn gc_frees_unreachable_and_keeps_reachable() {
        let mut m = Memory::default();
        let kept_child = m.allocate(CLASS_ARRAY, Body::Words(vec![1, 2])).unwrap();
        let kept = m
            .allocate(CLASS_ARRAY, Body::Pointers(vec![kept_child]))
            .unwrap();
        let garbage = m.allocate(CLASS_ARRAY, Body::Pointers(vec![kept])).unwrap();
        let freed = m.collect_garbage([kept]);
        assert_eq!(freed, 1);
        assert!(m.exists(kept) && m.exists(kept_child));
        assert!(!m.exists(garbage));
        assert_eq!(m.words_used(), 3);
    }

    #[test]
    fn word_limit_is_enforced() {
        let mut m = Memory::new(4);
        assert!(m.allocate(CLASS_ARRAY, Body::Words(vec![0; 4])).is_ok());
        assert_eq!(
            m.allocate(CLASS_ARRAY, Body::Words(vec![0; 1])),
            Err(MemError::OutOfMemory)
        );
    }

    #[test]
    fn become_swaps_identity() {
        let mut m = Memory::default();
        let a = m.allocate(CLASS_ARRAY, Body::Words(vec![1])).unwrap();
        let b = m.allocate(CLASS_STRING, Body::Bytes(vec![2])).unwrap();
        m.swap(a, b).unwrap();
        assert_eq!(m.class_of(a), Ok(CLASS_STRING));
        assert_eq!(m.class_of(b), Ok(CLASS_ARRAY));
    }
}
