//! Processes with method frames on the Xerox Smalltalk-80 V2 image:
//! semaphores, the timer, `Processor yield`, `terminate`, `suspend` and
//! `resume` deep in frames (`data/processes.st`), and a snapshot taken deep
//! in frames, must give the same results with frames on as with them off.
//! Set ST80_IMAGE_DIR to the folder holding `VirtualImage` and
//! `Smalltalk-80.sources`; otherwise these tests are skipped.
//! ST80_PROCESS_IMAGE names another image to run the same workload on
//! instead of `VirtualImage` (such as a saved snapshot).

use st80_vm::{image, HostFiles, Interpreter, Memory};
use std::path::{Path, PathBuf};

const HOST_FILES: &str = include_str!("../../../smalltalk/HostFiles.st");
const HOST_VM: &str = include_str!("../../../smalltalk/HostVM.st");
const PROCESSES: &str = include_str!("data/processes.st");

/// The results `data/processes.st` writes.
const EXPECTED: &str = "pingpong 820 1830 1212121212121212121212121212121212121212
preempt 46368 10
yield 377 233 13
terminate nil nil 0
self-terminate nil bottom
suspend nil nil 610
END";

/// A fresh directory holding a copy of the sources file.
fn files_dir(tape: &Path, tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("st80-procs-{tag}-{}", std::process::id()));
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
    std::fs::read(path)
        .map(|b| String::from_utf8_lossy(&b).replace('\r', "\n"))
        .unwrap_or_default()
}

/// Runs until `file` in `dir` ends with END, for at most `budget` million
/// bytecodes, and answers its text.
fn run_until_end(vm: &mut Interpreter, dir: &Path, file: &str, budget: u32) -> String {
    let mut text = String::new();
    for _ in 0..budget / 10 {
        vm.run(Some(10_000_000)).unwrap();
        text = read_text(&dir.join(file));
        if text.ends_with("END") {
            break;
        }
    }
    text
}

fn run_processes(tape: &Path, frames: bool) -> String {
    let dir = files_dir(tape, &format!("run-{frames}"));
    let image_file = std::env::var_os("ST80_PROCESS_IMAGE")
        .map(PathBuf::from)
        .unwrap_or_else(|| tape.join("VirtualImage"));
    let mut vm = start(&image_file, &dir);
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.set_stack_contexts(frames).unwrap();
    vm.file_in(PROCESSES.as_bytes()).unwrap();
    let text = run_until_end(&mut vm, &dir, "procs.txt", 600);
    // A resumed snapshot may turn frames on or off from its own settings.
    if std::env::var_os("ST80_PROCESS_IMAGE").is_none() {
        assert_eq!(vm.stack_contexts(), frames);
    }
    std::fs::remove_dir_all(dir).unwrap();
    text.trim_end_matches('\n').to_string()
}

#[test]
fn processes_behave_the_same_with_method_frames() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    assert_eq!(run_processes(&tape, false), EXPECTED, "frames off");
    assert_eq!(run_processes(&tape, true), EXPECTED, "frames on");
}

#[test]
fn a_snapshot_taken_deep_in_frames_resumes_there() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let dir = files_dir(&tape, "snapshot");
    let mut vm = start(&tape.join("VirtualImage"), &dir);
    vm.file_in(HOST_FILES.as_bytes()).unwrap();
    vm.file_in(HOST_VM.as_bytes()).unwrap();
    vm.file_in(PROCESSES.as_bytes()).unwrap();
    // Another process waits deep in frames while the snapshot is taken 30
    // sends deep in the file-in's own process; both carry on afterwards.
    vm.file_in(
        b"HostVM stackContexts: true!
Smalltalk at: #ProcSem put: Semaphore new!
Smalltalk at: #ProcTester put: (ProcTest new log: OrderedCollection new)!
[Smalltalk at: #ProcWaiter put: (ProcTester down: 45 wait: ProcSem signal: Semaphore new times: 1 tag: 7)] fork!
| f r |
r _ ProcTester down: 30 thenSnapshot: true.
f _ FileStream fileNamed: 'snap.txt'.
f print: r; nextPutAll: ' END'.
f close!
",
    )
    .unwrap();
    let text = run_until_end(&mut vm, &dir, "snap.txt", 300);
    assert_eq!(text, "465 END", "the running image carries on");
    assert!(dir.join("snapshot.im").exists());
    std::fs::remove_file(dir.join("snap.txt")).unwrap();

    // The resumed image returns out of the 30 frames, and the waiting
    // process finishes once signalled.
    let mut vm = start(&dir.join("snapshot.im"), &dir);
    let text = run_until_end(&mut vm, &dir, "snap.txt", 300);
    assert_eq!(text, "465 END", "the resumed image returns from the frames");
    assert!(vm.stack_contexts(), "the resumed image turned frames on");
    vm.file_in(
        b"| f |
ProcSem signal.
(Delay forMilliseconds: 5) wait.
f _ FileStream fileNamed: 'waiter.txt'.
f print: (Smalltalk at: #ProcWaiter); space; nextPutAll: ProcTester logString; nextPutAll: ' END'.
f close!
",
    )
    .unwrap();
    let text = run_until_end(&mut vm, &dir, "waiter.txt", 300);
    assert_eq!(text, "1035 7 END", "the waiting process finishes");
    std::fs::remove_dir_all(dir).unwrap();
}
