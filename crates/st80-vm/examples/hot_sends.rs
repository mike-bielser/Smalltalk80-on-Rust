//! Runs an image for N bytecodes, then prints the most frequent selectors
//! sent during the next M bytecodes.
use st80_vm::memory::Body;
use st80_vm::{image, Interpreter, Memory};
use std::collections::HashMap;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut mem = Memory::default();
    image::load(&std::fs::read(&args[1]).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    println!("{:?}", vm.run(Some(args[2].parse().unwrap())));
    vm.send_trace = Some(Vec::new());
    println!("{:?}", vm.run(Some(args[3].parse().unwrap())));
    let mut counts: HashMap<String, usize> = HashMap::new();
    for &(_, s, _) in vm.send_trace.as_ref().unwrap() {
        let name = match vm.mem.get(s).map(|o| &o.body) {
            Ok(Body::Bytes(b)) => String::from_utf8_lossy(b).into_owned(),
            _ => format!("{s:#x}"),
        };
        *counts.entry(name).or_default() += 1;
    }
    let mut v: Vec<_> = counts.into_iter().collect();
    v.sort_by_key(|e| std::cmp::Reverse(e.1));
    for (n, c) in v.iter().take(25) {
        println!("{c:>8} {n}");
    }
}
