//! Boots the original Xerox Smalltalk-80 V2 image with BitBlt, a display
//! and input, headless. Set ST80_IMAGE_DIR to the folder holding
//! `VirtualImage`; otherwise these tests are skipped.

use st80_vm::{image, Interpreter, Memory, MouseButton};
use std::path::PathBuf;

fn boot() -> Option<Interpreter> {
    let dir = PathBuf::from(std::env::var_os("ST80_IMAGE_DIR")?);
    let mut mem = Memory::default();
    image::load(&std::fs::read(dir.join("VirtualImage")).ok()?, &mut mem).expect("image loads");
    let mut vm = Interpreter::from_image(mem).expect("interpreter starts");
    vm.run(Some(5_000_000)).expect("image boots");
    Some(vm)
}

fn step(vm: &mut Interpreter, bytecodes: u64) {
    vm.run(Some(bytecodes)).unwrap();
}

fn black_pixels(vm: &Interpreter, x: std::ops::Range<usize>, y: std::ops::Range<usize>) -> usize {
    let d = vm.display().expect("display");
    y.flat_map(|y| x.clone().map(move |x| (x, y)))
        .filter(|&(x, y)| d.pixel(x, y))
        .count()
}

#[test]
fn boots_to_a_640_by_480_desktop() {
    let Some(vm) = boot() else { return };
    let d = vm.display().expect("the image sets a display form");
    assert_eq!((d.width, d.height), (640, 480));
    // The System Workspace title tab at the top right is drawn.
    assert!(black_pixels(&vm, 263..380, 10..26) > 200);
    assert!(vm.cursor().is_some(), "the image sets a cursor");
}

/// Runs at least `min` bytecodes, then until the image is idle (waiting
/// for input with nothing to draw). Steps that wait for the image rather
/// than for a fixed number of bytecodes keep the session independent of
/// how fast the image draws.
fn settle(vm: &mut Interpreter, min: u64) {
    step(vm, min);
    for _ in 0..2_000 {
        if vm.is_idle() {
            break;
        }
        step(vm, 20_000);
    }
}

#[test]
fn print_it_shows_seven() {
    let Some(mut vm) = boot() else { return };
    let s = |vm: &mut Interpreter| settle(vm, 100_000);
    // Bring the System Browser forward and click into its code pane, below
    // the System Workspace.
    vm.mouse_moved(300, 470);
    s(&mut vm);
    vm.mouse_moved(300, 420);
    s(&mut vm);
    vm.mouse_button(MouseButton::Red, true);
    s(&mut vm);
    vm.mouse_button(MouseButton::Red, false);
    s(&mut vm);
    for c in b"3 + 4" {
        vm.type_char(*c);
        s(&mut vm);
    }
    // Where the answer will go, right of "3 + 4" and its caret, is white.
    assert_eq!(black_pixels(&vm, 136..146, 262..274), 0);
    // Select the text by dragging with the red button.
    vm.mouse_moved(97, 268);
    s(&mut vm);
    vm.mouse_button(MouseButton::Red, true);
    for x in [120, 140] {
        s(&mut vm);
        vm.mouse_moved(x, 268);
    }
    s(&mut vm);
    vm.mouse_button(MouseButton::Red, false);
    s(&mut vm);
    // Yellow-button menu, then "print it" (the second item after "do it").
    vm.mouse_button(MouseButton::Yellow, true);
    s(&mut vm);
    vm.mouse_moved(140, 275);
    s(&mut vm);
    vm.mouse_moved(140, 281);
    s(&mut vm);
    vm.mouse_button(MouseButton::Yellow, false);
    s(&mut vm);
    // The answer, 7, is inserted there and selected (white on black).
    assert!(black_pixels(&vm, 136..146, 262..274) > 50);
}

/// Runs until the image is idle, answering whether it got there within
/// `limit` bytecodes.
fn idles_within(vm: &mut Interpreter, limit: u64) -> bool {
    let start = vm.bytecodes_executed;
    while vm.bytecodes_executed - start < limit {
        step(vm, 10_000);
        if vm.is_idle() {
            return true;
        }
    }
    false
}

#[test]
fn mouse_movement_during_start_up_does_not_stall_input() {
    // The window reports the mouse as soon as it opens, before the image has
    // registered its input semaphore. Those words must not leave the input
    // queue ahead of the semaphore's signals: then the image never idles and
    // reads each key only when later input arrives.
    let Some(dir) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let mut mem = Memory::default();
    image::load(&std::fs::read(dir.join("VirtualImage")).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.mouse_moved(300, 470);
    assert!(
        idles_within(&mut vm, 20_000_000),
        "the image idles after start-up"
    );
    for &c in b"abc" {
        vm.type_char(c);
        assert!(
            idles_within(&mut vm, 5_000_000),
            "the image reads a key at once"
        );
    }
}
