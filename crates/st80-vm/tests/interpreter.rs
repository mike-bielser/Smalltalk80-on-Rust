//! Interpreter tests on a small object world built by hand: classes, method
//! dictionaries and hand-assembled Blue Book bytecodes.

use st80_vm::memory::{Body, Memory, Object};
use st80_vm::oop::{self, idx, int_oop, int_value, Oop};
use st80_vm::{Interpreter, Stop};
use std::collections::HashMap;

const SPECIAL_SELECTORS: [(&str, i32); 32] = [
    ("+", 1),
    ("-", 1),
    ("<", 1),
    (">", 1),
    ("<=", 1),
    (">=", 1),
    ("=", 1),
    ("~=", 1),
    ("*", 1),
    ("/", 1),
    ("\\\\", 1),
    ("@", 1),
    ("bitShift:", 1),
    ("//", 1),
    ("bitAnd:", 1),
    ("bitOr:", 1),
    ("at:", 1),
    ("at:put:", 2),
    ("size", 0),
    ("next", 0),
    ("nextPut:", 1),
    ("atEnd", 0),
    ("==", 1),
    ("class", 0),
    ("blockCopy:", 1),
    ("value", 0),
    ("value:", 1),
    ("do:", 1),
    ("new", 0),
    ("new:", 1),
    ("x", 0),
    ("y", 0),
];

/// Instance specification as a SmallInteger oop (Blue Book bit numbering).
fn spec(pointers: bool, words: bool, indexable: bool, fixed: u16) -> Oop {
    (u16::from(pointers) << 15)
        | (u16::from(words) << 14)
        | (u16::from(indexable) << 13)
        | (fixed << 1)
        | 1
}

fn int(v: i32) -> Oop {
    int_oop(v).unwrap()
}

struct World {
    mem: Memory,
    symbols: HashMap<String, Oop>,
    /// Class of all class objects; its dictionary holds new and new:.
    class_class: Oop,
    object: Oop,
    undefined_object: Oop,
}

impl World {
    fn new(word_limit: usize) -> World {
        let mut mem = Memory::new(word_limit);
        // Reserve the guaranteed oops so allocation does not hand them out.
        for o in (2..=oop::LAST_SPECIAL_OOP).step_by(2) {
            mem.put_at(
                o,
                Object {
                    class: oop::NIL,
                    body: Body::Pointers(vec![]),
                },
            )
            .unwrap();
        }
        let mut w = World {
            mem,
            symbols: HashMap::new(),
            class_class: 0,
            object: 0,
            undefined_object: 0,
        };
        let class_class = w.mem.allocate(oop::NIL, Body::Pointers(vec![])).unwrap();
        w.class_class = class_class;
        let object = w.new_class(oop::NIL, spec(true, true, false, 0));
        w.object = object;
        let symbol_class = w.new_class(object, spec(false, false, true, 0));
        w.symbols.insert("<Symbol>".into(), symbol_class);
        // Class of class objects: a pointer class with 3 fixed fields.
        w.put_class(class_class, object, spec(true, true, false, 3));
        w.mem.get_mut(class_class).unwrap().class = class_class;

        let undefined_object = w.new_class(object, spec(true, true, false, 0));
        w.undefined_object = undefined_object;
        let false_class = w.new_class(object, spec(true, true, false, 0));
        let true_class = w.new_class(object, spec(true, true, false, 0));
        w.put(oop::NIL, undefined_object, Body::Pointers(vec![]));
        w.put(oop::FALSE, false_class, Body::Pointers(vec![]));
        w.put(oop::TRUE, true_class, Body::Pointers(vec![]));

        for (o, s) in [
            (oop::CLASS_SMALL_INTEGER, spec(false, false, false, 0)),
            (oop::CLASS_STRING, spec(false, false, true, 0)),
            (oop::CLASS_ARRAY, spec(true, true, true, 0)),
            (oop::CLASS_FLOAT, spec(false, true, false, 2)),
            (oop::CLASS_METHOD_CONTEXT, spec(true, true, true, 6)),
            (oop::CLASS_BLOCK_CONTEXT, spec(true, true, true, 6)),
            (oop::CLASS_POINT, spec(true, true, false, 2)),
            (
                oop::CLASS_LARGE_POSITIVE_INTEGER,
                spec(false, false, true, 0),
            ),
            (oop::CLASS_MESSAGE, spec(true, true, false, 2)),
            (oop::CLASS_COMPILED_METHOD, spec(false, false, true, 0)),
            (oop::CLASS_CHARACTER, spec(true, true, false, 1)),
        ] {
            w.put_class(o, object, s);
        }
        for (o, name) in [
            (oop::DOES_NOT_UNDERSTAND_SELECTOR, "doesNotUnderstand:"),
            (oop::CANNOT_RETURN_SELECTOR, "cannotReturn:"),
            (oop::MUST_BE_BOOLEAN_SELECTOR, "mustBeBoolean"),
        ] {
            w.put(o, symbol_class, Body::Bytes(name.as_bytes().to_vec()));
            w.symbols.insert(name.into(), o);
        }
        let mut specials = Vec::new();
        for (name, argc) in SPECIAL_SELECTORS {
            specials.push(w.symbol(name));
            specials.push(int(argc));
        }
        w.put(
            oop::SPECIAL_SELECTORS,
            oop::CLASS_ARRAY,
            Body::Pointers(specials),
        );
        let mut chars = Vec::new();
        for c in 0..256 {
            chars.push(
                w.mem
                    .allocate(oop::CLASS_CHARACTER, Body::Pointers(vec![int(c)]))
                    .unwrap(),
            );
        }
        w.put(
            oop::CHARACTER_TABLE,
            oop::CLASS_ARRAY,
            Body::Pointers(chars),
        );

        // Behavior>>new and new: as primitives 70 and 71.
        let new = w.method(class_class, 0, 0, vec![], vec![112, 124], 70);
        w.add_method(class_class, "new", new);
        let new_with = w.method(class_class, 1, 1, vec![], vec![112, 124], 71);
        w.add_method(class_class, "new:", new_with);
        w
    }

    fn put(&mut self, o: Oop, class: Oop, body: Body) {
        self.mem.put_at(o, Object { class, body }).unwrap();
    }

    fn empty_dictionary(&mut self) -> Oop {
        let methods = self
            .mem
            .allocate(oop::CLASS_ARRAY, Body::Pointers(vec![oop::NIL; 16]))
            .unwrap();
        let mut fields = vec![oop::NIL; idx::SELECTOR_START + 16];
        fields[0] = int(0);
        fields[idx::METHOD_ARRAY] = methods;
        self.mem.allocate(oop::NIL, Body::Pointers(fields)).unwrap()
    }

    fn put_class(&mut self, o: Oop, superclass: Oop, instance_spec: Oop) {
        let dict = self.empty_dictionary();
        self.put(
            o,
            self.class_class,
            Body::Pointers(vec![superclass, dict, instance_spec]),
        );
    }

    fn new_class(&mut self, superclass: Oop, instance_spec: Oop) -> Oop {
        let dict = self.empty_dictionary();
        self.mem
            .allocate(
                self.class_class,
                Body::Pointers(vec![superclass, dict, instance_spec]),
            )
            .unwrap()
    }

    fn symbol(&mut self, name: &str) -> Oop {
        if let Some(&s) = self.symbols.get(name) {
            return s;
        }
        let class = self.symbols["<Symbol>"];
        let s = self
            .mem
            .allocate(class, Body::Bytes(name.as_bytes().to_vec()))
            .unwrap();
        self.symbols.insert(name.into(), s);
        s
    }

    /// Builds a CompiledMethod. The class association is appended as the last
    /// literal and the header extension before it when there is a primitive.
    fn method(
        &mut self,
        class: Oop,
        args: u16,
        temps: u16,
        mut literals: Vec<Oop>,
        code: Vec<u8>,
        prim: u16,
    ) -> Oop {
        let flag = if prim > 0 || args > 4 { 7 } else { args };
        if flag == 7 {
            literals.push((args << 9) | (prim << 1) | 1);
        }
        let assoc = self
            .mem
            .allocate(oop::NIL, Body::Pointers(vec![oop::NIL, class]))
            .unwrap();
        literals.push(assoc);
        let header = (flag << 13) | (temps << 8) | ((literals.len() as u16) << 1) | 1;
        let mut pointers = vec![header];
        pointers.extend(literals);
        self.mem
            .allocate(
                oop::CLASS_COMPILED_METHOD,
                Body::Method {
                    pointers,
                    bytecodes: code,
                },
            )
            .unwrap()
    }

    /// A method whose header says "return instance variable `field`" (flag 6).
    fn quick_field_method(&mut self, field: u16) -> Oop {
        let header = (6 << 13) | (field << 8) | 1;
        self.mem
            .allocate(
                oop::CLASS_COMPILED_METHOD,
                Body::Method {
                    pointers: vec![header],
                    bytecodes: vec![],
                },
            )
            .unwrap()
    }

    /// Inserts into the class's method dictionary with the Blue Book hash.
    fn add_method(&mut self, class: Oop, selector: &str, method: Oop) {
        let sel = self.symbol(selector);
        let dict = self
            .mem
            .fetch_pointer(class, idx::MESSAGE_DICTIONARY)
            .unwrap();
        let methods = self.mem.fetch_pointer(dict, idx::METHOD_ARRAY).unwrap();
        let mut i = (sel >> 1) as usize & 15;
        while self
            .mem
            .fetch_pointer(dict, idx::SELECTOR_START + i)
            .unwrap()
            != oop::NIL
        {
            i = (i + 1) & 15;
        }
        self.mem
            .store_pointer(dict, idx::SELECTOR_START + i, sel)
            .unwrap();
        self.mem.store_pointer(methods, i, method).unwrap();
    }

    /// Runs `code` as a method of nil with the given literals and temps, and
    /// returns what it answers.
    fn run_doit(self, temps: u16, literals: Vec<Oop>, code: Vec<u8>) -> (Interpreter, Oop) {
        self.run_doit_budget(temps, literals, code, 1_000_000)
    }

    fn run_doit_budget(
        self,
        temps: u16,
        literals: Vec<Oop>,
        code: Vec<u8>,
        budget: u64,
    ) -> (Interpreter, Oop) {
        self.run_doit_with(temps, literals, code, budget, |_| {})
    }

    /// Like `run_doit`, with method frames (stack contexts) on.
    fn run_framed(self, temps: u16, literals: Vec<Oop>, code: Vec<u8>) -> (Interpreter, Oop) {
        self.run_doit_with(temps, literals, code, 1_000_000, |vm| {
            vm.set_stack_contexts(true).unwrap();
        })
    }

    /// Like `run_doit_budget`, calling `setup` on the interpreter first.
    fn run_doit_with(
        mut self,
        temps: u16,
        literals: Vec<Oop>,
        code: Vec<u8>,
        budget: u64,
        setup: impl FnOnce(&mut Interpreter),
    ) -> (Interpreter, Oop) {
        let undefined = self.undefined_object;
        let method = self.method(undefined, 0, temps, literals, code, 0);
        let literal_count = self.mem.fetch_pointer(method, 0).unwrap() >> 1 & 63;
        let mut fields = vec![oop::NIL; idx::TEMP_FRAME_START + 32];
        fields[idx::INSTRUCTION_POINTER] = int((literal_count as i32 + 1) * 2 + 1);
        fields[idx::STACK_POINTER] = int(temps as i32);
        fields[idx::METHOD] = method;
        fields[idx::RECEIVER] = oop::NIL;
        let context = self
            .mem
            .allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields))
            .unwrap();
        let mut vm = Interpreter::with_context(self.mem, context).unwrap();
        vm.halt_on_nil_return = true;
        setup(&mut vm);
        match vm.run(Some(budget)).unwrap() {
            Stop::Returned(v) => (vm, v),
            other => panic!("expected a return, got {other:?}"),
        }
    }
}

#[test]
fn constants_and_arithmetic() {
    // 1 + 2, then * 2 - 1 = 5
    let (_, r) =
        World::new(1 << 20).run_doit(0, vec![], vec![118, 119, 176, 119, 184, 118, 177, 124]);
    assert_eq!(int_value(r), 5);
}

#[test]
fn recursive_send_factorial() {
    let mut w = World::new(1 << 20);
    let fact = w.symbol("fact");
    // fact: self <= 1 ifTrue: [^1]. ^self * (self - 1) fact
    let m = w.method(
        oop::CLASS_SMALL_INTEGER,
        0,
        0,
        vec![fact],
        vec![
            112, 118, 180, 153, 118, 124, 112, 112, 118, 177, 208, 184, 124,
        ],
        0,
    );
    w.add_method(oop::CLASS_SMALL_INTEGER, "fact", m);
    let (_, r) = w.run_doit(0, vec![int(7), fact], vec![32, 209, 124]);
    assert_eq!(int_value(r), 5040);
}

#[test]
fn blocks_share_home_temporaries() {
    // | t x | t := 0. [:x | t := t + x] value: 5. [:x | t := t + x] value: 10. ^t
    let block = [137, 118, 200, 164, 7, 105, 16, 17, 176, 129, 64, 125];
    let mut code = vec![117, 104];
    code.extend(block);
    code.extend([32, 202, 135]);
    code.extend(block);
    code.extend([33, 202, 135, 16, 124]);
    let (_, r) = World::new(1 << 20).run_doit(2, vec![int(5), int(10)], code);
    assert_eq!(int_value(r), 15);
}

#[test]
fn non_local_return_from_block() {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    // nlr: [^42] value. ^0
    let m = w.method(
        undefined,
        0,
        0,
        vec![int(42)],
        vec![137, 117, 200, 164, 2, 32, 124, 201, 135, 117, 124],
        0,
    );
    w.add_method(undefined, "nlr", m);
    let nlr = w.symbol("nlr");
    // ^(nil nlr) + 1
    let (_, r) = w.run_doit(0, vec![nlr], vec![112, 208, 118, 176, 124]);
    assert_eq!(int_value(r), 43);
}

#[test]
fn does_not_understand_builds_a_message() {
    let mut w = World::new(1 << 20);
    let object = w.object;
    // doesNotUnderstand: aMessage  ^aMessage
    let dnu = w.method(object, 1, 1, vec![], vec![16, 124], 0);
    w.add_method(object, "doesNotUnderstand:", dnu);
    let foo = w.symbol("foo:");
    // ^3 foo: 4
    let (vm, r) = w.run_doit(0, vec![int(3), int(4), foo], vec![32, 33, 226, 124]);
    assert_eq!(vm.mem.class_of(r), Ok(oop::CLASS_MESSAGE));
    assert_eq!(vm.mem.fetch_pointer(r, idx::MESSAGE_SELECTOR), Ok(foo));
    let args = vm.mem.fetch_pointer(r, idx::MESSAGE_ARGUMENTS).unwrap();
    assert_eq!(vm.mem.fetch_pointer(args, 0), Ok(int(4)));
}

#[test]
fn primitive_failure_runs_fallback_code() {
    let mut w = World::new(1 << 20);
    // plus: arg  <primitive: 1>  ^99
    let m = w.method(
        oop::CLASS_SMALL_INTEGER,
        1,
        1,
        vec![int(99)],
        vec![32, 124],
        1,
    );
    w.add_method(oop::CLASS_SMALL_INTEGER, "plus:", m);
    let plus = w.symbol("plus:");
    // ^(3 plus: 4) + (3 plus: nil)
    let (_, r) = w.run_doit(
        0,
        vec![int(3), int(4), plus],
        vec![32, 33, 226, 32, 115, 226, 176, 124],
    );
    assert_eq!(int_value(r), 7 + 99);
}

#[test]
fn must_be_boolean_is_sent_for_non_boolean_condition() {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 0, 0, vec![int(77)], vec![32, 124], 0);
    w.add_method(undefined, "mustBeBoolean", m);
    // nil ifFalse: [...]: the condition is nil, so mustBeBoolean answers 77.
    let (_, r) = w.run_doit(0, vec![], vec![115, 152, 124, 117, 124]);
    assert_eq!(int_value(r), 77);
}

#[test]
fn quick_methods_and_points() {
    let mut w = World::new(1 << 20);
    let y = w.quick_field_method(1);
    w.add_method(oop::CLASS_POINT, "y", y);
    // ^(3 @ 4) y
    let (_, r) = w.run_doit(0, vec![int(3), int(4)], vec![32, 33, 187, 207, 124]);
    assert_eq!(int_value(r), 4);
}

#[test]
fn integer_overflow_falls_back_to_a_send() {
    let mut w = World::new(1 << 20);
    let object = w.object;
    let dnu = w.method(object, 1, 1, vec![int(-1)], vec![32, 124], 0);
    w.add_method(object, "doesNotUnderstand:", dnu);
    // 16383 + 1 does not fit in a SmallInteger; without the large integer
    // primitives, and with no + method in SmallInteger here, the send ends
    // in doesNotUnderstand:.
    let (_, r) = w.run_doit_with(0, vec![int(16383)], vec![32, 118, 176, 124], 1000, |vm| {
        vm.set_large_integer_primitives(false)
    });
    assert_eq!(int_value(r), -1);
}

#[test]
fn integer_overflow_answers_a_large_positive_integer() {
    let w = World::new(1 << 20);
    // 16383 + 1 = 16384, a LargePositiveInteger with bytes 00 40, as the
    // image's fallback (Integer>>+) would answer.
    let (vm, r) = w.run_doit(0, vec![int(16383)], vec![32, 118, 176, 124]);
    assert_eq!(vm.mem.class_of(r), Ok(oop::CLASS_LARGE_POSITIVE_INTEGER));
    assert_eq!(vm.mem.fetch_byte(r, 0), Ok(0x00));
    assert_eq!(vm.mem.fetch_byte(r, 1), Ok(0x40));
    assert_eq!(vm.mem.length_of(r), Ok(2));
}

#[test]
fn garbage_is_collected_while_running() {
    let w = World::new(200_000);
    let array = oop::CLASS_ARRAY;
    // | t | t := 0. [t < 15000] whileTrue: [Array new: 10. t := t + 1]. ^t
    let code = vec![
        117, 104, // t := 0
        16, 33, 178, 172, 10, // loop: t < 15000 ifFalse: jump to end
        34, 35, 205, 135, // Array new: 10; pop
        16, 118, 176, 104, // t := t + 1
        163, 241, // jump back to loop
        16, 124,
    ];
    let (vm, r) = w.run_doit_budget(
        1,
        vec![int(0), int(15000), array, int(10)],
        code,
        10_000_000,
    );
    assert_eq!(int_value(r), 15000);
    // 150,000 words were allocated in all; most must have been reclaimed.
    assert!(
        vm.mem.words_used() < 100_000,
        "words used: {}",
        vm.mem.words_used()
    );
}

#[test]
fn malformed_code_is_an_error_not_a_crash() {
    let w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let mut w = w;
    let method = w.method(undefined, 0, 0, vec![], vec![16, 124], 0); // pushes a temp that does not exist
    let mut fields = vec![oop::NIL; idx::TEMP_FRAME_START];
    fields[idx::INSTRUCTION_POINTER] = int(5);
    fields[idx::STACK_POINTER] = int(0);
    fields[idx::METHOD] = method;
    let context = w
        .mem
        .allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields))
        .unwrap();
    let mut vm = Interpreter::with_context(w.mem, context).unwrap();
    assert!(vm.run(Some(100)).is_err());
}

#[test]
fn semaphore_signal_switches_to_higher_priority_process() {
    let mut w = World::new(1 << 20);
    let object = w.object;
    let undefined = w.undefined_object;
    let semaphore_class = w.new_class(object, spec(true, true, false, 3));
    let signal = w.method(semaphore_class, 0, 0, vec![], vec![112, 124], 85);
    w.add_method(semaphore_class, "signal", signal);
    let process_class = w.new_class(object, spec(true, true, false, 4));

    // Process lists for priorities 1 and 2, and the scheduler.
    let lists: Vec<Oop> = (0..2)
        .map(|_| {
            w.mem
                .allocate(object, Body::Pointers(vec![oop::NIL, oop::NIL]))
                .unwrap()
        })
        .collect();
    let lists = w
        .mem
        .allocate(oop::CLASS_ARRAY, Body::Pointers(lists))
        .unwrap();
    let main = w
        .mem
        .allocate(
            process_class,
            Body::Pointers(vec![oop::NIL, oop::NIL, int(1), oop::NIL]),
        )
        .unwrap();
    let scheduler = w
        .mem
        .allocate(object, Body::Pointers(vec![lists, main]))
        .unwrap();
    w.put(
        oop::SCHEDULER_ASSOCIATION,
        object,
        Body::Pointers(vec![oop::NIL, scheduler]),
    );

    // A priority-2 process waiting on the semaphore; when it runs it answers 99.
    let waiter_method = w.method(undefined, 0, 0, vec![int(99)], vec![32, 124], 0);
    let mut fields = vec![oop::NIL; idx::TEMP_FRAME_START + 12];
    fields[idx::INSTRUCTION_POINTER] = int(7); // two literals: (2 + 1) * 2 + 1
    fields[idx::STACK_POINTER] = int(0);
    fields[idx::METHOD] = waiter_method;
    let waiter_context = w
        .mem
        .allocate(oop::CLASS_METHOD_CONTEXT, Body::Pointers(fields))
        .unwrap();
    let waiter = w
        .mem
        .allocate(
            process_class,
            Body::Pointers(vec![oop::NIL, waiter_context, int(2), oop::NIL]),
        )
        .unwrap();
    let sema = w
        .mem
        .allocate(
            semaphore_class,
            Body::Pointers(vec![waiter, waiter, int(0)]),
        )
        .unwrap();
    w.mem.store_pointer(waiter, idx::MY_LIST, sema).unwrap();

    let sig = w.symbol("signal");
    // sema signal. ^0  -- the waiter preempts us and answers 99 first.
    let (vm, r) = w.run_doit(0, vec![sema, sig], vec![32, 209, 135, 117, 124]);
    assert_eq!(int_value(r), 99);
    assert_eq!(
        vm.mem.fetch_pointer(scheduler, idx::ACTIVE_PROCESS),
        Ok(waiter)
    );
    // The main process was put back on its run queue.
    let list1 = vm.mem.fetch_pointer(lists, 0).unwrap();
    assert_eq!(vm.mem.fetch_pointer(list1, idx::FIRST_LINK), Ok(main));
}

/// A Form class (bits width height offset), a word-array class and a
/// BitBlt class with the 14 instance variables of the Xerox image.
fn graphics_classes(w: &mut World) -> (Oop, Oop, Oop) {
    let object = w.object;
    let form = w.new_class(object, spec(true, false, false, 4));
    let words = w.new_class(object, spec(false, true, true, 0));
    let bitblt = w.new_class(object, spec(true, false, false, 14));
    (form, words, bitblt)
}

fn new_form(w: &mut World, form: Oop, words: Oop, width: i32, height: i32) -> (Oop, Oop) {
    let raster = (width as usize).div_ceil(16);
    let bits = w
        .mem
        .allocate(words, Body::Words(vec![0; raster * height as usize]))
        .unwrap();
    let f = w
        .mem
        .allocate(
            form,
            Body::Pointers(vec![bits, int(width), int(height), oop::NIL]),
        )
        .unwrap();
    (f, bits)
}

/// Sends `copyBits` (primitive 96, fallback ^-1) to a BitBlt that fills a
/// 32x2 form's pixels 4-11 on lines 1-5 with combination rule `rule`.
fn copy_bits_with_rule(rule: i32) -> (Interpreter, Oop, Oop, Oop) {
    let mut w = World::new(1 << 20);
    let (form, words, bitblt) = graphics_classes(&mut w);
    let (dest, bits) = new_form(&mut w, form, words, 32, 2);
    let m = w.method(bitblt, 0, 0, vec![], vec![116, 124], 96);
    w.add_method(bitblt, "copyBits", m);
    // destForm sourceForm halftoneForm combinationRule destX destY width
    // height sourceX sourceY clipX clipY clipWidth clipHeight
    let fields = vec![
        dest,
        oop::NIL,
        oop::NIL,
        int(rule),
        int(4),
        int(1),
        int(8),
        int(5),
        int(0),
        int(0),
        int(0),
        int(0),
        int(32),
        int(2),
    ];
    let bb = w.mem.allocate(bitblt, Body::Pointers(fields)).unwrap();
    let selector = w.symbol("copyBits");
    // ^bb copyBits
    let (vm, r) = w.run_doit(0, vec![selector, bb], vec![33, 208, 124]);
    (vm, r, bb, bits)
}

#[test]
fn copy_bits_primitive_fills_the_destination() {
    let (vm, r, bb, bits) = copy_bits_with_rule(15);
    assert_eq!(r, bb, "the primitive answers the receiver");
    // Line 0 is above destY; lines 2-5 are outside the 2-line form.
    assert_eq!(vm.mem.fetch_word(bits, 0), Ok(0));
    assert_eq!(vm.mem.fetch_word(bits, 1), Ok(0));
    assert_eq!(vm.mem.fetch_word(bits, 2), Ok(0x0FF0));
    assert_eq!(vm.mem.fetch_word(bits, 3), Ok(0));
}

#[test]
fn copy_bits_paints_with_rule_16() {
    // Rule 16 is the image's Form paint (BitBlt>>paintBits): with no
    // halftone it is one copy with rule under (7), source or destination.
    let (vm, r, bb, bits) = copy_bits_with_rule(16);
    assert_eq!(r, bb, "the primitive answers the receiver");
    assert_eq!(vm.mem.fetch_word(bits, 2), Ok(0x0FF0));
}

#[test]
fn copy_bits_fails_for_rules_above_16() {
    let (vm, r, _, bits) = copy_bits_with_rule(17);
    assert_eq!(int_value(r), -1);
    assert_eq!(vm.mem.fetch_word(bits, 2), Ok(0));
}

#[test]
fn input_words_reach_the_image() {
    for (post, expected) in [
        // Key down 'A': type 3, code 65.
        (0, 3 << 12 | 65),
        // Red button up: type 4, code 130 (a LargePositiveInteger).
        (1, 4 << 12 | 130),
        // Mouse x = 100: type 1.
        (2, 1 << 12 | 100),
    ] {
        let mut w = World::new(1 << 20);
        let undefined = w.undefined_object;
        // primInputWord <primitive: 95> with fallback ^-1
        let m = w.method(undefined, 0, 0, vec![], vec![116, 124], 95);
        w.add_method(undefined, "primInputWord", m);
        let selector = w.symbol("primInputWord");
        let (vm, r) = w.run_doit_with(
            0,
            vec![selector],
            vec![115, 208, 124],
            1000,
            |vm| match post {
                0 => vm.key_code(65, true),
                1 => vm.mouse_button(st80_vm::MouseButton::Red, false),
                _ => vm.mouse_moved(100, 0),
            },
        );
        let got = if oop::is_int(r) {
            int_value(r)
        } else {
            let b0 = vm.mem.fetch_byte(r, 0).unwrap() as i32;
            let b1 = vm.mem.fetch_byte(r, 1).unwrap() as i32;
            assert_eq!(vm.mem.class_of(r), Ok(oop::CLASS_LARGE_POSITIVE_INTEGER));
            b0 | b1 << 8
        };
        assert_eq!(got, expected);
    }
    // With nothing queued the primitive fails.
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 0, 0, vec![], vec![116, 124], 95);
    w.add_method(undefined, "primInputWord", m);
    let selector = w.symbol("primInputWord");
    let (_, r) = w.run_doit(0, vec![selector], vec![115, 208, 124]);
    assert_eq!(int_value(r), -1);
}

/// `beCursor` (primitive 101) on a 16x16 form with offset -7@-3, then
/// `primCursorLocPut: 3@4` (primitive 91): the host sees the offset and the
/// move.
#[test]
fn cursor_offset_and_moves_reach_the_host() {
    let mut w = World::new(1 << 20);
    let (form, words, _) = graphics_classes(&mut w);
    let (cursor, _) = new_form(&mut w, form, words, 16, 16);
    let offset = w
        .mem
        .allocate(oop::CLASS_POINT, Body::Pointers(vec![int(-7), int(-3)]))
        .unwrap();
    w.mem.store_pointer(cursor, 3, offset).unwrap();
    let point = w
        .mem
        .allocate(oop::CLASS_POINT, Body::Pointers(vec![int(3), int(4)]))
        .unwrap();
    let m = w.method(form, 0, 0, vec![], vec![120, 124], 101);
    w.add_method(form, "beCursor", m);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 1, 1, vec![], vec![120, 124], 91);
    w.add_method(undefined, "primCursorLocPut:", m);
    let be_cursor = w.symbol("beCursor");
    let loc_put = w.symbol("primCursorLocPut:");
    // cursor beCursor. nil primCursorLocPut: point. ^nil
    let (mut vm, _) = w.run_doit_with(
        0,
        vec![cursor, be_cursor, loc_put, point],
        vec![32, 209, 135, 115, 35, 226, 135, 115, 124],
        1000,
        |vm| {
            assert_eq!(vm.cursor_offset(), (0, 0), "no cursor yet");
            assert_eq!(vm.take_cursor_moved(), None);
        },
    );
    assert_eq!(vm.cursor_offset(), (-7, -3));
    assert!(vm.cursor_linked());
    assert_eq!(vm.take_cursor_moved(), Some((3, 4)));
    assert_eq!(vm.take_cursor_moved(), None, "taken once");
    assert_eq!(vm.cursor_location(), (3, 4));
}

/// Registers a new input semaphore twice (`primInputSemaphore:`, primitive
/// 93) after `setup` has posted input with no semaphore registered, and
/// answers the semaphore's excess signals.
fn input_signals_after_registering(setup: impl FnOnce(&mut Interpreter)) -> i32 {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let sema = w
        .mem
        .allocate(
            oop::CLASS_SEMAPHORE,
            Body::Pointers(vec![oop::NIL, oop::NIL, int(0)]),
        )
        .unwrap();
    // primInputSemaphore: <primitive: 93> with fallback ^-1
    let m = w.method(undefined, 1, 1, vec![], vec![116, 124], 93);
    w.add_method(undefined, "primInputSemaphore:", m);
    let selector = w.symbol("primInputSemaphore:");
    // nil primInputSemaphore: sema. nil primInputSemaphore: sema. ^sema
    let (vm, r) = w.run_doit_with(
        0,
        vec![selector, sema],
        vec![115, 33, 224, 135, 115, 33, 224, 135, 33, 124],
        1000,
        setup,
    );
    assert_eq!(r, sema);
    int_value(vm.mem.fetch_pointer(sema, 2).unwrap())
}

#[test]
fn input_semaphore_is_signalled_for_words_queued_before_it() {
    // A mouse move before the image registers its semaphore queues two
    // words (x and y). Without a signal for each, the image would stay two
    // words behind for good. Registering the same semaphore again adds
    // nothing.
    assert_eq!(
        input_signals_after_registering(|vm| vm.mouse_moved(300, 470)),
        2
    );
    assert_eq!(input_signals_after_registering(|_| {}), 0);
}

#[test]
fn a_full_input_queue_drops_new_words() {
    // Past the queue's limit new words are dropped, so every queued word
    // still has exactly one signal.
    let signals = input_signals_after_registering(|vm| {
        for i in 0..5000 {
            vm.mouse_moved(i % 600, 0);
        }
    });
    assert_eq!(signals, 4096);
}

#[test]
fn timer_signals_its_semaphore() {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let sema = w
        .mem
        .allocate(
            oop::CLASS_SEMAPHORE,
            Body::Pointers(vec![oop::NIL, oop::NIL, int(0)]),
        )
        .unwrap();
    // A 4-byte millisecond time of 0, which has always passed.
    let when = w
        .mem
        .allocate(oop::CLASS_LARGE_POSITIVE_INTEGER, Body::Bytes(vec![0; 4]))
        .unwrap();
    // signal:atMilliseconds: <primitive: 100> with fallback ^-1
    let m = w.method(undefined, 2, 2, vec![], vec![116, 124], 100);
    w.add_method(undefined, "signal:atMilliseconds:", m);
    let selector = w.symbol("signal:atMilliseconds:");
    // nil signal: sema atMilliseconds: when. ^sema
    let (vm, r) = w.run_doit(
        0,
        vec![selector, sema, when],
        vec![115, 33, 34, 240, 135, 33, 136, 135, 124],
    );
    assert_eq!(r, sema);
    assert_eq!(vm.mem.fetch_pointer(sema, 2), Ok(int(1)));
}

/// Sends `utcOffset` (primitive 162, falling back to `^999`) to nil, with
/// `minutes` as the host's offset from UTC.
fn utc_offset_with(minutes: Option<i32>) -> i32 {
    struct Fixed(Option<i32>);
    impl st80_vm::Host for Fixed {
        fn utc_offset_minutes(&mut self) -> Option<i32> {
            self.0
        }
    }
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 0, 0, vec![int(999)], vec![32, 124], 162);
    w.add_method(undefined, "utcOffset", m);
    let selector = w.symbol("utcOffset");
    // ^nil utcOffset
    let (_, r) = w.run_doit_with(0, vec![selector], vec![115, 208, 124], 1_000_000, |vm| {
        vm.set_host(Box::new(Fixed(minutes)))
    });
    int_value(r)
}

#[test]
fn utc_offset_comes_from_the_host() {
    assert_eq!(utc_offset_with(None), 999, "fails without an offset");
    assert_eq!(utc_offset_with(Some(60)), 60);
    assert_eq!(utc_offset_with(Some(-330)), -330);
    assert_eq!(
        utc_offset_with(Some(5000)),
        999,
        "fails for an impossible offset"
    );
}

/// Sends `scrollDelta` (primitive 169, falling back to `^999`) to nil twice
/// and answers the sum, after `wheel` reported scrolling to the VM.
fn scroll_delta_twice(wheel: impl FnOnce(&mut st80_vm::Interpreter)) -> i32 {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 0, 0, vec![int(999)], vec![32, 124], 169);
    w.add_method(undefined, "scrollDelta", m);
    let selector = w.symbol("scrollDelta");
    // ^nil scrollDelta + nil scrollDelta
    let (_, r) = w.run_doit_with(
        0,
        vec![selector],
        vec![115, 208, 115, 208, 176, 124],
        1_000_000,
        wheel,
    );
    int_value(r)
}

#[test]
fn scroll_delta_sums_the_wheel_and_starts_again() {
    // The second read answers 0, so the sum is the first read.
    assert_eq!(scroll_delta_twice(|_| {}), 0);
    assert_eq!(
        scroll_delta_twice(|vm| {
            vm.scroll_wheel(30);
            vm.scroll_wheel(-5);
        }),
        25
    );
    assert_eq!(
        scroll_delta_twice(|vm| vm.scroll_wheel(100_000)),
        4096,
        "held to 4096"
    );
    assert_eq!(scroll_delta_twice(|vm| vm.scroll_wheel(-100_000)), -4096);
}

/// A world with host window primitives as methods of nil (`open:title:`
/// 170, `close:` 171, `next:` 174, each falling back to `^-1`), a 20x10
/// form and the String 'Scribble'.
fn window_world() -> (World, Oop, Oop) {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    for (selector, args, prim) in [
        ("open:title:", 2, 170),
        ("close:", 1, 171),
        ("next:", 1, 174),
        ("window:input:", 2, 176),
    ] {
        let m = w.method(undefined, args, args, vec![int(-1)], vec![32, 124], prim);
        w.add_method(undefined, selector, m);
    }
    let (form, words, _) = graphics_classes(&mut w);
    let (f, _) = new_form(&mut w, form, words, 20, 10);
    let title = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(b"Scribble".to_vec()))
        .unwrap();
    (w, f, title)
}

#[test]
fn host_windows_open_and_close() {
    let (mut w, f, title) = window_world();
    let open = w.symbol("open:title:");
    // ^nil open: f title: 'Scribble'
    let (mut vm, r) = w.run_doit(0, vec![open, f, title], vec![115, 33, 34, 240, 124]);
    assert_eq!(int_value(r), 1, "the first window's number");
    let windows = vm.host_windows();
    assert_eq!(windows.len(), 1);
    assert_eq!((windows[0].id, windows[0].title), (1, "Scribble"));
    let form = vm.window_form(1).unwrap();
    assert_eq!((form.width, form.height), (20, 10));
    assert!(vm.take_window_changed(1), "a new window is drawn");
    assert!(!vm.take_window_changed(1));
    // Events for a window that is not open are dropped.
    vm.post_window_event(7, st80_vm::WindowEvent::CloseRequested);

    let (mut w, f, title) = window_world();
    let open = w.symbol("open:title:");
    let close = w.symbol("close:");
    // nil open: f title: 'Scribble'. ^nil close: 1
    let (vm, r) = w.run_doit(
        0,
        vec![open, f, title, int(1), close],
        vec![115, 33, 34, 240, 135, 115, 35, 228, 124],
    );
    assert_eq!(r, oop::TRUE);
    assert!(vm.host_windows().is_empty());
}

#[test]
fn no_window_event_answers_false() {
    let (mut w, _, _) = window_world();
    let next = w.symbol("next:");
    let array = w
        .mem
        .allocate(oop::CLASS_ARRAY, Body::Pointers(vec![oop::NIL; 5]))
        .unwrap();
    // ^nil next: array
    let (_, r) = w.run_doit(0, vec![next, array], vec![115, 33, 224, 124]);
    assert_eq!(r, oop::FALSE);
}

#[test]
fn host_window_can_feed_the_image_input() {
    let (mut w, f, title) = window_world();
    let open = w.symbol("open:title:");
    let input = w.symbol("window:input:");
    // nil open: f title: 'Scribble'. ^nil window: 1 input: true
    let (mut vm, r) = w.run_doit(
        0,
        vec![open, f, title, input],
        vec![115, 33, 34, 240, 135, 115, 118, 113, 243, 124],
    );
    assert_eq!(r, oop::TRUE);
    assert!(vm.window_input(1));
    assert!(!vm.window_input(2), "no such window");
    // No window semaphore registered: the display's focus is not reported.
    vm.post_display_focus(true);
    assert!(vm.host_windows().len() == 1);
}

/// ^nil setting: aName, where setting: is primitive 177 and answers -1
/// when it fails.
fn host_setting_doit(name: &str, setup: impl FnOnce(&mut Interpreter)) -> (Interpreter, Oop) {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 1, 1, vec![int(-1)], vec![32, 124], 177);
    w.add_method(undefined, "setting:", m);
    let selector = w.symbol("setting:");
    let string = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(name.as_bytes().to_vec()))
        .unwrap();
    w.run_doit_with(
        0,
        vec![selector, string],
        vec![115, 33, 224, 124],
        1_000_000,
        setup,
    )
}

#[test]
fn host_settings_as_strings() {
    let (vm, r) = host_setting_doit("AppleShowScrollBars", |vm| {
        vm.set_host_setting("AppleShowScrollBars", "WhenScrolling");
        vm.set_host_setting("AppleShowScrollBars", "Always");
    });
    assert_eq!(vm.mem.class_of(r).unwrap(), oop::CLASS_STRING);
    match &vm.mem.get(r).unwrap().body {
        Body::Bytes(b) => assert_eq!(b.as_slice(), b"Always", "the last value given"),
        other => panic!("expected bytes, got {other:?}"),
    }
    let (_, r) = host_setting_doit("NoSuchSetting", |vm| {
        vm.set_host_setting("AppleShowScrollBars", "Always");
    });
    assert_eq!(
        int_value(r),
        -1,
        "fails for a setting the host did not give"
    );
}

/// ^nil set: aName to: aValue, where set:to: is primitive 187 and answers
/// -1 when it fails.
fn set_host_setting_doit(name: &[u8], value: &[u8]) -> (Interpreter, Oop) {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 2, 2, vec![int(-1)], vec![32, 124], 187);
    w.add_method(undefined, "set:to:", m);
    let selector = w.symbol("set:to:");
    let mut string = |b: &[u8]| {
        w.mem
            .allocate(oop::CLASS_STRING, Body::Bytes(b.to_vec()))
            .unwrap()
    };
    let (n, v) = (string(name), string(value));
    w.run_doit_with(
        0,
        vec![selector, n, v],
        vec![115, 33, 34, 240, 124],
        1_000_000,
        |vm| vm.set_host_setting("FontPoints", "12"),
    )
}

#[test]
fn image_sets_host_settings() {
    let (mut vm, r) = set_host_setting_doit(b"FontPoints", b"16");
    assert_eq!(r, oop::TRUE);
    assert_eq!(vm.host_setting("FontPoints"), Some("16"));
    assert_eq!(
        vm.take_changed_host_settings(),
        vec![("FontPoints".to_string(), "16".to_string())]
    );
    assert!(vm.take_changed_host_settings().is_empty(), "taken once");
    vm.set_host_setting("FontPoints", "18");
    assert!(
        vm.take_changed_host_settings().is_empty(),
        "the host's own changes are not reported back"
    );
    let long = vec![b'x'; 300];
    let (mut vm, r) = set_host_setting_doit(b"FontFamily", &long);
    assert_eq!(int_value(r), -1, "fails for a value over 256 bytes");
    assert!(vm.take_changed_host_settings().is_empty());
}

#[test]
fn window_events_as_the_image_reads_them() {
    use st80_vm::WindowEvent as E;
    assert_eq!(E::CloseRequested.words(), [1, 0, 0, 0]);
    assert_eq!(
        E::Resized {
            width: 300,
            height: 200
        }
        .words(),
        [2, 300, 200, 0]
    );
    assert_eq!(E::MouseMoved { x: 5, y: 6 }.words(), [3, 5, 6, 0]);
    let down = E::Button {
        button: 1,
        down: true,
        x: 5,
        y: 6,
    };
    assert_eq!(down.words(), [4, 1, 5, 6]);
    let up = E::Button {
        button: 2,
        down: false,
        x: 5,
        y: 6,
    };
    assert_eq!(up.words(), [5, 2, 5, 6]);
    assert_eq!(E::Key { code: 65 }.words(), [6, 65, 0, 0]);
    assert_eq!(E::Focus { active: true }.words(), [7, 1, 0, 0]);
}

/// A world whose MethodContext class answers at:, at:put:, size and
/// instVarAt:put: with primitives 60, 61, 62 and 74, and `sender` as a quick
/// field return, for reading and writing the running context as an object.
fn context_world() -> World {
    let mut w = World::new(1 << 20);
    let ctx = oop::CLASS_METHOD_CONTEXT;
    for (selector, args, prim) in [("at:", 1, 60), ("at:put:", 2, 61), ("size", 0, 62)] {
        let m = w.method(ctx, args, args, vec![], vec![112, 124], prim);
        w.add_method(ctx, selector, m);
    }
    let m = w.method(ctx, 2, 2, vec![], vec![112, 124], 74);
    w.add_method(ctx, "instVarAt:put:", m);
    let sender = w.quick_field_method(idx::SENDER as u16);
    w.add_method(ctx, "sender", sender);
    w
}

#[test]
fn running_context_reads_its_own_temporaries() {
    // | t | t := 7. ^thisContext at: 1
    let (_, r) =
        context_world().run_doit(1, vec![int(7), int(1)], vec![32, 104, 137, 33, 192, 124]);
    assert_eq!(int_value(r), 7);
}

#[test]
fn running_context_writes_its_own_temporaries() {
    // | t | thisContext at: 1 put: 9. ^t
    let (_, r) = context_world().run_doit(
        1,
        vec![int(1), int(9)],
        vec![137, 32, 33, 193, 135, 16, 124],
    );
    assert_eq!(int_value(r), 9);
    // | t | ^(thisContext at: 1 put: 9) + 1: the stored value is the answer.
    let (_, r) = context_world().run_doit(
        1,
        vec![int(1), int(9)],
        vec![137, 32, 33, 193, 118, 176, 124],
    );
    assert_eq!(int_value(r), 10);
    // | t | thisContext instVarAt: 7 put: 5. ^t (field 7 is the first temporary)
    let mut w = context_world();
    let sel = w.symbol("instVarAt:put:");
    let (_, r) = w.run_doit(
        1,
        vec![int(7), int(5), sel],
        vec![137, 32, 33, 242, 135, 16, 124],
    );
    assert_eq!(int_value(r), 5);
}

#[test]
fn running_context_answers_its_size_and_sender() {
    // ^thisContext size (a doit context has 32 indexable fields)
    let (_, r) = context_world().run_doit(0, vec![], vec![137, 194, 124]);
    assert_eq!(int_value(r), 32);
    // caller  ^thisContext sender   (sender is a quick field return)
    // ^nil caller == thisContext
    let mut w = context_world();
    let undefined = w.undefined_object;
    let sender = w.symbol("sender");
    let m = w.method(undefined, 0, 0, vec![sender], vec![137, 208, 124], 0);
    w.add_method(undefined, "caller", m);
    let caller = w.symbol("caller");
    let (_, r) = w.run_doit(0, vec![caller], vec![115, 208, 137, 198, 124]);
    assert_eq!(r, oop::TRUE);
}

// --- Method frames (stack contexts) -----------------------------------------

#[test]
fn frames_run_recursive_sends() {
    let mut w = World::new(1 << 20);
    let fact = w.symbol("fact");
    let m = w.method(
        oop::CLASS_SMALL_INTEGER,
        0,
        0,
        vec![fact],
        vec![
            112, 118, 180, 153, 118, 124, 112, 112, 118, 177, 208, 184, 124,
        ],
        0,
    );
    w.add_method(oop::CLASS_SMALL_INTEGER, "fact", m);
    let (vm, r) = w.run_framed(0, vec![int(7), fact], vec![32, 209, 124]);
    assert_eq!(int_value(r), 5040);
    assert!(vm.stack_contexts());
}

#[test]
fn frames_beyond_the_limit_become_heap_contexts() {
    let mut w = World::new(1 << 20);
    let down = w.symbol("down");
    // down  self = 0 ifTrue: [^0]. ^(self - 1) down + 1
    let m = w.method(
        oop::CLASS_SMALL_INTEGER,
        0,
        0,
        vec![down],
        vec![
            112, 117, 182, 153, 117, 124, 112, 118, 177, 208, 118, 176, 124,
        ],
        0,
    );
    w.add_method(oop::CLASS_SMALL_INTEGER, "down", m);
    // ^10000 down: deeper than the frames kept before they are made heap
    // contexts.
    let (_, r) = w.run_doit_with(
        0,
        vec![int(10000), down],
        vec![32, 209, 124],
        10_000_000,
        |vm| {
            vm.set_stack_contexts(true).unwrap();
        },
    );
    assert_eq!(int_value(r), 10000);
}

#[test]
fn frames_with_blocks_and_non_local_return() {
    // Blocks share their home's temporaries (the home becomes a heap
    // context when the block is made).
    let block = [137, 118, 200, 164, 7, 105, 16, 17, 176, 129, 64, 125];
    let mut code = vec![117, 104];
    code.extend(block);
    code.extend([32, 202, 135]);
    code.extend(block);
    code.extend([33, 202, 135, 16, 124]);
    let (_, r) = World::new(1 << 20).run_framed(2, vec![int(5), int(10)], code);
    assert_eq!(int_value(r), 15);

    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(
        undefined,
        0,
        0,
        vec![int(42)],
        vec![137, 117, 200, 164, 2, 32, 124, 201, 135, 117, 124],
        0,
    );
    w.add_method(undefined, "nlr", m);
    let nlr = w.symbol("nlr");
    let (_, r) = w.run_framed(0, vec![nlr], vec![112, 208, 118, 176, 124]);
    assert_eq!(int_value(r), 43);
}

#[test]
fn frames_with_does_not_understand() {
    let mut w = World::new(1 << 20);
    let object = w.object;
    let dnu = w.method(object, 1, 1, vec![], vec![16, 124], 0);
    w.add_method(object, "doesNotUnderstand:", dnu);
    let foo = w.symbol("foo:");
    let (vm, r) = w.run_framed(0, vec![int(3), int(4), foo], vec![32, 33, 226, 124]);
    assert_eq!(vm.mem.class_of(r), Ok(oop::CLASS_MESSAGE));
    assert_eq!(vm.mem.fetch_pointer(r, idx::MESSAGE_SELECTOR), Ok(foo));
}

#[test]
fn frames_answer_this_context_and_sender() {
    // caller  ^thisContext sender sender, from a frame: the frames become
    // heap contexts with the right sender links.
    let mut w = context_world();
    let undefined = w.undefined_object;
    let sender = w.symbol("sender");
    let m = w.method(undefined, 0, 0, vec![sender], vec![137, 208, 208, 124], 0);
    w.add_method(undefined, "caller", m);
    // middle  ^nil caller   (a frame between the doit and caller)
    let caller = w.symbol("caller");
    let m = w.method(undefined, 0, 0, vec![caller], vec![115, 208, 124], 0);
    w.add_method(undefined, "middle", m);
    let middle = w.symbol("middle");
    // ^nil middle == thisContext: caller's sender is middle, whose sender
    // is the doit.
    let (_, r) = w.run_framed(0, vec![middle], vec![115, 208, 137, 198, 124]);
    assert_eq!(r, oop::TRUE);
    // A frame reads and writes its own temporaries through thisContext.
    let mut w = context_world();
    let undefined = w.undefined_object;
    // poke  | t | thisContext at: 1 put: 9. ^t
    let m = w.method(
        undefined,
        0,
        1,
        vec![int(1), int(9)],
        vec![137, 32, 33, 193, 135, 16, 124],
        0,
    );
    w.add_method(undefined, "poke", m);
    let poke = w.symbol("poke");
    let (_, r) = w.run_framed(0, vec![poke], vec![115, 208, 124]);
    assert_eq!(int_value(r), 9);
}

/// A small world whose SmallIntegers answer `build`: each level makes two
/// arrays of 100 fields, keeps one in a temporary and answers the sum of
/// the kept arrays' sizes down to 0.
fn array_building_world() -> (World, Oop) {
    // A small memory, so that collections run while frames (or contexts)
    // hold the only references to their arrays.
    let mut w = World::new(1 << 14);
    let size = w.method(oop::CLASS_ARRAY, 0, 0, vec![], vec![112, 124], 62);
    w.add_method(oop::CLASS_ARRAY, "size", size);
    let build = w.symbol("build");
    // build  | a | Array new: 100. a := Array new: 100.
    //        self = 0 ifTrue: [^a size]. ^(self - 1) build + a size
    let m = w.method(
        oop::CLASS_SMALL_INTEGER,
        0,
        1,
        vec![oop::CLASS_ARRAY, int(100), build],
        vec![
            32, 33, 205, 135, 32, 33, 205, 104, 112, 117, 182, 154, 16, 194, 124, 112, 118, 177,
            210, 16, 194, 176, 124,
        ],
        0,
    );
    w.add_method(oop::CLASS_SMALL_INTEGER, "build", m);
    (w, build)
}

#[test]
fn frames_keep_their_objects_through_garbage_collections() {
    for frames in [false, true] {
        let (w, build) = array_building_world();
        let (vm, r) = w.run_doit_with(
            0,
            vec![int(100), build],
            vec![32, 209, 124],
            10_000_000,
            |vm| {
                vm.set_stack_contexts(frames).unwrap();
            },
        );
        assert_eq!(int_value(r), 10100, "frames {frames}");
        assert_eq!(vm.stack_contexts(), frames);
    }
}

/// ^nil menuBar: aBoolean, where menuBar: is primitive 178 and answers -1
/// when it fails.
fn menu_bar_doit(on: Oop, setup: impl FnOnce(&mut Interpreter)) -> (Interpreter, Oop) {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 1, 1, vec![int(-1)], vec![32, 124], 178);
    w.add_method(undefined, "menuBar:", m);
    let selector = w.symbol("menuBar:");
    w.run_doit_with(
        0,
        vec![selector, on],
        vec![115, 33, 224, 124],
        1_000_000,
        setup,
    )
}

#[test]
fn menu_bar_only_where_the_host_has_one() {
    let (vm, r) = menu_bar_doit(oop::TRUE, |_| {});
    assert_eq!(int_value(r), -1, "fails without a menu bar");
    assert!(!vm.menu_bar());

    let (mut vm, r) = menu_bar_doit(oop::TRUE, |vm| vm.set_has_menu_bar(true));
    assert_eq!(r, oop::TRUE);
    assert!(vm.menu_bar());
    // No window semaphore registered: the choice is dropped, harmlessly.
    vm.post_menu_choice(st80_vm::MenuItem::Quit);

    let (vm, r) = menu_bar_doit(oop::FALSE, |vm| vm.set_has_menu_bar(true));
    assert_eq!(r, oop::TRUE);
    assert!(!vm.menu_bar());
}

#[test]
fn menu_events_read_as_kind_eight() {
    assert_eq!(
        st80_vm::WindowEvent::Menu {
            item: st80_vm::MenuItem::Save as i32
        }
        .words(),
        [8, 7, 0, 0]
    );
}

#[test]
fn confirm_fails_without_host_dialogs() {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 1, 1, vec![int(-1)], vec![32, 124], 179);
    w.add_method(undefined, "confirm:", m);
    let selector = w.symbol("confirm:");
    let question = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(b"Sure?".to_vec()))
        .unwrap();
    let (_, r) = w.run_doit(0, vec![selector, question], vec![115, 33, 224, 124]);
    assert_eq!(
        int_value(r),
        -1,
        "NoHost has no dialogs: the primitive fails"
    );
}

/// Sends `popUp:lines:heading:` (primitive 180, falling back to `^-1`) to
/// nil with the labels "one\rtwo\rthree", lines after item 1 and after the
/// last, and no heading, to `host`. Answers the result.
fn pop_up_with(host: Option<Box<dyn st80_vm::Host>>) -> i32 {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 3, 3, vec![int(-1)], vec![32, 124], 180);
    w.add_method(undefined, "popUp:lines:heading:", m);
    let selector = w.symbol("popUp:lines:heading:");
    let labels = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(b"one\rtwo\rthree".to_vec()))
        .unwrap();
    let lines = w
        .mem
        .allocate(oop::CLASS_ARRAY, Body::Pointers(vec![int(1), int(3)]))
        .unwrap();
    // ^nil popUp: labels lines: lines heading: nil
    let code = vec![115, 33, 34, 115, 131, 3 << 5, 124];
    let (_, r) = w.run_doit_with(0, vec![selector, labels, lines], code, 1_000_000, |vm| {
        if let Some(host) = host {
            vm.set_host(host);
        }
    });
    int_value(r)
}

#[test]
fn pop_up_menus_come_from_the_host() {
    use std::sync::{Arc, Mutex};
    type Shown = Arc<Mutex<Vec<(Vec<String>, Vec<usize>, Option<String>, Option<usize>)>>>;
    struct Menus(Shown, usize);
    impl st80_vm::Host for Menus {
        fn pop_up_menu(
            &mut self,
            items: &[String],
            lines: &[usize],
            heading: Option<&str>,
            checked: Option<usize>,
        ) -> Option<usize> {
            self.0.lock().unwrap().push((
                items.to_vec(),
                lines.to_vec(),
                heading.map(str::to_string),
                checked,
            ));
            Some(self.1)
        }
    }
    assert_eq!(pop_up_with(None), -1, "NoHost has no menus: fails");
    let shown = Shown::default();
    assert_eq!(pop_up_with(Some(Box::new(Menus(shown.clone(), 2)))), 2);
    assert_eq!(
        shown.lock().unwrap()[0],
        (
            vec!["one".to_string(), "two".to_string(), "three".to_string()],
            vec![1],
            None,
            None
        ),
        "items split at carriage returns; no line after the last item; \
         nothing checked without primitive 186"
    );
    assert_eq!(pop_up_with(Some(Box::new(Menus(shown.clone(), 0)))), 0);
    assert_eq!(
        pop_up_with(Some(Box::new(Menus(shown, 9)))),
        0,
        "a number past the last item reads as none"
    );
}

/// Sends `request:initialAnswer:` (primitive 181, falling back to `^nil`)
/// to nil with "Find:\rtext" and "abc", to `host`. Answers the result's
/// bytes, or `None` for nil.
fn request_with(host: Option<Box<dyn st80_vm::Host>>) -> Option<Vec<u8>> {
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let m = w.method(undefined, 2, 2, vec![], vec![115, 124], 181);
    w.add_method(undefined, "request:initialAnswer:", m);
    let selector = w.symbol("request:initialAnswer:");
    let prompt = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(b"Find:\rtext".to_vec()))
        .unwrap();
    let initial = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(b"abc".to_vec()))
        .unwrap();
    // ^nil request: prompt initialAnswer: initial
    let code = vec![115, 33, 34, 240, 124];
    let (vm, r) = w.run_doit_with(0, vec![selector, prompt, initial], code, 1_000_000, |vm| {
        if let Some(host) = host {
            vm.set_host(host);
        }
    });
    if r == oop::NIL {
        return None;
    }
    match &vm.mem.get(r).unwrap().body {
        Body::Bytes(b) => Some(b.clone()),
        _ => panic!("not a String"),
    }
}

#[test]
fn requests_come_from_the_host() {
    use std::sync::{Arc, Mutex};
    struct Asks(Arc<Mutex<Vec<(String, String)>>>, &'static str);
    impl st80_vm::Host for Asks {
        fn request(&mut self, prompt: &str, initial: &str, _: Option<u32>) -> Option<String> {
            self.0
                .lock()
                .unwrap()
                .push((prompt.to_string(), initial.to_string()));
            Some(self.1.to_string())
        }
    }
    assert_eq!(request_with(None), None, "NoHost has no dialogs: fails");
    let asked = Arc::new(Mutex::new(Vec::new()));
    assert_eq!(
        request_with(Some(Box::new(Asks(asked.clone(), "xyz")))),
        Some(b"xyz".to_vec())
    );
    assert_eq!(
        asked.lock().unwrap()[0],
        ("Find:\ntext".to_string(), "abc".to_string()),
        "carriage returns reach the host as line feeds"
    );
    assert_eq!(
        request_with(Some(Box::new(Asks(asked, "")))),
        Some(Vec::new()),
        "cancel answers an empty String"
    );
}

#[test]
fn questions_name_the_window_they_are_about() {
    use std::sync::{Arc, Mutex};
    struct Asks(Arc<Mutex<Vec<Option<u32>>>>);
    impl st80_vm::Host for Asks {
        fn confirm(&mut self, _: &str, window: Option<u32>) -> Option<bool> {
            self.0.lock().unwrap().push(window);
            Some(true)
        }
    }
    let asked = Arc::new(Mutex::new(Vec::new()));
    let mut w = World::new(1 << 20);
    let undefined = w.undefined_object;
    let about = w.method(undefined, 1, 1, vec![int(-1)], vec![32, 124], 182);
    w.add_method(undefined, "askAbout:", about);
    let confirm = w.method(undefined, 1, 1, vec![int(-1)], vec![32, 124], 179);
    w.add_method(undefined, "confirm:", confirm);
    let about_sel = w.symbol("askAbout:");
    let confirm_sel = w.symbol("confirm:");
    let question = w
        .mem
        .allocate(oop::CLASS_STRING, Body::Bytes(b"Close?".to_vec()))
        .unwrap();
    // nil askAbout: 2. nil confirm: q. ^nil confirm: q
    let code = vec![
        115, 119, 224, 135, // nil askAbout: 2 (bytecode 119 pushes 2), pop
        115, 34, 225, 135, // nil confirm: question, pop
        115, 34, 225, 124, // ^nil confirm: question
    ];
    let shown = asked.clone();
    let (_, r) = w.run_doit_with(
        0,
        vec![about_sel, confirm_sel, question],
        code,
        1_000_000,
        move |vm| vm.set_host(Box::new(Asks(shown))),
    );
    assert_eq!(r, oop::TRUE);
    assert_eq!(
        *asked.lock().unwrap(),
        vec![Some(2), None],
        "the first question is about window 2; the next one about none"
    );
}
