# Milestone 1: Bytecode Interpreter

Finished 11 December 2026. Part of version 0.3.0.

## What It Delivered

A Rust workspace with no dependencies and no `unsafe` code
(`#![forbid(unsafe_code)]` in `crates/st80-vm/src/lib.rs`):

- **Object pointers** (`oop.rs`): 16-bit oops, 15-bit SmallIntegers in the
  low-bit-tagged form of the Blue Book, the guaranteed object pointers and
  the field indices of chapters 27 and 29.
- **Object memory** (`memory.rs`): a 32K-entry object table, every field
  access bounds-checked and returning an error instead of panicking.
- **Image loader** (`image.rs`): reads the Xerox Version 2 interchange
  format, treating the file as untrusted (every length and offset checked,
  the result validated before it runs).
- **Interpreter** (`interpreter.rs`): all 256 Blue Book bytecodes, method and
  block contexts as heap objects, method lookup with a global 1024-entry
  method cache, `doesNotUnderstand:`, `cannotReturn:`, `mustBeBoolean`, and
  process scheduling on semaphores.
- **Primitives** (`primitives.rs`): 1-18 (SmallInteger), 40-54 (Float),
  60-64 and 68-79 (storage), 80-89 (blocks, perform, semaphores, processes),
  101-102 and 110-116 (system).
- **Runner** (`crates/st80`): a headless command-line runner.

## Design Choices

- **Mark-and-sweep instead of reference counting.** The book's reference
  counting is left out; garbage is collected by mark-and-sweep at safe
  points (between bytecodes). Each object-table entry owns its body, so the
  book's segmented heap and compaction are not needed. What the image can
  observe is kept: 16-bit oops, object-table order for
  `someInstance`/`nextInstance`, identity swaps with `become:`.
- **Primitives check before they act.** Each primitive checks all of its
  preconditions before it touches the stack, so a failing primitive leaves
  the stack as it was and the method's Smalltalk code runs.
- **Untrusted input.** A malformed image or a bad primitive argument gives
  an error, never memory corruption or a panic.

## How It Was Verified

- **Hand-built tests** (`crates/st80-vm/tests/interpreter.rs`, 22 tests at
  the time): hand-assembled bytecodes on a small object world built in Rust,
  covering arithmetic, recursive sends, blocks, non-local return,
  `doesNotUnderstand:`, primitive fallback, `mustBeBoolean`, quick methods,
  GC under allocation load and a process switch on a Semaphore signal.
- **The original Xerox image.** It loads (18,391 objects), its first 499
  bytecodes match the tape's `trace2` exactly, and its first 357 message
  sends (through bytecode 1,979) match `trace3` exactly
  (`tests/xerox_traces.rs`).
- **The Blue Book's own VM source** (`VMsrc` on the tape, Mario Wolczko's
  re-keyed copy) was used to check the guaranteed oops, method dictionary
  hashing, `asOop`, `blockCopy:` and the integer division, modulo and shift
  primitives.

Matching the traces found and fixed two bugs: the loader misread
even-length byte objects (the object table cannot tell them from word
objects, so the loader now asks the class's instance specification), and
`new:`/`at:` refused indices above 16383.

The trace tests need the tape files, which are not in the repository:

    ST80_IMAGE_DIR=/path/to/tape cargo test --release --test xerox_traces

## Facts Settled By The Image

- The image header layout, and the class oops of SmallInteger (12), Float
  (20), CompiledMethod (34) and Semaphore (38): confirmed by the tape's
  `class.oops` file and by the traces. The Blue Book leaves the SmallInteger
  and CompiledMethod class oops undefined.
- The Xerox reference VM used the book's pre-errata `primitiveMakePoint`
  (primitive 18), which fails unless both coordinates are in 0..8191.
  `Interpreter::xerox_trace_compat` reproduces that quirk so the traces
  match; it is off by default.

## Limits At The End Of The Milestone

- Headless, the image stopped at bytecode 2,176, its first `copyBits` (the
  BitBlt primitive), and then looped on an error it could not display. This
  led to milestone 2.
- No display, input, clock or file primitives yet.
- Still unverified: the result of `Float>>exponent` (primitive 53).

## Later Changes To This Code

- Generational garbage collection was added on top of mark-and-sweep (off
  unless `smalltalk/HostVM.st` turns it on).
- The running context's fields moved into an interpreter buffer, all
  context access moved into `src/interpreter/context.rs`, and methods can
  run as stack frames (also switched on by `HostVM.st`).
- The large integer primitives 21-37 were added (`largeint.rs`).
- Loading an image went from about 168 ms to about 2 ms.

See the [changelog](../../CHANGELOG.md) and the README for these.
