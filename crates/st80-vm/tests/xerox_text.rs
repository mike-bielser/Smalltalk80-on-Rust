//! The text and line primitives (103-105, and the paint rule of copyBits)
//! on the Xerox image: drawing paragraphs, replacing string ranges and
//! drawing lines with a Pen must give the same pixels as the image's own
//! Smalltalk code. Set ST80_IMAGE_DIR to the folder holding
//! `VirtualImage`; otherwise the test is skipped. With the `stats` feature
//! it also checks that the primitives ran and never failed.

use st80_vm::{image, Interpreter, Memory};
use std::path::{Path, PathBuf};

/// The drawing, filed in: two paragraphs (one wrapped narrowly, clipped
/// and drawn with rule reverse), overlapping and mixed replaceFrom:,
/// and a Pen drawing lines with rule paint.
const DRAWING: &str = include_str!("data/text_drawing.st");

fn draw(dir: &Path, primitives: bool, frames: bool) -> Interpreter {
    let mut mem = Memory::default();
    image::load(&std::fs::read(dir.join("VirtualImage")).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.set_text_primitives(primitives);
    vm.set_stack_contexts(frames).unwrap();
    vm.run(Some(5_000_000)).unwrap();
    vm.file_in(DRAWING.as_bytes()).unwrap();
    vm.run(Some(60_000_000)).unwrap();
    vm
}

#[test]
fn text_primitives_draw_like_the_smalltalk_code() {
    let Some(dir) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let smalltalk = draw(&dir, false, false);
    let primitives = draw(&dir, true, false);
    let bits = |vm: &Interpreter| vm.display().expect("display").bits.to_vec();
    assert!(bits(&smalltalk) == bits(&primitives), "the displays differ");
    // And with method frames, with and without the primitives.
    assert!(bits(&smalltalk) == bits(&draw(&dir, false, true)));
    assert!(bits(&smalltalk) == bits(&draw(&dir, true, true)));
    #[cfg(feature = "stats")]
    for i in 103..=105 {
        assert_eq!(
            smalltalk.stats.primitive_failures[i],
            smalltalk.stats.primitive_calls[i]
        );
        assert!(
            primitives.stats.primitive_calls[i] > 0,
            "primitive {i} never ran"
        );
        assert_eq!(
            primitives.stats.primitive_failures[i], 0,
            "primitive {i} failed"
        );
    }
}
