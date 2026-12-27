//! Prints the first occurrences (bytecode count) of selected selectors.
//! usage: first_sends IMAGE BYTECODES SELECTOR...
use st80_vm::memory::Body;
use st80_vm::{image, Interpreter, Memory};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut mem = Memory::default();
    image::load(&std::fs::read(&args[1]).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.send_trace = Some(Vec::new());
    println!("{:?}", vm.run(Some(args[2].parse().unwrap())));
    let wanted = &args[3..];
    let mut shown = 0;
    for &(c, s, _) in vm.send_trace.as_ref().unwrap() {
        if let Ok(Body::Bytes(b)) = vm.mem.get(s).map(|o| &o.body) {
            let n = String::from_utf8_lossy(b);
            if wanted.iter().any(|w| *w == n) {
                println!("{c:>10} {n}");
                shown += 1;
                if shown > 30 {
                    break;
                }
            }
        }
    }
}
