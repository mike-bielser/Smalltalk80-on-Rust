//! Generational GC and method frames on the Xerox image: the same session
//! with them on and off must draw the same display. Set ST80_IMAGE_DIR to
//! the folder holding `VirtualImage`; otherwise the test is skipped.

use st80_vm::{image, Interpreter, Memory, MouseButton};
use std::path::{Path, PathBuf};

/// Boots the image, types `3 + 4` into the System Browser's code pane,
/// selects it and chooses "print it" (as `xerox_display.rs` does), and
/// answers the display bits.
fn print_it_session(dir: &Path, generational: bool, frames: bool) -> Vec<u16> {
    let mut mem = Memory::default();
    image::load(&std::fs::read(dir.join("VirtualImage")).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.set_generational_gc(generational);
    vm.set_stack_contexts(frames).unwrap();
    let step = |vm: &mut Interpreter, n: u64| {
        vm.run(Some(n)).unwrap();
    };
    step(&mut vm, 5_000_000);
    vm.mouse_moved(300, 470);
    step(&mut vm, 2_000_000);
    vm.mouse_moved(450, 330);
    step(&mut vm, 3_000_000);
    vm.mouse_button(MouseButton::Red, true);
    step(&mut vm, 500_000);
    vm.mouse_button(MouseButton::Red, false);
    step(&mut vm, 2_000_000);
    for c in b"3 + 4" {
        vm.type_char(*c);
        step(&mut vm, 200_000);
    }
    step(&mut vm, 2_000_000);
    vm.mouse_moved(97, 268);
    step(&mut vm, 500_000);
    vm.mouse_button(MouseButton::Red, true);
    for x in [120, 140] {
        step(&mut vm, 500_000);
        vm.mouse_moved(x, 268);
    }
    step(&mut vm, 500_000);
    vm.mouse_button(MouseButton::Red, false);
    step(&mut vm, 1_000_000);
    vm.mouse_button(MouseButton::Yellow, true);
    step(&mut vm, 3_000_000);
    vm.mouse_moved(140, 275);
    step(&mut vm, 500_000);
    vm.mouse_moved(140, 281);
    step(&mut vm, 1_000_000);
    vm.mouse_button(MouseButton::Yellow, false);
    step(&mut vm, 20_000_000);
    assert_eq!(vm.generational_gc(), generational);
    assert_eq!(vm.stack_contexts(), frames);
    vm.display().expect("display").bits.to_vec()
}

#[test]
fn generational_gc_draws_the_same_display() {
    let Some(dir) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let off = print_it_session(&dir, false, false);
    let young = print_it_session(&dir, true, false);
    assert!(off == young, "the displays differ with generational GC");
}

#[test]
fn method_frames_draw_the_same_display() {
    let Some(dir) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let off = print_it_session(&dir, false, false);
    let frames = print_it_session(&dir, false, true);
    assert!(off == frames, "the displays differ with method frames");
    let both = print_it_session(&dir, true, true);
    assert!(
        off == both,
        "the displays differ with method frames and generational GC"
    );
}
