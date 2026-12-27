//! Bitmap fonts (`smalltalk/HostFonts.st`, `smalltalk/HostBitmapFonts.st`)
//! with the original Xerox Smalltalk-80 V2 image: the image's text styles
//! take Smalltalk Mono, keep it after a snapshot, step through its sizes
//! with Bigger and Smaller, and Choose Font checks the family in use (a
//! test host records the pop-up menu). Set ST80_IMAGE_DIR to the folder
//! holding `VirtualImage` and `Smalltalk-80.sources`; otherwise these
//! tests are skipped.

use st80_vm::{image, Host, HostFiles, Interpreter, Memory};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

const SOURCES: [&str; 7] = [
    include_str!("../../../smalltalk/HostFiles.st"),
    include_str!("../../../smalltalk/HostVM.st"),
    include_str!("../../../smalltalk/HostScrolling.st"),
    include_str!("../../../smalltalk/HostWindows.st"),
    include_str!("../../../smalltalk/HostWindowing.st"),
    include_str!("../../../smalltalk/HostMenuBar.st"),
    include_str!("../../../smalltalk/HostFonts.st"),
];

/// Writes the text style's state to `fonts.txt`.
const REPORT: &[u8] = b"| f s n style |
style _ TextConstants at: #DefaultTextStyle.
n _ 0.
StrikeFont allInstancesDo: [:x | x minAscii = 0 ifTrue: [n _ n + 1]].
s _ WriteStream on: (String new: 200).
s nextPutAll: (style fontAt: 1) name; space; nextPutAll: (style fontAt: 2) name; space;
	print: (style fontAt: 2) emphasis; space; print: (style fontAt: 13) emphasis; space;
	print: style lineGrid; space; print: style baseline; space;
	print: ((style fontAt: 1) widthOf: $a); space; print: n; space;
	print: HostFonts isUsingHostFonts.
f _ FileStream fileNamed: 'fonts.txt'.
f nextPutAll: s contents; close!
";

/// The pop-up menus shown: their items and the item checked.
type Shown = Arc<Mutex<Vec<(Vec<String>, Option<usize>)>>>;

/// A host whose pop-up menus answer the next of `answers` (0 once they
/// run out), recording each menu in `shown`.
struct Menus {
    shown: Shown,
    answers: Arc<Mutex<Vec<usize>>>,
}

impl Host for Menus {
    fn pop_up_menu(
        &mut self,
        items: &[String],
        _lines: &[usize],
        _heading: Option<&str>,
        checked: Option<usize>,
    ) -> Option<usize> {
        self.shown.lock().unwrap().push((items.to_vec(), checked));
        let mut answers = self.answers.lock().unwrap();
        Some(if answers.is_empty() {
            0
        } else {
            answers.remove(0)
        })
    }
}

fn files_dir(tape: &Path, test: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("st80-xerox-fonts-{test}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::copy(
        tape.join("Smalltalk-80.sources"),
        dir.join("Smalltalk-80.sources"),
    )
    .unwrap();
    dir
}

fn start(image_file: &Path, files: &Path, menus: Option<Menus>) -> Interpreter {
    let mut mem = Memory::default();
    image::load(&std::fs::read(image_file).unwrap(), &mut mem).expect("image loads");
    let mut vm = Interpreter::from_image(mem).expect("interpreter starts");
    vm.set_files(HostFiles::new(files).unwrap());
    if let Some(m) = menus {
        vm.set_host(Box::new(m));
    }
    // One host point per Smalltalk pixel: 12 points are 12 pixels.
    vm.set_host_setting("HostSettings", "test");
    vm.set_host_setting("Scale", "1");
    vm
}

fn report(vm: &mut Interpreter, dir: &Path) -> String {
    let _ = std::fs::remove_file(dir.join("fonts.txt"));
    // Let a resumed image finish starting (SystemDictionary>>install) first.
    vm.run(Some(30_000_000)).unwrap();
    vm.file_in(REPORT).unwrap();
    vm.run(Some(60_000_000)).unwrap();
    String::from_utf8_lossy(&std::fs::read(dir.join("fonts.txt")).expect("report written"))
        .into_owned()
}

/// The bitmap family of `smalltalk/HostBitmapFonts.st` needs nothing from
/// the host, and its strikes stay in the snapshot.
#[test]
fn bitmap_fonts_need_no_host_and_stay_in_the_image() {
    let Some(tape) = std::env::var_os("ST80_IMAGE_DIR").map(PathBuf::from) else {
        return;
    };
    let dir = files_dir(&tape, "bitmap");
    let mut vm = start(&tape.join("VirtualImage"), &dir, None);
    for source in SOURCES {
        vm.file_in(source.as_bytes()).unwrap();
    }
    for family in [
        &include_bytes!("../../../smalltalk/HostBitmapSpleen.st")[..],
        include_bytes!("../../../smalltalk/HostBitmapCozette.st"),
        include_bytes!("../../../smalltalk/HostBitmapTamsyn.st"),
        include_bytes!("../../../smalltalk/HostBitmapGohuFont.st"),
        // Last: it chooses Smalltalk Mono.
        include_bytes!("../../../smalltalk/HostBitmapFonts.st"),
    ] {
        vm.file_in(family).unwrap();
        vm.run(Some(100_000_000)).unwrap();
    }
    vm.run(Some(600_000_000)).unwrap();
    // The file sets the text in Smalltalk Mono at 14 points, 14 pixels
    // here; the strike closest to 1.2 times that is 16 high, and the
    // image's 12-point fonts (16 pixels) take the 18.
    let used = report(&mut vm, &dir);
    assert!(
        used.starts_with("Smalltalk Mono16 Smalltalk Mono16b 0 4 "),
        "{used}"
    );
    assert!(used.ends_with(" true"), "{used}");

    vm.file_in(b"Smalltalk saveAs: 'bitmap' thenQuit: true!\n")
        .unwrap();
    vm.run(Some(200_000_000)).unwrap();
    let saved = dir.join("bitmap.im");
    assert!(saved.exists(), "snapshot written");
    let shown = Shown::default();
    let answers = Arc::new(Mutex::new(Vec::new()));
    let mut vm = start(
        &saved,
        &dir,
        Some(Menus {
            shown: shown.clone(),
            answers: answers.clone(),
        }),
    );
    let again = report(&mut vm, &dir);
    assert_eq!(again, used);

    // Bigger and Smaller go to the next strike that differs: 15 points
    // pick the 18-pixel one; twice down, 14 points (the 16 again) and
    // then 12 (the 14).
    vm.file_in(b"HostFonts bigger!\n").unwrap();
    let bigger = report(&mut vm, &dir);
    assert!(bigger.starts_with("Smalltalk Mono18 "), "{bigger}");
    vm.file_in(b"HostFonts smaller. HostFonts smaller!\n")
        .unwrap();
    let smaller = report(&mut vm, &dir);
    assert!(smaller.starts_with("Smalltalk Mono14 "), "{smaller}");

    // Choose Font: the families sorted, then the image's own fonts; the
    // one in use is checked, and choosing the image's own fonts checks
    // those next time.
    answers.lock().unwrap().push(6);
    vm.file_in(b"HostFonts chooseFont. HostFonts chooseFont!\n")
        .unwrap();
    let own = report(&mut vm, &dir);
    assert!(own.starts_with("Sans-Serif10 "), "{own}");
    let items: Vec<String> = [
        "Cozette",
        "GohuFont",
        "Smalltalk Mono",
        "Spleen",
        "Tamsyn",
        "Smalltalk-80 fonts",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    assert_eq!(
        *shown.lock().unwrap(),
        vec![(items.clone(), Some(3)), (items, Some(6))]
    );
    // Spleen at 14 points takes its 16-pixel strike.
    vm.file_in(b"HostFonts family: 'Spleen' points: 14!\n")
        .unwrap();
    let spleen = report(&mut vm, &dir);
    assert!(spleen.starts_with("Spleen16 Spleen16 1 "), "{spleen}");
    std::fs::remove_dir_all(dir).unwrap();
}
