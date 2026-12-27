//! Runs the original Xerox Smalltalk-80 V2 image and compares execution with
//! the reference traces from the same tape. The image is not part of the
//! repository; set ST80_IMAGE_DIR to the folder holding `VirtualImage`,
//! `trace2` and `trace3`, otherwise these tests are skipped.

use st80_vm::memory::Body;
use st80_vm::{image, Interpreter, Memory};
use std::path::PathBuf;

fn setup() -> Option<(PathBuf, Interpreter)> {
    let dir = PathBuf::from(std::env::var_os("ST80_IMAGE_DIR")?);
    let mut mem = Memory::default();
    image::load(&std::fs::read(dir.join("VirtualImage")).ok()?, &mut mem).expect("image loads");
    let mut vm = Interpreter::from_image(mem).expect("interpreter starts");
    vm.xerox_trace_compat = true;
    // The traces come from an interpreter without the optional primitives,
    // so it sent messages where these answer at once.
    vm.set_large_integer_primitives(false);
    vm.set_text_primitives(false);
    Some((dir, vm))
}

#[test]
fn bytecodes_match_trace2() {
    let Some((dir, mut vm)) = setup() else { return };
    let trace = std::fs::read_to_string(dir.join("trace2")).unwrap();
    let expected: Vec<u8> = trace
        .lines()
        .filter_map(|l| {
            l.strip_prefix("Bytecode <")?
                .split('>')
                .next()?
                .parse()
                .ok()
        })
        .collect();
    vm.trace = Some(Vec::new());
    vm.run(Some(expected.len() as u64)).unwrap();
    assert_eq!(vm.trace.unwrap(), expected);
}

#[test]
fn sends_match_trace3() {
    let Some((dir, mut vm)) = setup() else { return };
    let trace = std::fs::read_to_string(dir.join("trace3")).unwrap();
    let expected: Vec<(u64, String)> = trace
        .lines()
        .filter_map(|l| {
            let (n, rest) = l.trim_start().strip_prefix("[cycle=")?.split_once(']')?;
            Some((n.parse().ok()?, rest.split_whitespace().nth(1)?.to_string()))
        })
        .collect();
    vm.send_trace = Some(Vec::new());
    vm.run(Some(expected.last().unwrap().0)).unwrap();
    // The Xerox trace does not list super sends.
    let got: Vec<(u64, String)> = vm
        .send_trace
        .take()
        .unwrap()
        .into_iter()
        .filter(|e| !e.2)
        .map(|(c, s, _)| match vm.mem.get(s).map(|o| &o.body) {
            Ok(Body::Bytes(b)) => (c, String::from_utf8_lossy(b).into_owned()),
            _ => (c, format!("{s:#x}")),
        })
        .collect();
    assert_eq!(got, expected);
}
