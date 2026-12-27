//! Checks generational garbage collection on the Xerox image: every young
//! collection of a short session is compared with a full trace, which must
//! find no young object that the young collection missed (each would be a
//! hole in the write barrier). Needs the `stats` feature and ST80_IMAGE_DIR:
//!
//!     ST80_IMAGE_DIR=/path/to/tape cargo test --release --features stats --test xerox_young_gc
#![cfg(feature = "stats")]

use st80_vm::{image, Interpreter, Memory, MouseButton};
use std::path::PathBuf;

#[test]
fn young_collections_miss_nothing() {
    for frames in [false, true] {
        let Some(vm) = check_session(frames) else {
            return;
        };
        let s = &vm.stats;
        assert!(s.young_gcs > 5, "only {} young GCs", s.young_gcs);
        assert_eq!(s.young_checks, s.young_gcs);
        assert_eq!(s.young_check_misses, 0, "frames {frames}");
    }
}

/// Runs a short session with generational GC on and every young collection
/// checked, with method frames on or off.
fn check_session(frames: bool) -> Option<Interpreter> {
    let dir = PathBuf::from(std::env::var_os("ST80_IMAGE_DIR")?);
    let mut mem = Memory::default();
    image::load(&std::fs::read(dir.join("VirtualImage")).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.set_generational_gc(true);
    vm.set_stack_contexts(frames).unwrap();
    vm.stats.check_young_every = 1;
    vm.run(Some(5_000_000)).unwrap();
    // Some interaction: bring the browser forward, click, type.
    vm.mouse_moved(300, 470);
    vm.run(Some(2_000_000)).unwrap();
    vm.mouse_moved(450, 330);
    vm.run(Some(2_000_000)).unwrap();
    vm.mouse_button(MouseButton::Red, true);
    vm.run(Some(300_000)).unwrap();
    vm.mouse_button(MouseButton::Red, false);
    vm.run(Some(1_000_000)).unwrap();
    for c in b"3 + 4" {
        vm.type_char(*c);
        vm.run(Some(200_000)).unwrap();
    }
    Some(vm)
}
