//! A minimal Smalltalk-80 virtual machine following the Blue Book
//! (Goldberg & Robson, *Smalltalk-80: The Language and its Implementation*,
//! Part Four).
//!
//! The VM provides object memory, the bytecode interpreter and primitives.
//! Everything else is written in Smalltalk and lives in the image.
//!
//! Modules:
//!
//! * [`oop`]: 16-bit object pointers, SmallIntegers, guaranteed oops and
//!   field indices.
//! * [`memory`]: the object table, bounds-checked field access, mark-and-sweep
//!   and generational garbage collection.
//! * [`image`]: loading and saving the Xerox interchange image format.
//! * [`interpreter`]: the bytecodes, sends, returns, method cache, process
//!   scheduling, and the context access layer (heap contexts and method
//!   frames).
//! * `primitives`, `largeint`, `scanning`: the primitives of chapter 29.
//! * [`bitblt`]: `copyBits` (chapter 18).
//! * [`io`]: input, clocks, cursor and display, and the interface a host
//!   program (such as the `st80-host` window) uses to drive them.
//! * [`host`]: the [`Host`] trait, for requests from the image that the
//!   host program answers (such as its offset from UTC).
//! * [`clipboard`]: plain-text clipboard exchange with the host.
//! * [`files`]: host files confined to one directory, and the snapshot.
//! * `filein`: handing Smalltalk source to a running image.
//! * [`stats`]: optional performance counters (`stats` feature).
//!
//! `docs/milestones/` in the repository describes how each part was built
//! and tested.
#![forbid(unsafe_code)]

pub mod bitblt;
pub mod clipboard;
mod filein;
pub mod files;
pub mod host;
pub mod image;
pub mod interpreter;
pub mod io;
mod largeint;
pub mod memory;
pub mod oop;
mod primitives;
mod scanning;
pub mod settings;
pub mod stats;
pub mod windows;

pub use files::HostFiles;
pub use host::{Host, NoHost};
pub use interpreter::{Interpreter, Stop, VmError};
pub use io::{FormView, MouseButton};
pub use memory::Memory;
pub use windows::{MenuItem, WindowEvent};
