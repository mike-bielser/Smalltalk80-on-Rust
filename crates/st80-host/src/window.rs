//! The display window: shows the image's display form and cursor, and passes
//! mouse and keyboard input to the VM.
//!
//! Uses `winit` for the window and its events and `softbuffer` to show a
//! 32-bit pixel buffer, on macOS (AppKit and Core Graphics), Windows and
//! Linux (X11), through safe APIs. The VM crate itself stays free of
//! dependencies.
//!
//! The frame loop runs a 14 ms Smalltalk slice per ~60 Hz frame and sleeps
//! when the image is idle. `winit` owns the event loop, so the loop is a
//! small state machine ([`Step`]) driven from `about_to_wait`, which `winit`
//! calls each time it has handed over the pending events.
//!
//! Input is event-driven: each mouse movement, button and key event becomes
//! input words for the image as it arrives, so quick clicks and movements
//! between frames are not lost. Only while the image is not reading its
//! input (a long computation) are mouse movements merged, so that the
//! input queue keeps room for buttons and keys.
//!
//! The pointer is the host's own: the image's 16x16 cursor form is shown as
//! a native cursor (`beCursor`), so it moves with the hardware, independent
//! of the frame rate, and the host's arrow comes back when the pointer
//! leaves the window. The image treats the mouse point as the cursor's
//! top-left corner and the point it designates as that corner minus the
//! cursor's `offset`, so the native hot spot is minus the offset and the
//! host reports the pointer minus the hot spot as the mouse point. The
//! picture is the same as when the cursor was drawn into the display, and
//! clicks land where the host's pointer tip is. When the image unlinks the
//! cursor from the mouse (`cursorLink: false`), the native pointer is hidden
//! and the cursor is drawn into the display at the place the image gives.
//! When the image moves the cursor (`primCursorLocPut:`), the host moves the
//! pointer.
//!
//! Mouse buttons: left is red (select), middle is blue (window menu) and
//! right is yellow (text and list menus). Without a middle button, Option
//! (Alt) with the left button gives yellow and Command (Super) with the left
//! button gives blue. Command-C, -X and -V copy, cut and paste once the
//! image asked for them (`smalltalk/HostClipboard.st`).
//!
//! Host windows that feed the image's input (primitive 176, used by
//! `smalltalk/HostWindowing.st`) are handled like this one: their mouse
//! and keys become input words, in the coordinates of the form they show,
//! and they show the image's cursor. Only the key window's mouse is passed
//! on, so the mouse point is always in the form the image draws in; the
//! pointer moves where the image moves the cursor only in the key window.
//!
//! On macOS the application has a menu bar of its own (`menubar.rs`). Once
//! the image asks for it (primitive 178, `smalltalk/HostMenuBar.st`), the
//! display window, with its gray background and screen menu, is hidden and
//! the menu bar's items go to the image instead. The display window opens
//! hidden and is shown half a second later unless the image asked for the
//! menu bar by then.

use crate::extra::Extras;
use crate::launch::Launch;
#[cfg(target_os = "macos")]
use crate::prefs::{fitting, max_window, IMAGE_FONTS};
use crate::prefs::{window_extent, Prefs, DEFAULT_WINDOW_SIZE};
use crate::trace::{Frame, Trace};
use softbuffer::{Context, Surface};
use st80_vm::{io, Interpreter, MouseButton, Stop, VmError};
use std::collections::HashMap;
use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, KeyEvent, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, ModifiersState, NamedKey, PhysicalKey};
use winit::window::{CursorIcon, CustomCursor, Window, WindowId};

const BLACK: u32 = 0x000000;
const WHITE: u32 = 0xFFFFFF;
/// Time per frame for running Smalltalk; the rest of a ~60 Hz frame is left
/// for drawing and the host.
const RUN_SLICE: Duration = Duration::from_millis(14);
/// Bytecodes between clock checks while running a slice.
const CHUNK: u64 = 20_000;
/// One frame at about 60 Hz. When the image is idle the window sleeps out
/// the rest of the frame instead of running Smalltalk.
const FRAME: Duration = Duration::from_micros(16_667);
/// When Smalltalk ran at least this long in a frame, the window pumps the
/// events again before drawing, so the cursor is drawn where the mouse is.
const FRESH_INPUT_AFTER: Duration = Duration::from_millis(4);
/// Longest time between full redraws of the window.
const REDRAW_EVERY: Duration = Duration::from_millis(500);
/// Input words the image may leave unread before mouse movements are
/// merged until the next pump instead of posted at once.
const MOVE_BACKLOG: usize = 64;
/// How long the display window stays hidden at the start, for the image
/// to ask for the menu bar instead (primitive 178).
const SHOW_DISPLAY_AFTER: Duration = Duration::from_millis(500);
/// How long, at the start, the Smalltalk windows are brought to the front
/// until one of them is the key window, and how often (macOS).
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const RAISE_FOR: Duration = Duration::from_secs(3);
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const RAISE_EVERY: Duration = Duration::from_millis(250);
/// Native cursors kept for reuse, by content.
const MAX_CURSORS: usize = 64;
/// The size of a Smalltalk cursor form.
const CURSOR_SIZE: usize = 16;

/// Runs the image with a window until the window closes or the image quits.
/// With `trace`, writes a frame trace (see `trace.rs`). `launch` is the
/// event loop if [`Launch::start`] made it already. `prefs` is the
/// settings file, which the Settings window and the image's font changes
/// write to.
pub fn run(
    vm: &mut Interpreter,
    scale: usize,
    mut trace: Option<Trace>,
    launch: Option<Launch>,
    prefs: &mut dyn Prefs,
) -> Result<Option<Stop>, VmError> {
    let result = run_loop(vm, scale, &mut trace, launch, prefs);
    if let Some(t) = trace {
        t.finish();
    }
    result
}

/// Makes the event loop, without winit's default menu bar on a Mac: the
/// menu bar is ours (`menubar.rs`).
pub(crate) fn event_loop() -> Result<EventLoop<()>, String> {
    let mut builder = EventLoop::builder();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_default_menu(false);
    }
    builder
        .build()
        .map_err(|e| format!("cannot start the window: {e}"))
}

fn run_loop(
    vm: &mut Interpreter,
    scale: usize,
    trace: &mut Option<Trace>,
    launch: Option<Launch>,
    prefs: &mut dyn Prefs,
) -> Result<Option<Stop>, VmError> {
    // The menu bar is made once the event loop runs, but the image may ask
    // for it (primitive 178) as it starts up, before that.
    #[cfg(target_os = "macos")]
    vm.set_has_menu_bar(true);
    // Run until the image has a display form, so the window gets its size.
    let mut budget = 50_000_000u64;
    while vm.display().is_none() && budget > 0 {
        if let Stop::BudgetExhausted = vm.run(Some(CHUNK))? {
            budget = budget.saturating_sub(CHUNK);
        } else {
            return Ok(Some(Stop::Quit));
        }
    }
    let Some(size) = vm.display().map(|d| (d.width, d.height)) else {
        return Err(VmError::Fatal("the image never set a display form".into()));
    };
    let mut event_loop = match launch {
        Some(l) => l.event_loop,
        None => event_loop().map_err(VmError::Fatal)?,
    };
    // Images opened from Finder while the image runs (`launch.rs`).
    #[cfg(target_os = "macos")]
    {
        crate::launch::install();
        crate::launch::set_proxy(event_loop.create_proxy());
    }
    let mut app = App::new(vm, scale, trace, size, event_loop.create_proxy(), prefs);
    let smooth = app.vm.host_setting(SMOOTH) == Some("on");
    app.extras.set_smooth(smooth);
    // On demand: `Launch::start` may have run this event loop already.
    use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
    event_loop
        .run_app_on_demand(&mut app)
        .map_err(|e| VmError::Fatal(format!("window event loop failed: {e}")))?;
    if let Some(path) = app.open_next.take() {
        // Open Image: the chosen image replaces this one, in a new run of
        // this program. In the Mac app through `open`, so that the new run
        // is the application again and comes to the front.
        let started = std::env::current_exe().and_then(|exe| {
            let mut command = match app_bundle(&exe) {
                Some(bundle) => {
                    let mut c = std::process::Command::new("/usr/bin/open");
                    c.arg("-n").arg(bundle).arg("--args");
                    c
                }
                None => std::process::Command::new(exe),
            };
            command.arg(&path);
            // The new run reads the scale and smoothing from the settings
            // file; without one there, it gets this run's.
            if app.prefs.get("scale").is_none() {
                command.arg("--scale").arg(scale.to_string());
            }
            if app.prefs.get("smooth").is_none() && app.extras.smooth() {
                command.arg("--smooth");
            }
            command.spawn()
        });
        if let Err(e) = started {
            eprintln!("st80: cannot open {}: {e}", path.display());
        }
    }
    app.result.unwrap_or(Ok(None))
}

/// The `.app` bundle the program `exe` runs from, if it is
/// `NAME.app/Contents/MacOS/PROGRAM`.
fn app_bundle(exe: &Path) -> Option<&Path> {
    let macos = exe.parent()?;
    let contents = macos.parent()?;
    let bundle = contents.parent()?;
    (macos.file_name()? == "MacOS"
        && contents.file_name()? == "Contents"
        && bundle.extension()? == "app")
        .then_some(bundle)
}

/// The host setting that starts the windows smoothed when it is `on`
/// (`st80 --smooth`); the Format menu's Smooth Pixels changes it while
/// the image runs.
pub const SMOOTH: &str = "Smooth";

/// The host setting with the name the image saves under (Image menu, Save
/// Image), without `.im`: the image file's name at the start, then the
/// name Save Image As chose.
pub const IMAGE_NAME: &str = "ImageName";

/// The host setting with the size of a new window in Smalltalk pixels, as
/// `320@240` (`smalltalk/HostPreferences.st`), from the settings file's
/// `window-size`.
pub const WINDOW_EXTENT: &str = "WindowExtent";

/// The screen's area for windows, in points: on a Mac without the menu bar
/// and the Dock; elsewhere the whole primary monitor.
fn usable_area(el: &ActiveEventLoop) -> Option<(f64, f64)> {
    #[cfg(target_os = "macos")]
    if let Some(area) = crate::settings_window::usable_area() {
        return Some(area);
    }
    let monitor = el
        .primary_monitor()
        .or_else(|| el.available_monitors().next())?;
    let size: LogicalSize<f64> = monitor.size().to_logical(monitor.scale_factor());
    Some((size.width, size.height))
}

/// The host setting with the full path of the image file that runs, if
/// known: an image opened from Finder that is this one is not opened again.
pub const IMAGE_PATH: &str = "ImagePath";

/// The name, without `.im`, under which the image is saved as `path`, if
/// `path` is in the files directory `dir`: the image saves only there,
/// next to its sources and changes files.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn image_name_in(dir: &Path, path: &Path) -> Result<String, String> {
    let same_dir = path
        .parent()
        .and_then(|p| p.canonicalize().ok())
        .is_some_and(|p| p == dir);
    if !same_dir {
        return Err(format!(
            "Images can only be saved in the folder of this image, {}, \
             where its sources and changes files are.",
            dir.display()
        ));
    }
    let stem = path
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.strip_suffix(".im").unwrap_or(n))
        .unwrap_or("");
    let ok = !stem.is_empty()
        && st80_vm::files::check_name(format!("{stem}.changes").as_bytes()).is_some();
    if !ok {
        return Err(format!("\u{201c}{stem}\u{201d} cannot be an image name."));
    }
    Ok(stem.to_string())
}

/// The open window and the surface its pixels are shown on.
struct View {
    window: Rc<Window>,
    // Kept for as long as the surface; softbuffer creates the surface from it.
    _context: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    /// The size the surface was last given, in physical pixels.
    surface_size: (u32, u32),
}

fn open(
    el: &ActiveEventLoop,
    (width, height): (usize, usize),
    scale: usize,
) -> Result<View, String> {
    let attributes = Window::default_attributes()
        .with_title("Smalltalk-80")
        .with_inner_size(LogicalSize::new(
            (width * scale) as f64,
            (height * scale) as f64,
        ))
        .with_resizable(false)
        // Shown with the first frame (see `App::sync_display_window`).
        .with_visible(false);
    // When the user prefers tabs (System Settings, Desktop & Dock), macOS
    // groups windows with the same identifier as tabs: the display window
    // has one of its own, so it never joins the Smalltalk windows' group.
    #[cfg(target_os = "macos")]
    let attributes = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attributes.with_tabbing_identifier("st80.display")
    };
    let window = Rc::new(
        el.create_window(attributes)
            .map_err(|e| format!("cannot open window: {e}"))?,
    );
    #[cfg(target_os = "macos")]
    crate::dialogs::follow_tab_setting(&window);
    // Hidden until the image sets a cursor (see `update_cursor`).

    window.set_cursor_visible(false);
    let context = Context::new(window.clone()).map_err(|e| format!("cannot open window: {e}"))?;
    let surface =
        Surface::new(&context, window.clone()).map_err(|e| format!("cannot open window: {e}"))?;
    Ok(View {
        window,
        _context: context,
        surface,
        surface_size: (0, 0),
    })
}

/// The mouse and keyboard as the window's events last reported them.
#[derive(Default)]
struct Live {
    /// The pointer tip in display pixels (fractional), once it has been
    /// over the window.
    pointer: Option<(f64, f64)>,
    left: bool,
    middle: bool,
    right: bool,
    modifiers: ModifiersState,
}

/// How the cursor is shown.
#[derive(Clone, Copy, PartialEq)]
enum CursorShow {
    /// Nothing set yet.
    Unset,
    /// The host's pointer showing the image's cursor, with this hot spot
    /// (in cursor pixels).
    Native((i32, i32)),
    /// Drawn into the display at `cursor_location` (the cursor is unlinked
    /// from the mouse, or the host could not make a native cursor).
    Software,
    /// The image has no cursor yet: the host's arrow.
    Arrow,
}

#[derive(Default, PartialEq)]
struct Buttons {
    red: bool,
    yellow: bool,
    blue: bool,
}

/// Mouse and keyboard state already reported to the image.
struct Reported {
    buttons: Buttons,
    control: bool,
    mouse: (i32, i32),
}

/// A frame on its way through the loop.
struct Pending {
    frame: Frame,
    frame_start: Instant,
    /// When the pump that sampled this frame's input ended.
    pumped: Instant,
    /// When this frame's present ended.
    presented: Instant,
}

/// Where the frame loop is. Each step ends by handing control back to
/// `winit`, which pumps the events and calls `about_to_wait` again.
enum Step {
    /// Start a frame: run Smalltalk.
    Start,
    /// Smalltalk ran for a while; draw once the events have been pumped
    /// again, so the cursor is drawn where the mouse is now.
    Draw(Pending),
    /// The frame is presented. The next pump brings the input that arrived
    /// meanwhile; then sleep (when the image is idle) or start a frame.
    Presented(Pending),
    /// The image is idle: wait until the deadline or the first input.
    Sleep(Pending, Instant),
}

struct App<'a> {
    vm: &'a mut Interpreter,
    scale: usize,
    trace: &'a mut Option<Trace>,
    /// Set when the loop should end: the window closed (`Ok(None)`), the
    /// image stopped, or an error.
    result: Option<Result<Option<Stop>, VmError>>,
    view: Option<View>,
    /// The display extent the window was opened for.
    size: (usize, usize),
    /// The display at its own size, cursor drawn in, as last presented.
    pixels: Vec<u32>,
    live: Live,
    reported: Reported,
    /// A mouse point not yet posted (see `MOVE_BACKLOG`).
    pending_move: Option<(i32, i32)>,
    /// Input events posted since the last pump.
    events: u32,
    cursor_show: CursorShow,
    /// The cursor form's bits, offset and link that `cursor_show` was made
    /// for.
    cursor_made_for: Option<(Vec<u16>, (i32, i32), bool)>,
    native_cursors: HashMap<(Vec<u16>, (i32, i32)), CustomCursor>,
    step: Step,
    last_redraw: Instant,
    last_cursor: ((i32, i32), Vec<u16>),
    /// When the window last pumped the events (input is sampled then).
    last_pump: Instant,
    /// Input events handed over since the last frame started.
    carried: u32,
    /// Scroll movement in display pixels not yet handed over (less than one
    /// pixel).
    scroll_rest: f64,
    /// The image's host windows besides this one (`extra.rs`).
    extras: Extras,
    /// The key window, as the window system last reported it.
    focus: Option<WindowId>,
    /// Where the pointer was last seen over a window that feeds the
    /// image's input: the window, the position and the window's size in
    /// physical pixels, and the size of its form.
    hover: Option<(WindowId, Hover, (usize, usize))>,
    /// Whether the display window has been the key window yet.
    main_focused: bool,
    /// Whether the display window is hidden for the menu bar; `None` until
    /// the first frame decides.
    display_hidden: Option<bool>,
    /// Wakes the event loop for a menu choice.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    proxy: EventLoopProxy<()>,
    #[cfg(target_os = "macos")]
    menu_bar: Option<crate::menubar::MenuBar>,
    /// The settings file (`prefs.rs`).
    prefs: &'a mut dyn Prefs,
    /// The bitmap families the image has, as it last said (`FontFamilies`,
    /// `smalltalk/HostPreferences.st`).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    families: Vec<String>,
    /// The screen's area for windows, in points, once known.
    usable: Option<(f64, f64)>,
    /// The Settings window, once opened.
    #[cfg(target_os = "macos")]
    settings_window: Option<crate::settings_window::SettingsWindow>,
    /// The image to start once this run ends (Image menu, Open Image).
    open_next: Option<PathBuf>,
    /// When the display window, opened hidden, is shown unless the image
    /// asked for the menu bar by then.
    show_display_at: Instant,
    /// Until when the Smalltalk windows are brought to the front while
    /// none of them is the key window (macOS, at the start).
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    raise_until: Option<Instant>,
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    last_raise: Instant,
}

/// A pointer position and the size of the window it is in, both in
/// physical pixels.
type Hover = (PhysicalPosition<f64>, PhysicalSize<u32>);

/// The form pixel (fractional) under a pointer position.
fn at_form((position, window): Hover, form: (usize, usize)) -> (f64, f64) {
    to_display(position, window, form)
}

impl<'a> App<'a> {
    fn new(
        vm: &'a mut Interpreter,
        scale: usize,
        trace: &'a mut Option<Trace>,
        size: (usize, usize),
        proxy: EventLoopProxy<()>,
        prefs: &'a mut dyn Prefs,
    ) -> Self {
        App {
            vm,
            scale,
            trace,
            result: None,
            view: None,
            size,
            pixels: vec![WHITE; size.0 * size.1],
            live: Live::default(),
            reported: Reported {
                buttons: Buttons::default(),
                control: false,
                mouse: (-1, -1),
            },
            pending_move: None,
            events: 0,
            cursor_show: CursorShow::Unset,
            cursor_made_for: None,
            native_cursors: HashMap::new(),
            step: Step::Start,
            last_redraw: Instant::now() - REDRAW_EVERY,
            last_cursor: ((0, 0), Vec::new()),
            last_pump: Instant::now(),
            carried: 0,
            scroll_rest: 0.0,
            extras: Extras::default(),
            focus: None,
            hover: None,
            main_focused: false,
            display_hidden: None,
            proxy,
            #[cfg(target_os = "macos")]
            menu_bar: None,
            prefs,
            families: Vec::new(),
            usable: None,
            #[cfg(target_os = "macos")]
            settings_window: None,
            open_next: None,
            show_display_at: Instant::now() + SHOW_DISPLAY_AFTER,
            raise_until: Some(Instant::now() + RAISE_FOR),
            last_raise: Instant::now(),
        }
    }

    /// Shows the display window, or hides it while the image uses the menu
    /// bar instead (primitive 178); then the last Smalltalk window becomes
    /// the key window.
    fn sync_display_window(&mut self) {
        let hidden = self.vm.menu_bar();
        if self.display_hidden == Some(hidden) {
            return;
        }
        if self.display_hidden.is_none() && !hidden && Instant::now() < self.show_display_at {
            // Not decided yet: a restarting image asks for the menu bar
            // early, but maybe not in its very first frame.
            return;
        }
        let first = self.display_hidden.is_none();
        self.display_hidden = Some(hidden);
        #[cfg(target_os = "macos")]
        if let Some(m) = self.menu_bar.as_mut() {
            m.enable(hidden);
        }
        let Some(main) = self.view.as_ref().map(|v| v.window.clone()) else {
            return;
        };
        main.set_visible(!hidden);
        if hidden {
            if self.focus == Some(main.id()) {
                self.focus_changed(main.id(), false);
                self.vm.post_display_focus(false);
            }
            if let Some(w) = self.extras.input_windows(self.vm).last() {
                w.focus_window();
            }
        } else if !first {
            // Shown again (the image needs it, say for a prompt while no
            // Smalltalk window is open): in front, as the key window.
            main.focus_window();
        }
    }

    /// Keeps the alerts' parent the key Smalltalk window, and brings the
    /// Smalltalk windows to the front at the start.
    #[cfg(target_os = "macos")]
    fn mac_windows(&mut self) {
        let windows = self.extras.input_windows(self.vm);
        let key = self
            .focus
            .and_then(|f| windows.iter().find(|w| w.id() == f).cloned());
        let main = self
            .view
            .as_ref()
            .filter(|_| self.display_hidden == Some(false))
            .map(|v| v.window.clone());
        crate::dialogs::set_parent(key.or_else(|| windows.last().cloned()).or(main));
        crate::dialogs::set_windows(self.extras.by_number());
        // Started from a terminal, the application is activated a moment
        // after its windows open, and they can stay behind the terminal:
        // until one of them is the key window, bring the last one to the
        // front now and then, for the first seconds.
        if self.focus.is_some() {
            self.raise_until = None;
        }
        if let (Some(until), Some(w)) = (self.raise_until, windows.last()) {
            let now = Instant::now();
            if now >= until {
                self.raise_until = None;
            } else if now.duration_since(self.last_raise) >= RAISE_EVERY {
                self.last_raise = now;
                w.focus_window();
            }
        }
    }

    /// Carries out the menu bar's choices: Smalltalk commands go to the
    /// image, the Image menu and Quit are handled here, with native dialogs.
    #[cfg(target_os = "macos")]
    fn take_menu_choices(&mut self, el: &ActiveEventLoop) {
        use crate::dialogs;
        use crate::menubar::Choice;
        use st80_vm::MenuItem;
        while let Some(choice) = self.menu_bar.as_ref().and_then(|m| m.next_choice()) {
            let name = self
                .vm
                .host_setting(IMAGE_NAME)
                .unwrap_or("snapshot")
                .to_string();
            let post = |app: &mut Self, item| {
                app.vm.post_menu_choice(item);
                app.events += 1;
            };
            match choice {
                Choice::Smalltalk(item) => post(self, item),
                Choice::SaveImage => post(self, MenuItem::Save),
                Choice::Key(code) => {
                    // As if typed: Command-C, -X and -V, and the other
                    // Edit commands, which the image maps itself.
                    self.flush_move();
                    self.vm.type_char(code);
                    self.events += 1;
                }
                Choice::SaveImageAs => {
                    let Some(dir) = self.vm.files().map(|f| f.root().to_path_buf()) else {
                        continue;
                    };
                    let Some(path) = dialogs::save_image_as(&dir, &name) else {
                        continue;
                    };
                    match image_name_in(&dir, &path) {
                        Ok(stem) => {
                            self.vm.set_host_setting(IMAGE_NAME, &stem);
                            post(self, MenuItem::Save);
                        }
                        Err(why) => dialogs::tell("The image was not saved.", &why),
                    }
                }
                Choice::CloseImage => self.stop(el, Ok(None)),
                Choice::SmoothPixels => {
                    let on = !self.extras.smooth();
                    self.set_smooth(on);
                }
                Choice::Settings => self.open_settings(),
                Choice::About => dialogs::show_about(),
                Choice::Quit => self.leave_for(el, None),
                Choice::OpenImage => {
                    let dir = self
                        .vm
                        .files()
                        .map(|f| f.root().to_path_buf())
                        .unwrap_or_else(|| PathBuf::from("."));
                    if let Some(path) = dialogs::open_image(&dir) {
                        self.leave_for(el, Some(path));
                    }
                }
            }
        }
    }

    /// Keeps the settings file, the image and the Settings window in step:
    /// the font and size the image set (`smalltalk/HostPreferences.st`) go
    /// to the file, and the Settings window's changes to the image and the
    /// file.
    fn sync_settings(&mut self) {
        let mut changed = false;
        for (name, value) in self.vm.take_changed_host_settings() {
            changed = true;
            match name.as_str() {
                "FontFamily" => self.prefs.set("font-family", &value),
                "FontPoints" => self.prefs.set("font-points", &value),
                "FontFamilies" => {
                    self.families = value
                        .split('\t')
                        .filter(|f| !f.is_empty())
                        .map(str::to_string)
                        .collect();
                }
                _ => {}
            }
        }
        #[cfg(target_os = "macos")]
        {
            let changes = self
                .settings_window
                .as_ref()
                .map(|w| w.take_changes())
                .unwrap_or_default();
            changed |= !changes.is_empty();
            for change in changes {
                self.apply_setting(change);
            }
            if changed && self.settings_window.as_ref().is_some_and(|w| w.is_open()) {
                let state = self.settings_state();
                if let Some(w) = &mut self.settings_window {
                    w.show(&state);
                }
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = changed;
    }

    /// Tells the image the size of a new window (`WindowExtent`), from the
    /// settings file's `window-size`, the scale and the screen.
    fn apply_window_size(&mut self) {
        let Some(usable) = self.usable else {
            return;
        };
        let key = self
            .prefs
            .get("window-size")
            .unwrap_or_else(|| DEFAULT_WINDOW_SIZE.to_string());
        let (w, h) = window_extent(&key, self.scale, usable);
        self.vm.set_host_setting(WINDOW_EXTENT, &format!("{w}@{h}"));
    }

    /// Opens the Settings window, or brings it to the front.
    #[cfg(target_os = "macos")]
    fn open_settings(&mut self) {
        if self.settings_window.is_none() {
            self.settings_window = crate::settings_window::SettingsWindow::new(self.proxy.clone());
        }
        let state = self.settings_state();
        if let Some(w) = &mut self.settings_window {
            w.open(&state);
        }
    }

    /// What the Settings window shows: the settings file, and the font,
    /// size and smoothing in use.
    #[cfg(target_os = "macos")]
    fn settings_state(&self) -> crate::settings_window::State {
        let get = |name: &str| self.prefs.get(name).filter(|v| !v.is_empty());
        let usable = self.usable.unwrap_or((1024.0, 768.0));
        crate::settings_window::State {
            ask_on_start: get("on-start").as_deref() == Some("ask"),
            scale: get("scale")
                .and_then(|s| s.parse().ok())
                .filter(|s| [1, 2, 4].contains(s))
                .unwrap_or(self.scale),
            smooth: self.extras.smooth(),
            families: self.families.clone(),
            font: self
                .vm
                .host_setting("FontFamily")
                .map(str::to_string)
                .or_else(|| get("font-family"))
                .unwrap_or_else(|| IMAGE_FONTS.to_string()),
            points: self
                .vm
                .host_setting("FontPoints")
                .map(str::to_string)
                .or_else(|| get("font-points"))
                .and_then(|p| p.parse().ok())
                .unwrap_or(14),
            window_size: get("window-size").unwrap_or_else(|| DEFAULT_WINDOW_SIZE.to_string()),
            fits: fitting(usable),
            max: max_window(usable),
            clipboard: get("clipboard").as_deref() != Some("off"),
            files: get("files").as_deref() != Some("off"),
            folder: get("files-folder"),
        }
    }

    /// Carries out a change made in the Settings window.
    #[cfg(target_os = "macos")]
    fn apply_setting(&mut self, change: crate::settings_window::Change) {
        use crate::settings_window::Change;
        use st80_vm::MenuItem;
        let on_off = |on: bool| if on { "on" } else { "off" };
        match change {
            Change::AskOnStart(ask) => self.prefs.set("on-start", if ask { "ask" } else { "last" }),
            Change::Scale(scale) => self.prefs.set("scale", &scale.to_string()),
            Change::Smooth(on) => {
                if on != self.extras.smooth() {
                    self.set_smooth(on);
                }
            }
            Change::Font(family) => {
                self.prefs.set("font-family", &family);
                self.vm.set_host_setting("FontFamily", &family);
                self.vm.post_menu_choice(MenuItem::ApplySettings);
                self.events += 1;
            }
            Change::Points(points) => {
                self.prefs.set("font-points", &points.to_string());
                self.vm.set_host_setting("FontPoints", &points.to_string());
                self.vm.post_menu_choice(MenuItem::ApplySettings);
                self.events += 1;
            }
            Change::WindowSize(key) => {
                self.prefs.set("window-size", &key);
                self.apply_window_size();
            }
            Change::Clipboard(on) => self.prefs.set("clipboard", on_off(on)),
            Change::Files(on) => self.prefs.set("files", on_off(on)),
            Change::ChooseFolder => {
                let start = self
                    .prefs
                    .get("files-folder")
                    .filter(|f| !f.is_empty())
                    .map(PathBuf::from);
                if let Some(dir) = crate::dialogs::choose_folder(start.as_deref()) {
                    self.prefs.set("files-folder", &dir.to_string_lossy());
                }
            }
            Change::ImageFolder => self.prefs.set("files-folder", ""),
        }
    }

    /// Smooth Pixels on or off, from the Format menu or the Settings
    /// window: kept in the settings file too.
    #[cfg(target_os = "macos")]
    fn set_smooth(&mut self, on: bool) {
        self.extras.set_smooth(on);
        if let Some(m) = &self.menu_bar {
            m.set_smooth(on);
        }
        let value = if on { "on" } else { "off" };
        self.vm.set_host_setting(SMOOTH, value);
        self.prefs.set("smooth", value);
        // The display window too, at the next frame.
        self.last_redraw = Instant::now() - REDRAW_EVERY;
    }

    /// Takes the images opened from Finder since the last call (`launch.rs`)
    /// and opens the last of them as Open Image does, unless it is the
    /// image that runs.
    #[cfg(target_os = "macos")]
    fn take_opened_files(&mut self, el: &ActiveEventLoop) {
        let Some(path) = crate::launch::take_opened().pop() else {
            return;
        };
        let full = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if self.vm.host_setting(IMAGE_PATH) == Some(&*full.to_string_lossy()) {
            return;
        }
        self.leave_for(el, Some(path));
    }

    /// Quits, or with `next` opens that image instead, in a new run of
    /// the program: first asks whether to save an image that can save, and
    /// does nothing on Cancel.
    #[cfg(target_os = "macos")]
    fn leave_for(&mut self, el: &ActiveEventLoop, next: Option<PathBuf>) {
        use crate::dialogs::{self, QuitAnswer};
        use st80_vm::MenuItem;
        let name = self
            .vm
            .host_setting(IMAGE_NAME)
            .unwrap_or("snapshot")
            .to_string();
        let doing = if next.is_some() {
            "opening another image"
        } else {
            "quitting"
        };
        // Saving needs an image that uses the menu bar (`HostMenuBar.st`).
        let answer = if self.vm.menu_bar() {
            dialogs::save_before(&name, doing)
        } else {
            QuitAnswer::DontSave
        };
        match answer {
            QuitAnswer::Cancel => {}
            QuitAnswer::Save => {
                // The image quits once it has saved.
                self.open_next = next;
                self.vm.post_menu_choice(MenuItem::SaveAndQuit);
                self.events += 1;
            }
            QuitAnswer::DontSave => {
                self.open_next = next;
                self.stop(el, Ok(None));
            }
        }
    }

    fn stop(&mut self, el: &ActiveEventLoop, result: Result<Option<Stop>, VmError>) {
        self.result.get_or_insert(result);
        el.exit();
    }

    /// Posts the mouse point still waiting, and answers how many input
    /// events were posted since the last call.
    fn read_input(&mut self) -> u32 {
        self.flush_move();
        std::mem::take(&mut self.events)
    }

    /// The hot spot of the native cursor, or (0, 0) without one.
    fn hot_spot(&self) -> (i32, i32) {
        match self.cursor_show {
            CursorShow::Native(h) => h,
            _ => (0, 0),
        }
    }

    /// Reports the pointer to the image: its tip minus the cursor's hot
    /// spot, which is where the image places the cursor's top-left corner.
    /// Posted at once unless the image has left much input unread.
    fn report_mouse(&mut self) {
        let Some((x, y)) = self.live.pointer else {
            return;
        };
        let (hx, hy) = self.hot_spot();
        let at = (x.floor() as i32 - hx, y.floor() as i32 - hy);
        if at == self.reported.mouse && self.pending_move.is_none() {
            return;
        }
        self.pending_move = Some(at);
        if self.vm.input_queue_len() < MOVE_BACKLOG {
            self.flush_move();
        }
    }

    fn flush_move(&mut self) {
        if let Some(at) = self.pending_move.take() {
            if at != self.reported.mouse {
                self.reported.mouse = at;
                self.vm.mouse_moved(at.0, at.1);
                self.events += 1;
            }
        }
    }

    /// Posts the changes in the buttons and the control key. Option (Alt)
    /// or Command (Super) with the left button make it yellow or blue.
    fn report_buttons(&mut self) {
        // The image must see a press where it happened.
        self.flush_move();
        let live = &self.live;
        let alt = live.modifiers.alt_key();
        let cmd = live.modifiers.super_key();
        let now = Buttons {
            red: live.left && !alt && !cmd,
            yellow: live.right || (live.left && alt),
            blue: live.middle || (live.left && cmd),
        };
        let ctrl = live.modifiers.control_key();
        let state = &mut self.reported;
        for (was, is, button) in [
            (state.buttons.red, now.red, MouseButton::Red),
            (state.buttons.yellow, now.yellow, MouseButton::Yellow),
            (state.buttons.blue, now.blue, MouseButton::Blue),
        ] {
            if was != is {
                self.vm.mouse_button(button, is);
                self.events += 1;
            }
        }
        state.buttons = now;
        if ctrl != state.control {
            self.vm.key_code(io::KEY_CONTROL, ctrl);
            state.control = ctrl;
            self.events += 1;
        }
    }

    /// Shows the image's cursor: natively while it follows the mouse,
    /// otherwise drawn into the display. Also moves the pointer where the
    /// image moved the cursor.
    fn update_cursor(&mut self, el: &ActiveEventLoop) {
        let Some(main) = self.view.as_ref().map(|v| v.window.clone()) else {
            return;
        };
        // The image's cursor shows in every window that feeds its input.
        let mut windows = vec![main.clone()];
        windows.extend(self.extras.input_windows(self.vm));
        let bits = self.vm.cursor().map(|c| c.bits.to_vec());
        let offset = self.vm.cursor_offset();
        let linked = self.vm.cursor_linked();
        let made_for = bits.clone().map(|b| (b, offset, linked));
        if made_for != self.cursor_made_for || self.cursor_show == CursorShow::Unset {
            let show = match bits {
                None => CursorShow::Arrow,
                Some(_) if !linked => CursorShow::Software,
                Some(bits) => {
                    let hot = hot_spot_for(offset);
                    let key = (bits, hot);
                    let cursor = match self.native_cursors.get(&key) {
                        Some(c) => Some(c.clone()),
                        None => {
                            let made = native_cursor(el, &key.0, hot, self.scale);
                            if let Some(c) = &made {
                                if self.native_cursors.len() >= MAX_CURSORS {
                                    self.native_cursors.clear();
                                }
                                self.native_cursors.insert(key, c.clone());
                            }
                            made
                        }
                    };
                    match cursor {
                        Some(c) => {
                            for window in &windows {
                                window.set_cursor(c.clone());
                            }
                            CursorShow::Native(hot)
                        }
                        None => CursorShow::Software,
                    }
                }
            };
            for window in &windows {
                match show {
                    CursorShow::Arrow => {
                        window.set_cursor(CursorIcon::Default);
                        window.set_cursor_visible(true);
                    }
                    CursorShow::Native(_) => window.set_cursor_visible(true),
                    _ => window.set_cursor_visible(false),
                }
            }
            self.cursor_show = show;
            self.cursor_made_for = made_for;
            // The hot spot may have changed, and with it the mouse point.
            self.report_mouse();
        }
        if let Some((x, y)) = self.vm.take_cursor_moved() {
            if let CursorShow::Native((hx, hy)) = self.cursor_show {
                // The middle of the display pixel under the hot spot.
                let tip = ((x + hx) as f64 + 0.5, (y + hy) as f64 + 0.5);
                // In the key window, whose form the image draws in.
                let main_size = main.inner_size();
                let (window, (sw, sh), size) = self
                    .focus
                    .filter(|&f| f != main.id())
                    .and_then(|f| self.extras.input_window(self.vm, f))
                    .unwrap_or((main, self.size, main_size));
                let physical = PhysicalPosition::new(
                    tip.0 * f64::from(size.width) / sw as f64,
                    tip.1 * f64::from(size.height) / sh as f64,
                );
                if window.set_cursor_position(physical).is_ok() {
                    self.live.pointer = Some(tip);
                    // The VM already has the new mouse point.
                    self.reported.mouse = (x, y);
                    self.pending_move = None;
                }
            }
        }
    }

    /// Advances the frame loop after a pump that brought `events` input
    /// events, and tells `winit` when to call again.
    fn advance(&mut self, el: &ActiveEventLoop, events: u32) -> Result<(), VmError> {
        match std::mem::replace(&mut self.step, Step::Start) {
            Step::Start => {
                self.carried += events;
                self.start_frame(el)?;
            }
            Step::Draw(mut p) => {
                // Input read here reaches the image now and is handled next
                // frame.
                p.frame.events += events;
                self.draw(el, p)?;
            }
            Step::Presented(p) => {
                // The present's pump: hand over what it brought.
                self.carried = events;
                if p.frame.idle && events == 0 {
                    let mut deadline = p.frame_start + FRAME;
                    if let Some(ms) = self.vm.timer_due_in() {
                        deadline = deadline.min(p.presented + Duration::from_millis(ms as u64));
                    }
                    self.sleep(el, p, deadline);
                    return Ok(());
                }
                self.end_frame(p, false);
                self.start_frame(el)?;
            }
            Step::Sleep(p, deadline) => {
                // When idle, wait out the rest of the frame, but start the
                // next frame as soon as there is input, so the image sees it
                // at once.
                self.carried = events;
                if events == 0 && Instant::now() < deadline {
                    self.sleep(el, p, deadline);
                    return Ok(());
                }
                self.end_frame(p, true);
                self.start_frame(el)?;
            }
        }
        el.set_control_flow(ControlFlow::Poll);
        Ok(())
    }

    fn sleep(&mut self, el: &ActiveEventLoop, p: Pending, deadline: Instant) {
        self.step = Step::Sleep(p, deadline);
        el.set_control_flow(ControlFlow::WaitUntil(deadline));
    }

    /// Records a finished frame in the trace. `slept` tells whether the
    /// window slept after presenting it.
    fn end_frame(&mut self, mut p: Pending, slept: bool) {
        if slept {
            p.frame.sleep = p.presented.elapsed();
        }
        if let Some(t) = self.trace.as_mut() {
            t.frame(&p.frame, p.frame_start, p.pumped, p.presented);
        }
    }

    /// Runs Smalltalk until the slice is used up or the image is idle, then
    /// draws now or after the next pump.
    fn start_frame(&mut self, el: &ActiveEventLoop) -> Result<(), VmError> {
        let frame_start = Instant::now();
        let mut frame = Frame {
            input_age: frame_start.saturating_duration_since(self.last_pump),
            events: std::mem::take(&mut self.carried),
            ..Frame::default()
        };
        let pumped = self.last_pump;

        let bytecodes_before = self.vm.bytecodes_executed;
        while frame_start.elapsed() < RUN_SLICE {
            match self.vm.run(Some(CHUNK))? {
                Stop::BudgetExhausted => {}
                stop => {
                    self.stop(el, Ok(Some(stop)));
                    return Ok(());
                }
            }
            if self.vm.is_idle() {
                frame.idle = true;
                break;
            }
        }
        frame.run = frame_start.elapsed();
        frame.bytecodes = self.vm.bytecodes_executed - bytecodes_before;
        // A pop-up menu took the button's release, and the VM reported it
        // to the image: forget the buttons too.
        #[cfg(target_os = "macos")]
        if crate::popup::take_shown() {
            self.live.left = false;
            self.live.middle = false;
            self.live.right = false;
            self.reported.buttons = Buttons {
                red: false,
                yellow: false,
                blue: false,
            };
        }

        let p = Pending {
            frame,
            frame_start,
            pumped,
            presented: frame_start,
        };
        if p.frame.run >= FRESH_INPUT_AFTER {
            // Pump the events again first, so that the cursor is drawn where
            // the mouse is now.
            self.step = Step::Draw(p);
            Ok(())
        } else {
            self.draw(el, p)
        }
    }

    /// Redraws the window when the image drew on the display, the cursor
    /// moved or changed, and at least every REDRAW_EVERY in case the image
    /// changed the display bits without BitBlt.
    fn draw(&mut self, el: &ActiveEventLoop, mut p: Pending) -> Result<(), VmError> {
        let Some(extent) = self.vm.display().map(|d| (d.width, d.height)) else {
            self.step = Step::Start;
            return Ok(());
        };
        let mut redraw =
            self.vm.take_display_changed() || self.last_redraw.elapsed() >= REDRAW_EVERY;
        if extent != self.size {
            self.size = extent;
            self.view = None;
            self.view = Some(open(el, extent, self.scale).map_err(VmError::Fatal)?);
            // The new window opened hidden.
            self.display_hidden = None;
            self.show_display_at = Instant::now() + SHOW_DISPLAY_AFTER;
            self.pixels = vec![WHITE; extent.0 * extent.1];
            self.cursor_show = CursorShow::Unset;
            redraw = true;
        }
        let opened = self
            .extras
            .sync(el, self.vm, self.scale)
            .map_err(VmError::Fatal)?;
        if let Some(f) = self.focus {
            if f != self.view.as_ref().map_or(f, |v| v.window.id())
                && self.extras.input_window(self.vm, f).is_none()
            {
                // The key window closed; the window system names the next.
                self.focus = None;
            }
        }
        if let Some(id) = opened {
            // The new window gets the image's cursor, and is the key window
            // as the image sees it.
            self.cursor_show = CursorShow::Unset;
            if self.extras.input_window(self.vm, id).is_some() {
                self.focus_changed(id, true);
            }
        }
        self.sync_display_window();
        #[cfg(target_os = "macos")]
        self.mac_windows();
        self.update_cursor(el);
        // Only a cursor drawn into the display needs a redraw when it
        // moves or changes.
        let cursor_now = if self.cursor_show == CursorShow::Software {
            (
                self.vm.cursor_location(),
                self.vm
                    .cursor()
                    .map(|c| c.bits.to_vec())
                    .unwrap_or_default(),
            )
        } else {
            ((0, 0), Vec::new())
        };
        if cursor_now != self.last_cursor {
            self.last_cursor = cursor_now;
            redraw = true;
        }
        p.frame.redraw = redraw;
        let present_start = if redraw {
            self.last_redraw = Instant::now();
            self.render();
            let present_start = Instant::now();
            p.frame.convert = present_start - self.last_redraw;
            self.present()?;
            present_start
        } else {
            Instant::now()
        };
        p.presented = Instant::now();
        p.frame.present = p.presented - present_start;
        self.step = Step::Presented(p);
        Ok(())
    }

    /// Converts the display into `pixels` and, when the cursor is not
    /// native, draws it on top: its 1 bits black, top-left at the cursor
    /// location.
    fn render(&mut self) {
        let (width, height) = self.size;
        let Some(display) = self.vm.display() else {
            return;
        };
        let raster = display.raster();
        for y in 0..height {
            let line = &display.bits[y * raster..(y + 1) * raster];
            let out = &mut self.pixels[y * width..(y + 1) * width];
            for (x, p) in out.iter_mut().enumerate() {
                *p = if (line[x / 16] >> (15 - x % 16)) & 1 == 1 {
                    BLACK
                } else {
                    WHITE
                };
            }
        }
        if self.cursor_show != CursorShow::Software {
            return;
        }
        if let Some(cursor) = self.vm.cursor() {
            let (cx, cy) = self.vm.cursor_location();
            for y in 0..cursor.height {
                for x in 0..cursor.width {
                    let (px, py) = (cx + x as i32, cy + y as i32);
                    if cursor.pixel(x, y)
                        && (0..width as i32).contains(&px)
                        && (0..height as i32).contains(&py)
                    {
                        self.pixels[py as usize * width + px as usize] = BLACK;
                    }
                }
            }
        }
    }

    /// Shows `pixels`, scaled to fill the window; smoothed (`smooth.rs`)
    /// at the whole number of physical pixels per display pixel that fits,
    /// if the Smalltalk windows are.
    fn present(&mut self) -> Result<(), VmError> {
        let Some(view) = self.view.as_mut() else {
            return Ok(());
        };
        let PhysicalSize { width, height } = view.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            // Minimised: nothing to show.
            return Ok(());
        };
        let fail =
            |e: softbuffer::SoftBufferError| VmError::Fatal(format!("cannot update window: {e}"));
        if view.surface_size != (width, height) {
            view.surface.resize(w, h).map_err(fail)?;
            view.surface_size = (width, height);
        }
        let mut buffer = view.surface.buffer_mut().map_err(fail)?;
        let (sw, sh) = self.size;
        if self.extras.smooth() && sw > 0 && sh > 0 {
            let per = (width as usize / sw).min(height as usize / sh).max(1);
            let bits: Vec<bool> = self.pixels.iter().map(|&p| p == BLACK).collect();
            let colours: Vec<u32> = crate::smooth::smooth(&bits, sw, sh, per)
                .into_iter()
                .map(crate::smooth::colour)
                .collect();
            scale_into(
                &colours,
                sw * per,
                sh * per,
                &mut buffer,
                width as usize,
                height as usize,
            );
        } else {
            scale_into(
                &self.pixels,
                sw,
                sh,
                &mut buffer,
                width as usize,
                height as usize,
            );
        }
        view.window.pre_present_notify();
        buffer.present().map_err(fail)
    }

    /// Whether mouse events from window `id` reach the image: only those of
    /// the key window once the image shows windows of its own, so that the
    /// mouse point is always in the coordinates of the form the image
    /// draws in.
    fn takes_mouse(&self, id: WindowId) -> bool {
        match self.focus {
            Some(focus) => focus == id,
            None => !self.extras.any_input(self.vm),
        }
    }

    /// A window became the key window or stopped being it. A press in a
    /// window also makes it the key window here, in case the window system
    /// reports the press before the focus.
    fn focus_changed(&mut self, id: WindowId, active: bool) {
        if active {
            if self.focus != Some(id) {
                self.focus = Some(id);
                // Take the pointer from where it was last seen in that
                // window.
                if let Some((at, form)) = self.hover.filter(|h| h.0 == id).map(|h| (h.1, h.2)) {
                    self.live.pointer = Some(at_form(at, form));
                    self.report_mouse();
                }
            }
        } else if self.focus == Some(id) {
            self.focus = None;
            // Buttons held when the window lost the focus never get their
            // release.
            if self.live.left || self.live.middle || self.live.right {
                self.live.left = false;
                self.live.middle = false;
                self.live.right = false;
                self.report_buttons();
            }
        }
    }

    /// Reports a mouse or keyboard event of a window that feeds the
    /// image's input; `form` is the size of the form it shows and `size`
    /// the size, in physical pixels, the form fills. Answers false for other
    /// events.
    fn input_event(
        &mut self,
        id: WindowId,
        size: PhysicalSize<u32>,
        form: (usize, usize),
        event: &WindowEvent,
    ) -> bool {
        match event {
            WindowEvent::CursorMoved { position, .. } => {
                self.hover = Some((id, (*position, size), form));
                if self.takes_mouse(id) {
                    self.live.pointer = Some(to_display(*position, size, form));
                    self.report_mouse();
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let down = *state == ElementState::Pressed;
                if down && self.focus != Some(id) && self.extras.any_input(self.vm) {
                    self.focus_changed(id, true);
                }
                if down && !self.takes_mouse(id) {
                    return true;
                }
                match button {
                    winit::event::MouseButton::Left => self.live.left = down,
                    winit::event::MouseButton::Middle => self.live.middle = down,
                    winit::event::MouseButton::Right => self.live.right = down,
                    _ => return true,
                }
                self.report_buttons();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if !self.takes_mouse(id) {
                    return true;
                }
                let pixels = scroll_pixels(*delta, size, form);
                let total = self.scroll_rest + pixels;
                let whole = total.trunc();
                self.scroll_rest = total - whole;
                if whole != 0.0 {
                    self.vm.scroll_wheel(whole as i32);
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => {
                self.live.modifiers = modifiers.state();
                self.report_buttons();
            }
            WindowEvent::KeyboardInput { event, .. } => {
                if event.state == ElementState::Pressed {
                    self.key_pressed(event);
                }
            }
            _ => return false,
        }
        true
    }

    fn key_pressed(&mut self, event: &KeyEvent) {
        let ctrl = self.live.modifiers.control_key();
        let code = match &event.logical_key {
            Key::Named(NamedKey::Backspace) => Some(8),
            Key::Named(NamedKey::Tab) => Some(9),
            Key::Named(NamedKey::Enter) => Some(13),
            Key::Named(NamedKey::Escape) => Some(27),
            Key::Named(NamedKey::Delete) => Some(127),
            // With control held the image maps the plain letter itself
            // (InputSensor's keyboard table); text input does not report
            // control characters.
            _ if ctrl => letter(event.physical_key),
            // Command-C, -X and -V, once the image asked for them
            // (`smalltalk/HostClipboard.st`): copy, cut and paste.
            _ if self.live.modifiers.super_key() && self.vm.command_keys() => {
                command_key(event.physical_key)
            }
            _ => None,
        };
        let mut typed = Vec::new();
        if let Some(c) = code {
            typed.push(c);
        } else if !ctrl && !self.live.modifiers.super_key() {
            // Command with a key does nothing yet (the clipboard keys come
            // with part 2 of the design note).
            if let Some(text) = &event.text {
                typed.extend(
                    text.chars()
                        .filter(|c| (' '..='~').contains(c))
                        .map(|c| c as u8),
                );
            }
        }
        if !typed.is_empty() {
            self.flush_move();
        }
        for c in typed {
            self.vm.type_char(c);
            self.events += 1;
        }
    }
}

impl ApplicationHandler for App<'_> {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.view.is_none() && self.result.is_none() {
            match open(el, self.size, self.scale) {
                Ok(view) => self.view = Some(view),
                Err(e) => self.stop(el, Err(VmError::Fatal(e))),
            }
            if self.usable.is_none() {
                self.usable = usable_area(el);
                self.apply_window_size();
            }
            #[cfg(target_os = "macos")]
            crate::dialogs::set_app_icon();
            #[cfg(target_os = "macos")]
            if self.menu_bar.is_none() {
                match crate::menubar::MenuBar::install(self.proxy.clone(), self.extras.smooth()) {
                    Ok(m) => {
                        self.menu_bar = Some(m);
                        self.vm.set_has_menu_bar(true);
                    }
                    Err(e) => {
                        eprintln!("st80: {e}");
                        // The display window, with its screen menu, stays.
                        self.vm.set_has_menu_bar(false);
                    }
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let Some(main) = self.view.as_ref().map(|v| v.window.clone()) else {
            return;
        };
        let is_main = id == main.id();
        if let WindowEvent::Focused(active) = event {
            self.focus_changed(id, active);
            if is_main {
                self.vm.post_display_focus(active);
                if active && !self.main_focused {
                    // macOS activates the application, and brings the
                    // display window to the front, only after the image may
                    // have opened its windows: bring the last of them back
                    // in front of it.
                    self.main_focused = true;
                    if let Some(w) = self.extras.input_windows(self.vm).last() {
                        w.focus_window();
                    }
                }
            }
        }
        // The display window, and host windows that feed the image's input
        // (primitive 176), report their mouse and keys as input words.
        let input = if is_main {
            let size = main.inner_size();
            Some((main, self.size, size))
        } else {
            self.extras.input_window(self.vm, id)
        };
        if let Some((_, form, size)) = input {
            if self.input_event(id, size, form, &event) {
                return;
            }
        }
        match self.extras.window_event(self.vm, id, &event) {
            Ok(true) => return,
            Ok(false) => {}
            Err(e) => return self.stop(el, Err(VmError::Fatal(e))),
        }
        if !is_main {
            return;
        }
        match event {
            WindowEvent::CloseRequested => self.stop(el, Ok(None)),
            WindowEvent::RedrawRequested => {
                // The window system wants the window's contents again (it was
                // shown or uncovered): show the last picture.
                if let Err(e) = self.present() {
                    self.stop(el, Err(e));
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        if self.result.is_some() {
            el.exit();
            return;
        }
        if self.view.is_none() {
            return;
        }
        self.last_pump = Instant::now();
        #[cfg(target_os = "macos")]
        {
            self.take_menu_choices(el);
            self.take_opened_files(el);
        }
        self.sync_settings();
        let events = self.read_input();
        if let Err(e) = self.advance(el, events) {
            self.stop(el, Err(e));
        }
        if self.result.is_some() {
            el.exit();
        }
    }
}

/// Display pixels the contents move for one step of a scroll wheel
/// (`MouseScrollDelta::LineDelta`): three lines of the usual 16-pixel text.
/// Trackpads report pixels instead.
const SCROLL_LINE_PIXELS: f64 = 48.0;

/// Converts scroll movement to display pixels, positive when the contents
/// should move down (to show what is above), as winit reports it. Pixel
/// deltas are in the window's physical pixels.
fn scroll_pixels(
    delta: MouseScrollDelta,
    window: PhysicalSize<u32>,
    (_, height): (usize, usize),
) -> f64 {
    match delta {
        MouseScrollDelta::LineDelta(_, lines) => f64::from(lines) * SCROLL_LINE_PIXELS,
        MouseScrollDelta::PixelDelta(at) => at.y * height as f64 / f64::from(window.height.max(1)),
    }
}

/// Converts a pointer position in the window's physical pixels to display
/// pixels, fractional, clamped to the display.
fn to_display(
    position: PhysicalPosition<f64>,
    window: PhysicalSize<u32>,
    (width, height): (usize, usize),
) -> (f64, f64) {
    let axis = |at: f64, window: u32, display: usize| {
        let scaled = at * display as f64 / f64::from(window.max(1));
        // Just inside the last pixel at the far edge.
        scaled.clamp(0.0, display.max(1) as f64 - 1e-6)
    };
    (
        axis(position.x, window.width, width),
        axis(position.y, window.height, height),
    )
}

/// The native hot spot for a cursor `offset`: minus the offset, kept
/// inside the 16x16 form as the host requires.
fn hot_spot_for((x, y): (i32, i32)) -> (i32, i32) {
    let max = CURSOR_SIZE as i32 - 1;
    ((-x).clamp(0, max), (-y).clamp(0, max))
}

/// The RGBA pixels of a native cursor for a 16x16 cursor form, each pixel
/// repeated `scale` times so that it matches the display's pixels: 1 bits
/// black, 0 bits transparent.
fn cursor_rgba(bits: &[u16], scale: usize) -> Vec<u8> {
    let side = CURSOR_SIZE * scale;
    let mut rgba = vec![0u8; side * side * 4];
    for y in 0..side {
        let word = bits.get(y / scale).copied().unwrap_or(0);
        for x in 0..side {
            if (word >> (15 - x / scale)) & 1 == 1 {
                rgba[(y * side + x) * 4 + 3] = 0xFF;
            }
        }
    }
    rgba
}

/// Makes a native cursor, or `None` if the host refuses the image. The hot
/// spot is the middle of the hot spot's display pixel.
fn native_cursor(
    el: &ActiveEventLoop,
    bits: &[u16],
    (hx, hy): (i32, i32),
    scale: usize,
) -> Option<CustomCursor> {
    let side = (CURSOR_SIZE * scale) as u16;
    let s = scale as i32;
    let source = CustomCursor::from_rgba(
        cursor_rgba(bits, scale),
        side,
        side,
        (hx * s + s / 2) as u16,
        (hy * s + s / 2) as u16,
    )
    .ok()?;
    Some(el.create_custom_cursor(source))
}

/// Scales `src` (`width` x `height`) into `dst` (`dst_width` x
/// `dst_height`), each pixel repeated as often as it fits (nearest
/// neighbour), so the 1-bit display stays sharp on Retina screens.
pub(crate) fn scale_into(
    src: &[u32],
    width: usize,
    height: usize,
    dst: &mut [u32],
    dst_width: usize,
    dst_height: usize,
) {
    if width == 0 || height == 0 {
        dst.fill(WHITE);
        return;
    }
    let columns: Vec<usize> = (0..dst_width).map(|x| x * width / dst_width).collect();
    let mut previous = usize::MAX;
    for y in 0..dst_height {
        let sy = y * height / dst_height;
        let (done, rest) = dst.split_at_mut(y * dst_width);
        let row = &mut rest[..dst_width];
        if sy == previous {
            row.copy_from_slice(&done[(y - 1) * dst_width..]);
        } else {
            let line = &src[sy * width..(sy + 1) * width];
            for (out, &sx) in row.iter_mut().zip(&columns) {
                *out = line[sx];
            }
        }
        previous = sy;
    }
}

/// The key code the image gets for Command with `key`. The image's keyboard
/// map (`InputSensor`'s `DefaultKeyboardMap`, the Alto keyboard) already
/// turns code 127 into its Cut character and code 10 into Paste;
/// `HostClipboard.st` maps code 2 to a copy character of its own.
fn command_key(key: PhysicalKey) -> Option<u8> {
    match key {
        PhysicalKey::Code(KeyCode::KeyC) => Some(COPY_CODE),
        PhysicalKey::Code(KeyCode::KeyX) => Some(CUT_CODE),
        PhysicalKey::Code(KeyCode::KeyV) => Some(PASTE_CODE),
        _ => None,
    }
}

const COPY_CODE: u8 = 2;
const CUT_CODE: u8 = 127;
const PASTE_CODE: u8 = 10;

fn letter(key: PhysicalKey) -> Option<u8> {
    use KeyCode::*;
    let keys = [
        KeyA, KeyB, KeyC, KeyD, KeyE, KeyF, KeyG, KeyH, KeyI, KeyJ, KeyK, KeyL, KeyM, KeyN, KeyO,
        KeyP, KeyQ, KeyR, KeyS, KeyT, KeyU, KeyV, KeyW, KeyX, KeyY, KeyZ,
    ];
    let PhysicalKey::Code(code) = key else {
        return None;
    };
    keys.iter().position(|&k| k == code).map(|i| b'a' + i as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scroll_steps_and_pixels_become_display_pixels() {
        let window = PhysicalSize::new(1280, 960);
        let display = (640, 480);
        let line = scroll_pixels(MouseScrollDelta::LineDelta(0.0, -1.0), window, display);
        assert_eq!(line, -SCROLL_LINE_PIXELS);
        let at = PhysicalPosition::new(0.0, 30.0);
        let pixels = scroll_pixels(MouseScrollDelta::PixelDelta(at), window, display);
        assert_eq!(pixels, 15.0, "half, as the window is twice the display");
    }

    #[test]
    fn scaling_repeats_pixels() {
        let src = [1, 2, 3, 4];
        let mut dst = [0; 16];
        scale_into(&src, 2, 2, &mut dst, 4, 4);
        assert_eq!(dst, [1, 1, 2, 2, 1, 1, 2, 2, 3, 3, 4, 4, 3, 3, 4, 4]);
        let mut same = [0; 4];
        scale_into(&src, 2, 2, &mut same, 2, 2);
        assert_eq!(same, src);
    }

    #[test]
    fn scaling_to_an_uneven_size_fills_the_window() {
        let src = [1, 2, 3];
        let mut dst = [0; 5];
        scale_into(&src, 3, 1, &mut dst, 5, 1);
        assert_eq!(dst, [1, 1, 2, 2, 3]);
    }

    #[test]
    fn pointer_positions_map_to_display_pixels() {
        // A 640x480 display at scale 2 on a Retina screen: 4 physical
        // pixels per display pixel.
        let window = PhysicalSize::new(2560, 1920);
        let at = |x, y| {
            let (x, y) = to_display(PhysicalPosition::new(x, y), window, (640, 480));
            (x.floor() as i32, y.floor() as i32)
        };
        assert_eq!(at(0.0, 0.0), (0, 0));
        assert_eq!(at(7.9, 4.0), (1, 1));
        assert_eq!(at(2559.5, 1919.5), (639, 479));
        assert_eq!(at(-10.0, 5000.0), (0, 479), "clamped to the display");
    }

    #[test]
    fn hot_spot_is_minus_the_offset_inside_the_form() {
        assert_eq!(hot_spot_for((0, 0)), (0, 0));
        assert_eq!(hot_spot_for((-7, -7)), (7, 7));
        assert_eq!(hot_spot_for((-20, 3)), (15, 0));
    }

    #[test]
    fn cursor_pixels_are_black_or_transparent_and_scaled() {
        let mut bits = [0u16; 16];
        bits[0] = 0x8000; // top-left pixel
        bits[15] = 0x0001; // bottom-right pixel
        let rgba = cursor_rgba(&bits, 2);
        assert_eq!(rgba.len(), 32 * 32 * 4);
        let alpha = |x: usize, y: usize| rgba[(y * 32 + x) * 4 + 3];
        for (x, y) in [(0, 0), (1, 0), (0, 1), (1, 1), (30, 30), (31, 31)] {
            assert_eq!(alpha(x, y), 0xFF, "({x}, {y})");
        }
        assert_eq!(alpha(2, 0), 0);
        assert_eq!(alpha(29, 31), 0);
        assert!(rgba.chunks(4).all(|p| p[..3] == [0, 0, 0]));
    }

    #[test]
    fn control_letters() {
        assert_eq!(letter(PhysicalKey::Code(KeyCode::KeyA)), Some(b'a'));
        assert_eq!(letter(PhysicalKey::Code(KeyCode::KeyZ)), Some(b'z'));
        assert_eq!(letter(PhysicalKey::Code(KeyCode::Digit1)), None);
    }

    #[test]
    fn images_are_saved_only_next_to_their_files() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        assert_eq!(image_name_in(&dir, &dir.join("work.im")), Ok("work".into()));
        assert_eq!(image_name_in(&dir, &dir.join("work")), Ok("work".into()));
        assert!(image_name_in(&dir, &dir.join("my work.im")).is_err());
        assert!(image_name_in(&dir, &dir.join(".im")).is_err());
        let elsewhere = dir
            .parent()
            .unwrap_or(&dir)
            .join("nowhere-st80")
            .join("w.im");
        assert!(image_name_in(&dir, &elsewhere).is_err());
    }

    #[test]
    fn command_keys() {
        assert_eq!(command_key(PhysicalKey::Code(KeyCode::KeyC)), Some(2));
        assert_eq!(command_key(PhysicalKey::Code(KeyCode::KeyX)), Some(127));
        assert_eq!(command_key(PhysicalKey::Code(KeyCode::KeyV)), Some(10));
        assert_eq!(command_key(PhysicalKey::Code(KeyCode::KeyQ)), None);
    }
}
