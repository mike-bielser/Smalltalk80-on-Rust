//! Command-line runner: loads a Smalltalk-80 image and runs it in a window,
//! or headless.
#![forbid(unsafe_code)]

mod settings;

use st80_vm::{image, Host, HostFiles, Interpreter, Memory, Stop};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

const USAGE: &str = "usage: st80 [IMAGE] [--headless] [--bytecodes N] [--scale 1|2|4] [--smooth]
                 [--utc-offset +HHMM] [--dump-display FILE.pbm]
                 [--files DIR | --no-files] [--file-in FILE.st]...
                 [--trace FILE.csv] [--no-clipboard] [--setting NAME=VALUE]...

  IMAGE               the image to run. Without it, the window reopens the
                      image it ran last, or on a Mac asks for one when
                      there is none or the settings file says
                      `on-start = ask` (see README)

  --headless          run without a window (always so when built without
                      the `window` feature)
  --bytecodes N       stop after N bytecodes (headless)
  --scale N           window points per Smalltalk pixel (default 1)
  --smooth            show the windows smoothed, steps and corners in grey
                      (Format menu, Smooth Pixels; the window only)
  --utc-offset +HHMM  the offset from UTC the image's clock uses, instead
                      of the host's time zone (needs HostTime.st in the
                      image; see README)
  --dump-display F    after a headless run, write the display to F (PBM)
  --files DIR         the one directory the image may read and write files
                      in, and save snapshots to (default: the image's
                      directory)
  --no-files          give the image no file access (snapshot fails too)
  --file-in FILE.st   file FILE.st (chunk format) into the image once it
                      runs; may be repeated
  --trace FILE.csv    write a per-frame timing trace of the window to
                      FILE.csv and print a summary on exit
  --no-clipboard      give the image no access to the host clipboard
                      (needs HostClipboard.st in the image; the window
                      only)
  --setting NAME=VALUE  give the image this host setting (primitive 177,
                      HostSettings in HostScrolling.st) instead of the one read
                      from the Mac's preferences; may be repeated";

struct Options {
    path: String,
    headless: bool,
    budget: Option<u64>,
    /// `--scale`, if given.
    scale: Option<usize>,
    smooth: bool,
    /// Minutes east of UTC, if given.
    utc_offset: Option<i32>,
    dump: Option<String>,
    files: Option<PathBuf>,
    no_files: bool,
    file_ins: Vec<String>,
    /// `--setting NAME=VALUE`, in order.
    settings: Vec<(String, String)>,
    trace: Option<String>,
    no_clipboard: bool,
}

fn parse_offset(s: &str) -> Option<i64> {
    let (sign, digits) = match s.as_bytes().first()? {
        b'+' => (1, &s[1..]),
        b'-' => (-1, &s[1..]),
        _ => (1, s),
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    (hours <= 14 && minutes < 60).then(|| sign * (hours * 3600 + minutes * 60))
}

fn parse_args() -> Result<Options, String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut o = Options {
        path: String::new(),
        headless: !cfg!(feature = "window"),
        budget: None,
        scale: None,
        smooth: false,
        utc_offset: None,
        dump: None,
        files: None,
        no_files: false,
        file_ins: Vec::new(),
        settings: Vec::new(),
        trace: None,
        no_clipboard: false,
    };
    let mut it = args.iter();
    while let Some(a) = it.next() {
        let mut value = || it.next().ok_or_else(|| format!("{a} needs a value"));
        match a.as_str() {
            "--headless" => o.headless = true,
            "--bytecodes" => {
                o.budget = Some(value()?.parse().map_err(|_| "bad --bytecodes")?);
            }
            "--scale" => {
                o.scale = Some(match value()?.as_str() {
                    "1" => 1,
                    "2" => 2,
                    "4" => 4,
                    _ => return Err("--scale must be 1, 2 or 4".into()),
                })
            }
            "--smooth" => o.smooth = true,
            "--utc-offset" => {
                let seconds = parse_offset(value()?).ok_or("bad --utc-offset, use +HHMM")?;
                o.utc_offset = Some((seconds / 60) as i32);
            }
            "--dump-display" => o.dump = Some(value()?.clone()),
            "--files" => o.files = Some(PathBuf::from(value()?)),
            "--no-files" => o.no_files = true,
            "--file-in" => o.file_ins.push(value()?.clone()),
            "--setting" => {
                let v = value()?;
                let (name, setting) = v.split_once('=').ok_or("--setting needs NAME=VALUE")?;
                o.settings.push((name.to_string(), setting.to_string()));
            }
            "--trace" => o.trace = Some(value()?.clone()),
            "--no-clipboard" => o.no_clipboard = true,
            "-h" | "--help" => return Err(String::new()),
            // Older macOS versions give a program started from Finder its
            // process serial number.
            _ if a.starts_with("-psn_") => {}
            _ if o.path.is_empty() && !a.starts_with('-') => o.path = a.clone(),
            _ => return Err(format!("unknown argument {a}")),
        }
    }
    if o.path.is_empty() && o.headless {
        return Err("no image given".into());
    }
    if o.trace.is_some() && (o.headless || !cfg!(feature = "window")) {
        return Err("--trace needs the window".into());
    }
    if o.no_files && o.files.is_some() {
        return Err("--files and --no-files contradict each other".into());
    }
    Ok(o)
}

/// The runner's answers to requests from the image (see `st80_vm::Host`).
struct RunnerHost {
    /// `--utc-offset`, in minutes east of UTC.
    fixed_utc_offset: Option<i32>,
    #[cfg(feature = "time-zone")]
    zone: jiff::tz::TimeZone,
    /// The host clipboard: only with the window, and not with
    /// `--no-clipboard`.
    #[cfg(feature = "window")]
    clipboard: Option<st80_host::Clipboard>,
    /// Whether the image may ask in native dialogs: with the window only.
    #[cfg_attr(not(all(feature = "window", target_os = "macos")), allow(dead_code))]
    dialogs: bool,
}

impl RunnerHost {
    fn new(fixed_utc_offset: Option<i32>, clipboard: bool, dialogs: bool) -> Self {
        #[cfg(not(feature = "window"))]
        let _ = clipboard;
        RunnerHost {
            fixed_utc_offset,
            #[cfg(feature = "time-zone")]
            zone: jiff::tz::TimeZone::system(),
            #[cfg(feature = "window")]
            clipboard: clipboard.then(st80_host::Clipboard::new),
            dialogs,
        }
    }
}

impl Host for RunnerHost {
    /// The image's clock gets its offset from UTC (primitive 162) from the
    /// fixed `--utc-offset` if given, otherwise from the host's time zone,
    /// asked each time so that a change to or from daylight saving time
    /// while the image runs is followed.
    fn utc_offset_minutes(&mut self) -> Option<i32> {
        if let Some(minutes) = self.fixed_utc_offset {
            return Some(minutes);
        }
        #[cfg(feature = "time-zone")]
        {
            Some(self.zone.to_offset(jiff::Timestamp::now()).seconds() / 60)
        }
        #[cfg(not(feature = "time-zone"))]
        {
            None
        }
    }

    #[cfg(feature = "window")]
    fn clipboard_text(&mut self) -> Option<String> {
        self.clipboard.as_mut()?.text()
    }

    #[cfg(feature = "window")]
    fn set_clipboard_text(&mut self, text: &str) -> bool {
        self.clipboard.as_mut().is_some_and(|c| c.set_text(text))
    }

    /// Smalltalk's `confirm:` as a Mac alert (primitive 179).
    #[cfg(all(feature = "window", target_os = "macos"))]
    fn confirm(&mut self, question: &str, window: Option<u32>) -> Option<bool> {
        self.dialogs
            .then(|| st80_host::dialogs::confirm(question, window))
    }

    /// Smalltalk's `FillInTheBlank` as a Mac alert with a text field
    /// (primitive 181).
    #[cfg(all(feature = "window", target_os = "macos"))]
    fn request(&mut self, prompt: &str, initial: &str, window: Option<u32>) -> Option<String> {
        if !self.dialogs {
            return None;
        }
        st80_host::dialogs::request(prompt, initial, window)
    }

    /// Smalltalk's pop-up menus as Mac menus (primitive 180).
    #[cfg(all(feature = "window", target_os = "macos"))]
    fn pop_up_menu(
        &mut self,
        items: &[String],
        lines: &[usize],
        heading: Option<&str>,
        checked: Option<usize>,
    ) -> Option<usize> {
        if !self.dialogs {
            return None;
        }
        st80_host::popup::pop_up_menu(items, lines, heading, checked)
    }
}

/// Writes the display as a plain PBM file (1 = black).
fn dump_display(vm: &Interpreter, file: &str) -> Result<(), String> {
    let d = vm.display().ok_or("the image has no display form")?;
    let mut out = format!("P1\n{} {}\n", d.width, d.height).into_bytes();
    for y in 0..d.height {
        for x in 0..d.width {
            out.push(if d.pixel(x, y) { b'1' } else { b'0' });
        }
        out.push(b'\n');
    }
    std::fs::write(file, out).map_err(|e| format!("cannot write {file}: {e}"))
}

/// The image to run when none is given: the last one, unless the settings
/// say to ask or it is gone; then, on a Mac, the one chosen in an open
/// panel. `Err` with the reason when there is none.
fn image_to_open(settings: &settings::Settings) -> Result<String, &'static str> {
    if !settings.ask_on_start() {
        if let Some(last) = settings.last_image() {
            return Ok(last.to_string_lossy().into_owned());
        }
    }
    #[cfg(all(feature = "window", target_os = "macos"))]
    {
        let start = settings
            .get(settings::LAST_IMAGE)
            .and_then(|p| Path::new(p).parent().map(Path::to_path_buf))
            .filter(|d| d.is_dir());
        return st80_host::dialogs::choose_image(start.as_deref())
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or("");
    }
    #[allow(unreachable_code)]
    Err("no image given, and no last image to reopen")
}

/// Takes the window's settings from the settings file where no argument
/// gave them: scale, smoothing, clipboard and file access.
fn apply_settings(o: &mut Options, settings: &settings::Settings) {
    let get = |name| settings.get(name).filter(|v| !v.is_empty());
    if o.scale.is_none() {
        o.scale = match get("scale") {
            Some("1") => Some(1),
            Some("2") => Some(2),
            Some("4") => Some(4),
            _ => None,
        };
    }
    if get("smooth") == Some("on") {
        o.smooth = true;
    }
    if get("clipboard") == Some("off") {
        o.no_clipboard = true;
    }
    if !o.no_files && o.files.is_none() {
        if get("files") == Some("off") {
            o.no_files = true;
        } else if let Some(dir) = get("files-folder").map(PathBuf::from) {
            if dir.is_dir() {
                o.files = Some(dir);
            } else {
                eprintln!(
                    "st80: the folder for files, {}, is gone: using the image's folder",
                    dir.display()
                );
            }
        }
    }
}

/// The settings file as the window sees it: each change is written at once.
#[cfg(feature = "window")]
struct FilePrefs<'a>(&'a mut settings::Settings);

#[cfg(feature = "window")]
impl st80_host::Prefs for FilePrefs<'_> {
    fn get(&self, name: &str) -> Option<String> {
        self.0.get(name).map(str::to_string)
    }

    fn set(&mut self, name: &str, value: &str) {
        if self.0.get(name) == Some(value) {
            return;
        }
        self.0.set(name, value);
        if let Err(e) = settings::save(self.0) {
            eprintln!("st80: cannot keep the settings: {e}");
        }
    }
}

/// Keeps `path` as the image to reopen next time.
fn remember_image(settings: &mut settings::Settings, path: &str) {
    let Ok(full) = std::fs::canonicalize(path) else {
        return;
    };
    let full = full.to_string_lossy();
    if settings.get(settings::LAST_IMAGE) == Some(&*full) {
        return;
    }
    settings.set(settings::LAST_IMAGE, &full);
    if let Err(e) = settings::save(settings) {
        eprintln!("st80: cannot keep the settings: {e}");
    }
}

fn main() -> ExitCode {
    let mut o = match parse_args() {
        Ok(o) => o,
        Err(e) if e.is_empty() => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    let mut settings = settings::load();
    // In the Mac app, the image Finder asked to open (`st80_host::launch`).
    #[cfg(all(feature = "window", target_os = "macos"))]
    let mut launch = None;
    #[cfg(all(feature = "window", target_os = "macos"))]
    if o.path.is_empty() {
        match st80_host::Launch::start() {
            Ok((l, mut opened)) => {
                launch = Some(l);
                if let Some(path) = opened.pop() {
                    o.path = path.to_string_lossy().into_owned();
                }
            }
            Err(e) => {
                eprintln!("{e}");
                return ExitCode::FAILURE;
            }
        }
    }
    if o.path.is_empty() {
        match image_to_open(&settings) {
            Ok(path) => o.path = path,
            // Cancel in the open panel.
            Err("") => return ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}\n{USAGE}");
                return ExitCode::from(2);
            }
        }
    }
    // The window follows the settings file where no argument says
    // otherwise (Settings window; headless runs leave it alone).
    if !o.headless {
        apply_settings(&mut o, &settings);
    }
    let scale = o.scale.unwrap_or(1);
    let bytes = match std::fs::read(&o.path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("cannot read {}: {e}", o.path);
            return ExitCode::FAILURE;
        }
    };
    let mut memory = Memory::default();
    let info = match image::load(&bytes, &mut memory) {
        Ok(i) => i,
        Err(e) => {
            eprintln!("cannot load {}: {e}", o.path);
            return ExitCode::FAILURE;
        }
    };
    println!(
        "loaded {} objects ({} words of object space, {} words of object table)",
        info.objects, info.object_space_words, info.object_table_words
    );
    let mut vm = match Interpreter::from_image(memory) {
        Ok(vm) => vm,
        Err(e) => {
            eprintln!("cannot start interpreter: {e}");
            return ExitCode::FAILURE;
        }
    };
    // Images run in the window are reopened next time (headless runs are
    // scripts and tests, and leave the settings alone).
    if !o.headless {
        remember_image(&mut settings, &o.path);
    }
    vm.set_host(Box::new(RunnerHost::new(
        o.utc_offset,
        !o.headless && !o.no_clipboard,
        !o.headless,
    )));
    if !o.no_files {
        let dir = o.files.clone().unwrap_or_else(|| {
            Path::new(&o.path)
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .unwrap_or(Path::new("."))
                .to_path_buf()
        });
        match HostFiles::new(&dir) {
            Ok(files) => {
                println!("files: {}", files.root().display());
                vm.set_files(files);
            }
            Err(e) => {
                eprintln!("cannot use {} for files: {e}", dir.display());
                return ExitCode::FAILURE;
            }
        }
    }
    // "HostSettings" tells the image that the host gave its settings, so
    // that a setting left out means the system's default rather than "keep
    // the last value".
    if cfg!(target_os = "macos") {
        vm.set_host_setting("HostSettings", "macOS");
    } else if !o.settings.is_empty() {
        vm.set_host_setting("HostSettings", "command line");
    }
    for (name, value) in mac_settings() {
        vm.set_host_setting(name, &value);
    }
    for (name, value) in &o.settings {
        vm.set_host_setting(name, value);
    }
    // Host points per Smalltalk pixel, for the size of the host's fonts
    // (HostFonts.st).
    vm.set_host_setting("Scale", &scale.to_string());
    // The text's font and size from the settings file
    // (`smalltalk/HostPreferences.st` reads them when the image starts).
    if !o.headless {
        for (file, host) in [("font-family", "FontFamily"), ("font-points", "FontPoints")] {
            if let Some(value) = settings.get(file).filter(|v| !v.is_empty()) {
                vm.set_host_setting(host, value);
            }
        }
    }
    // Smoothing on the way to the screen (st80-host's smooth.rs).
    #[cfg(feature = "window")]
    if o.smooth {
        vm.set_host_setting(st80_host::SMOOTH, "on");
    }
    // The name the Image menu's Save Image saves under (HostMenuBar.st).
    if let Some(stem) = Path::new(&o.path).file_stem().and_then(|s| s.to_str()) {
        vm.set_host_setting("ImageName", stem);
    }
    // The image file's full path, so the window knows it when Finder asks
    // to open it again.
    if let Ok(full) = std::fs::canonicalize(&o.path) {
        vm.set_host_setting("ImagePath", &full.to_string_lossy());
    }
    for file in &o.file_ins {
        let source = match std::fs::read(file) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("cannot read {file}: {e}");
                return ExitCode::FAILURE;
            }
        };
        if let Err(e) = vm.file_in(&source) {
            eprintln!("cannot file in {file}: {e}");
            return ExitCode::FAILURE;
        }
    }

    let result = if o.headless {
        vm.run(o.budget).map(Some)
    } else {
        #[cfg(feature = "window")]
        {
            let trace = match o.trace.as_deref().map(st80_host::Trace::create).transpose() {
                Ok(t) => t,
                Err(e) => {
                    eprintln!("cannot write trace: {e}");
                    return ExitCode::FAILURE;
                }
            };
            #[cfg(not(target_os = "macos"))]
            let launch = None;
            st80_host::run(&mut vm, scale, trace, launch, &mut FilePrefs(&mut settings))
        }
        #[cfg(not(feature = "window"))]
        {
            unreachable!("headless is forced without the window feature")
        }
    };
    println!("executed {} bytecodes", vm.bytecodes_executed);
    if let Some(file) = &o.dump {
        if let Err(e) = dump_display(&vm, file) {
            eprintln!("{e}");
        }
    }
    match result {
        Ok(Some(Stop::Quit)) | Ok(None) => ExitCode::SUCCESS,
        Ok(Some(stop)) => {
            println!("stopped: {stop:?}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("VM error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The Mac's preferences the image follows (class `HostSettings` in
/// `smalltalk/HostScrolling.st`), by their preference names: System Settings
/// > Appearance > Show scroll bars, and Click in the scroll bar.
const MAC_SETTINGS: [&str; 2] = ["AppleShowScrollBars", "AppleScrollerPagingBehavior"];

/// Reads [`MAC_SETTINGS`] from the user's global preferences with the
/// `defaults` tool, leaving out those never set (the image then uses the
/// system's default). Nothing on other systems.
fn mac_settings() -> Vec<(&'static str, String)> {
    if !cfg!(target_os = "macos") {
        return Vec::new();
    }
    MAC_SETTINGS
        .iter()
        .filter_map(|&name| {
            let out = std::process::Command::new("defaults")
                .args(["read", "-g", name])
                .output()
                .ok()?;
            out.status.success().then(|| {
                (
                    name,
                    String::from_utf8_lossy(&out.stdout).trim().to_string(),
                )
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::parse_offset;

    #[test]
    fn utc_offsets() {
        assert_eq!(parse_offset("+0100"), Some(3600));
        assert_eq!(parse_offset("-0530"), Some(-19800));
        assert_eq!(parse_offset("0000"), Some(0));
        assert_eq!(parse_offset("+1"), None);
        assert_eq!(parse_offset("+0160"), None);
    }
}
