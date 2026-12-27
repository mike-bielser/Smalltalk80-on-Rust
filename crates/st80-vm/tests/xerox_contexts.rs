//! Unusual returns and context introspection with method frames on the
//! Xerox Smalltalk-80 V2 image (`data/contexts.st`): walking the sender
//! chain from deep in frames, a non-local return out of frames,
//! `cannotReturn:`, storing into a sender's temporaries, `swapSender:`, a
//! frame reading its own fields with `instVarAt:`, and reading another
//! process's stack. The results must be the same with frames on as with
//! them off. Debug builds also check every frame the VM turns into a heap
//! context against the frame's data. Set ST80_IMAGE_DIR to the folder
//! holding `VirtualImage` and `Smalltalk-80.sources`; otherwise the test is
//! skipped.

use st80_vm::{image, HostFiles, Interpreter, Memory};
use std::path::{Path, PathBuf};

const HOST_FILES: &str = include_str!("../../../smalltalk/HostFiles.st");
const CONTEXTS: &str = include_str!("data/contexts.st");

fn run_contexts(tape: &Path, frames: bool) -> String {
    let dir = std::env::temp_dir().join(format!("st80-ctx-{frames}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        tape.join("Smalltalk-80.sources"),
        dir.join("Smalltalk-80.sources"),
    )
    .unwrap();
    let mut mem = Memory::default();
    image::load(&std::fs::read(tape.join("VirtualImage")).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.set_files(HostFiles::new(&dir).unwrap());
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.set_stack_contexts(frames).unwrap();
    vm.file_in(CONTEXTS.as_bytes()).unwrap();
    let mut text = String::new();
    for _ in 0..30 {
        vm.run(Some(10_000_000)).unwrap();
        text = std::fs::read(dir.join("ctx.txt"))
            .map(|b| String::from_utf8_lossy(&b).replace('\r', "\n"))
            .unwrap_or_default();
        if text.ends_with("END") {
            break;
        }
    }
    assert_eq!(vm.stack_contexts(), frames);
    std::fs::remove_dir_all(dir).unwrap();
    text
}

#[test]
fn contexts_look_the_same_with_method_frames() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let off = run_contexts(&tape, false);
    if std::env::var_os("ST80_SHOW").is_some() {
        println!("{off}");
    }
    assert!(off.ends_with("END"), "the script did not finish:\n{off}");
    for line in [
        "walk 21\nwalk: 31 4 CtxTest 0 ",
        "nlr 1000 (inBlock )",
        "cannotReturn (5 BlockContext )",
        "store 0 1 2 77 4 5",
        "swapSender skipped (beforeSkip skipped )",
        "fields true true 3 4 true",
        "other\ndown:wait: 19 4 CtxTest 0 ",
        "other done 728",
    ] {
        assert!(off.contains(line), "missing {line:?} in:\n{off}");
    }
    let on = run_contexts(&tape, true);
    assert_eq!(off, on, "the results differ with method frames");
}
