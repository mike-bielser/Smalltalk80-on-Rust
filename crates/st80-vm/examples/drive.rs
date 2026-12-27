//! Drives an image headless with a script of input events, for checking the
//! input path without a window. Commands (one per argument):
//!   run:N  move:X,Y  down:red|yellow|blue  up:red|yellow|blue  type:TEXT
//!   ctrl:down|up  dump:FILE.pbm
use st80_vm::{image, io, Interpreter, Memory, MouseButton};
fn dump(vm: &Interpreter, file: &str) {
    let d = vm.display().expect("display");
    let mut out = format!("P1\n{} {}\n", d.width, d.height).into_bytes();
    for y in 0..d.height {
        for x in 0..d.width {
            out.push(if d.pixel(x, y) { b'1' } else { b'0' });
        }
        out.push(b'\n');
    }
    std::fs::write(file, out).unwrap();
}
fn button(s: &str) -> MouseButton {
    match s {
        "red" => MouseButton::Red,
        "yellow" => MouseButton::Yellow,
        _ => MouseButton::Blue,
    }
}
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mut mem = Memory::default();
    image::load(&std::fs::read(&args[1]).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    for cmd in &args[2..] {
        let (op, arg) = cmd.split_once(':').unwrap();
        match op {
            "run" => {
                vm.run(Some(arg.parse().unwrap())).unwrap();
            }
            "move" => {
                let (x, y) = arg.split_once(',').unwrap();
                vm.mouse_moved(x.parse().unwrap(), y.parse().unwrap());
            }
            "down" => vm.mouse_button(button(arg), true),
            "up" => vm.mouse_button(button(arg), false),
            "type" => {
                for b in arg.bytes() {
                    vm.type_char(b);
                    vm.run(Some(200_000)).unwrap();
                }
            }
            "ctrl" => vm.key_code(io::KEY_CONTROL, arg == "down"),
            "dump" => dump(&vm, arg),
            _ => panic!("bad command {cmd}"),
        }
    }
}
