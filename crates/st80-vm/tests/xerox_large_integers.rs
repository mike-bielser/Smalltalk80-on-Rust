//! The LargePositiveInteger primitives (21-37) on the Xerox image:
//! arithmetic, comparisons and bit operations (and SmallInteger arithmetic
//! that overflows) over a table of small and
//! large, positive and negative integers must print the same results as
//! the image's own Smalltalk code. Set ST80_IMAGE_DIR to the folder holding
//! `VirtualImage` and `Smalltalk-80.sources`; otherwise the test is
//! skipped. With the `stats` feature it also checks that the primitives ran.

use st80_vm::{image, HostFiles, Interpreter, Memory};
use std::path::{Path, PathBuf};

const HOST_FILES: &str = include_str!("../../../smalltalk/HostFiles.st");
const CALCULATIONS: &str = include_str!("data/large_integers.st");

/// Runs the calculations and answers what they wrote, and the VM.
fn calculate(tape: &Path, primitives: bool, frames: bool) -> (String, Interpreter) {
    let tag = format!("{primitives}-{frames}");
    let dir = std::env::temp_dir().join(format!("st80-largeint-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    // HostFiles.st sets up the file system only next to the sources file.
    std::fs::copy(
        tape.join("Smalltalk-80.sources"),
        dir.join("Smalltalk-80.sources"),
    )
    .unwrap();
    let mut mem = Memory::default();
    image::load(&std::fs::read(tape.join("VirtualImage")).unwrap(), &mut mem).unwrap();
    let mut vm = Interpreter::from_image(mem).unwrap();
    vm.set_files(HostFiles::new(&dir).unwrap());
    vm.set_large_integer_primitives(primitives);
    vm.set_stack_contexts(frames).unwrap();
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.file_in(CALCULATIONS.as_bytes()).unwrap();
    let out = dir.join("ints.txt");
    let mut text = String::new();
    for _ in 0..40 {
        vm.run(Some(20_000_000)).unwrap();
        text = std::fs::read_to_string(&out).unwrap_or_default();
        if text.ends_with("END") {
            break;
        }
    }
    std::fs::remove_dir_all(dir).unwrap();
    (text, vm)
}

#[test]
fn large_integer_primitives_answer_like_the_smalltalk_code() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let (smalltalk, _off) = calculate(&tape, false, false);
    let (primitives, _on) = calculate(&tape, true, false);
    assert!(
        smalltalk.ends_with("END"),
        "the calculations did not finish"
    );
    assert!(smalltalk.contains("788657867364790503552363213932185062295135977687173263294742533244359449963403342920304284011984623904177212138919638830257642790242637105061926624952829931113462857270763317237396988943922445621451664240254033291864131227428294853277524242407573903240321257405579568660226031904170324062351700858796178922222789623703897374720000000000000000000000000000000000000000000000000"));
    assert!(smalltalk == primitives, "the results differ");
    let (framed, _) = calculate(&tape, false, true);
    assert!(smalltalk == framed, "the results differ with method frames");
    #[cfg(feature = "stats")]
    {
        let calls: u64 = (21..=37).map(|i| _on.stats.primitive_calls[i]).sum();
        let failures: u64 = (21..=37).map(|i| _on.stats.primitive_failures[i]).sum();
        assert!(calls > 1000, "only {calls} calls");
        assert!(failures < calls / 2, "{failures} of {calls} calls failed");
    }
}
