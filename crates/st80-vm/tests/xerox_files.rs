//! Host files and snapshots with the original Xerox Smalltalk-80 V2 image.
//! Set ST80_IMAGE_DIR to the folder holding `VirtualImage` and
//! `Smalltalk-80.sources`; otherwise these tests are skipped.

use st80_vm::{image, HostFiles, Interpreter, Memory};
use std::path::{Path, PathBuf};

const HOST_FILES: &str = include_str!("../../../smalltalk/HostFiles.st");
const HOST_VM: &str = include_str!("../../../smalltalk/HostVM.st");

/// A fresh directory holding a copy of the sources file.
fn files_dir(tape: &Path, tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("st80-xerox-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        tape.join("Smalltalk-80.sources"),
        dir.join("Smalltalk-80.sources"),
    )
    .unwrap();
    dir
}

fn start(image_file: &Path, files: &Path) -> Interpreter {
    let mut mem = Memory::default();
    image::load(&std::fs::read(image_file).unwrap(), &mut mem).expect("image loads");
    let mut vm = Interpreter::from_image(mem).expect("interpreter starts");
    vm.set_files(HostFiles::new(files).unwrap());
    vm
}

fn read_text(path: &Path) -> String {
    String::from_utf8_lossy(&std::fs::read(path).unwrap()).replace('\r', "\n")
}

#[test]
fn reads_sources_writes_files_and_resumes_a_snapshot() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let dir = files_dir(&tape, "snap");
    let mut vm = start(&tape.join("VirtualImage"), &dir);
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.file_in(
        b"| f |
f _ FileStream fileNamed: 'out.txt'.
f nextPutAll: (Object sourceCodeAt: #printString).
f cr; nextPutAll: (Disk filesMatching: '*.sources') printString.
f close!
Smalltalk snapshot!
",
    )
    .unwrap();
    vm.run(Some(120_000_000)).unwrap();

    // The method's source, comment included, came from Smalltalk-80.sources.
    let out = read_text(&dir.join("out.txt"));
    assert!(
        out.contains("\"Answer a String whose characters are a description of the receiver.\""),
        "{out}"
    );
    assert!(out.contains("('Smalltalk-80.sources' )"), "{out}");
    // The changes file was created and logs the snapshot.
    assert!(read_text(&dir.join("Smalltalk-80.changes")).contains("----SNAPSHOT----"));

    // The snapshot resumes: it redraws its full-size desktop and can read
    // sources again.
    let mut vm = start(&dir.join("snapshot.im"), &dir);
    vm.file_in(
        b"| f |
f _ FileStream fileNamed: 'out2.txt'.
f nextPutAll: (Integer sourceCodeAt: #factorial).
f close!
",
    )
    .unwrap();
    vm.run(Some(60_000_000)).unwrap();
    let d = vm.display().expect("the resumed image sets a display form");
    assert_eq!((d.width, d.height), (640, 480));
    assert!(read_text(&dir.join("out2.txt")).contains("\"Answer the factorial of the receiver."));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn file_names_cannot_leave_the_directory() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let dir = files_dir(&tape, "names");
    let mut vm = start(&tape.join("VirtualImage"), &dir);
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    // The VM refuses a name with a path in it. The image's own check
    // (HostFileDirectory>>checkName:fixErrors:) refuses it before that,
    // with an error notifier, which suspends the file-in, so it goes last.
    vm.file_in(
        b"(Disk primCreate: '../escape') isNil
	ifTrue: [(FileStream fileNamed: 'refused') nextPutAll: 'yes'; close]!
(FileStream fileNamed: '../escape2') nextPutAll: 'x'; close!
(FileStream fileNamed: 'not-reached') close!
",
    )
    .unwrap();
    vm.run(Some(60_000_000)).unwrap();
    assert_eq!(read_text(&dir.join("refused")), "yes");
    let parent = dir.parent().unwrap();
    assert!(!parent.join("escape").exists() && !parent.join("escape2").exists());
    assert!(!dir.join("escape2").exists() && !dir.join("not-reached").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn vm_settings_survive_a_snapshot() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let dir = files_dir(&tape, "settings");
    let mut vm = start(&tape.join("VirtualImage"), &dir);
    assert!(!vm.generational_gc(), "off until the image turns it on");
    assert!(!vm.stack_contexts(), "off until the image turns it on");
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.file_in(HOST_VM.as_bytes()).unwrap();
    vm.file_in(b"Smalltalk snapshot!\n").unwrap();
    vm.run(Some(120_000_000)).unwrap();
    assert!(vm.generational_gc(), "HostVM.st turns it on");
    assert!(vm.stack_contexts(), "HostVM.st turns it on");

    // A fresh VM starts with generational GC off; the resumed image turns
    // it on again from SystemDictionary>>install, and keeps working.
    let mut vm = start(&dir.join("snapshot.im"), &dir);
    assert!(!vm.generational_gc());
    assert!(!vm.stack_contexts());
    vm.run(Some(5_000_000)).unwrap();
    assert!(vm.generational_gc(), "the resumed image turned it on");
    assert!(vm.stack_contexts(), "the resumed image turned it on");
    vm.file_in(
        b"| f |
f _ FileStream fileNamed: 'out3.txt'.
f nextPutAll: (Integer sourceCodeAt: #factorial).
f close!
HostVM generationalGC: false!
",
    )
    .unwrap();
    vm.run(Some(30_000_000)).unwrap();
    // The image still works with generational GC on, and can turn it off.
    assert!(read_text(&dir.join("out3.txt")).contains("\"Answer the factorial of the receiver."));
    assert!(!vm.generational_gc(), "the image turned it off again");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn method_frames_survive_a_snapshot() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let dir = files_dir(&tape, "frames");
    let mut vm = start(&tape.join("VirtualImage"), &dir);
    assert!(!vm.stack_contexts(), "off until the image turns it on");
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.file_in(HOST_VM.as_bytes()).unwrap();
    vm.file_in(b"HostVM stackContexts: true!\nSmalltalk snapshot!\n")
        .unwrap();
    vm.run(Some(120_000_000)).unwrap();
    assert!(vm.stack_contexts(), "the image turned it on");

    // The snapshot was taken with frames running; the resumed image turns
    // stack contexts on again, works, and can turn them off.
    let mut vm = start(&dir.join("snapshot.im"), &dir);
    assert!(!vm.stack_contexts());
    vm.run(Some(5_000_000)).unwrap();
    assert!(vm.stack_contexts(), "the resumed image turned it on");
    vm.file_in(
        b"| f |
f _ FileStream fileNamed: 'out4.txt'.
f nextPutAll: (Integer sourceCodeAt: #factorial).
f close!
HostVM stackContexts: false!
",
    )
    .unwrap();
    vm.run(Some(30_000_000)).unwrap();
    assert!(read_text(&dir.join("out4.txt")).contains("\"Answer the factorial of the receiver."));
    assert!(!vm.stack_contexts(), "the image turned it off again");
    std::fs::remove_dir_all(dir).unwrap();
}
