//! Filing Smalltalk source into a running image from the host.
//!
//! The VM cannot compile Smalltalk; the image's own compiler does. To hand
//! it source text without typing, `Interpreter::file_in` builds one small
//! CompiledMethod equivalent to
//!
//! ```smalltalk
//! (ReadWriteStream with: '...source...') reset; fileIn.
//! Processor terminateActive
//! ```
//!
//! and starts it in a new Process at the active process's priority, so it
//! runs when the image next yields (the user interface does that
//! continually). `ReadWriteStream>>fileIn` reads the "!"-delimited chunk
//! format of `Smalltalk-80.sources`, so the source is ordinary file-out text.

use crate::interpreter::{Interpreter, VmError, VmResult};
use crate::memory::Body;
use crate::oop::{self, idx, Oop};

/// Longest source `Interpreter::file_in` takes, in bytes.
pub const MAX_FILE_IN_BYTES: usize = 65535;

impl Interpreter {
    /// The Symbol whose characters are `name`, if the image has one.
    pub fn find_symbol(&self, name: &str) -> Option<Oop> {
        // DOES_NOT_UNDERSTAND_SELECTOR is a Symbol, so its class is Symbol.
        let symbol_class = self.mem.class_of(oop::DOES_NOT_UNDERSTAND_SELECTOR).ok()?;
        self.mem.oops().find(|&o| {
            self.mem.get(o).is_ok_and(|obj| {
                obj.class == symbol_class
                    && matches!(&obj.body, Body::Bytes(b) if b == name.as_bytes())
            })
        })
    }

    /// The Association for the global `name` (whose value is not nil).
    fn find_global(&self, name: &str) -> Option<Oop> {
        let key = self.find_symbol(name)?;
        // SCHEDULER_ASSOCIATION is an Association, so its class is Association.
        let association_class = self.mem.class_of(oop::SCHEDULER_ASSOCIATION).ok()?;
        self.mem.oops().find(|&o| {
            self.mem.get(o).is_ok_and(|obj| {
                obj.class == association_class
                    && matches!(&obj.body, Body::Pointers(f) if f.len() == 2 && f[0] == key && f[1] != oop::NIL)
            })
        })
    }

    /// Starts a Process that files `source` (chunk format) into the image.
    /// Line feeds are turned into the carriage returns the image uses.
    pub fn file_in(&mut self, source: &[u8]) -> VmResult<()> {
        let missing = |what: &str| VmError::Fatal(format!("file-in: the image has no {what}"));
        let rw_stream = self
            .find_global("ReadWriteStream")
            .ok_or_else(|| missing("ReadWriteStream"))?;
        let processor = self
            .find_global("Processor")
            .ok_or_else(|| missing("Processor"))?;
        let mut literals = vec![oop::NIL, rw_stream];
        for s in ["with:", "reset", "fileIn", "terminateActive"] {
            literals.push(self.find_symbol(s).ok_or_else(|| missing(s))?);
        }
        literals.insert(5, processor);
        // The image's String>>size answers at most a 16-bit positive
        // integer; past that its streams cannot read the text.
        if source.len() > MAX_FILE_IN_BYTES {
            return Err(VmError::Fatal(format!(
                "file-in: {} bytes is more than the image's streams read at once ({MAX_FILE_IN_BYTES}); split the file",
                source.len()
            )));
        }
        let text: Vec<u8> = source
            .iter()
            .map(|&c| if c == b'\n' { b'\r' } else { c })
            .collect();
        let string = self.allocate(oop::CLASS_STRING, Body::Bytes(text), &literals)?;
        literals[0] = string;
        // Literals: 0 source, 1 ReadWriteStream, 2 #with:, 3 #reset,
        // 4 #fileIn, 5 Processor, 6 #terminateActive.
        let bytecodes = vec![
            65,  // push ReadWriteStream
            32,  // push the source
            226, // send #with:
            136, // dup
            211, // send #reset
            135, // pop
            212, // send #fileIn
            135, // pop
            69,  // push Processor
            214, // send #terminateActive
            135, // pop
            120, // return self
        ];
        // Header (Blue Book chapter 27): flag 0, no temporaries, small
        // context, literal count, SmallInteger tag.
        let header = (literals.len() as u16) << 1 | 1;
        let mut pointers = vec![header];
        pointers.extend_from_slice(&literals);
        let method = self.allocate(
            oop::CLASS_COMPILED_METHOD,
            Body::Method {
                pointers,
                bytecodes,
            },
            &literals,
        )?;
        let context = self.make_doit_context(method, literals.len())?;
        let active = self.active_process()?;
        let process_class = self.mem.class_of(active)?;
        let mut process = vec![oop::NIL; self.mem.length_of(active)?];
        process[idx::SUSPENDED_CONTEXT] = context;
        process[idx::PRIORITY] = self.mem.fetch_pointer(active, idx::PRIORITY)?;
        let process = self.allocate(process_class, Body::Pointers(process), &[context])?;
        self.resume(process)
    }
}
