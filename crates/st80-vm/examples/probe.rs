//! Runs an image in chunks and prints memory statistics.
use st80_vm::{image, Interpreter, Memory};
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut mem = Memory::default();
    image::load(&std::fs::read(&args[1]).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    let chunk: u64 = args[2].parse().unwrap();
    let chunks: u64 = args[3].parse().unwrap();
    for _ in 0..chunks {
        let t = std::time::Instant::now();
        let r = vm.run(Some(chunk));
        println!(
            "{:>10} bc  oops free {:>6}  words used {:>8}  {:?}  {:?}",
            vm.bytecodes_executed,
            vm.mem.oops_free(),
            vm.mem.words_used(),
            t.elapsed(),
            r
        );
        if !matches!(r, Ok(st80_vm::Stop::BudgetExhausted)) {
            break;
        }
    }
}
