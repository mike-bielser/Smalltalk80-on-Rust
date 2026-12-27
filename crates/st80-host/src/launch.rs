//! Starting the application, and images opened from Finder (macOS).
//!
//! Double-clicking an image in Finder, dropping one on the Dock icon, or
//! `open -a st80 file.im` does not give the program its path as an
//! argument: AppKit hands it to the application delegate's
//! `application:openURLs:`. The delegate is winit's own, which
//! NSApplication must keep (winit stops the program if another one takes
//! its place), and it has no such method; so this module adds
//! `application:openURLs:` to the delegate's class at run time. The method
//! keeps the paths and wakes the event loop.
//!
//! At launch the paths arrive while AppKit finishes launching, before an
//! image is loaded, so [`Launch::start`] runs the event loop briefly to
//! collect them. Later ones go to the running window (`window.rs`), which
//! treats them as the Image menu's Open Image.
//!
//! On other systems there is no delegate and no paths arrive.

use std::path::PathBuf;
use winit::event_loop::EventLoop;

/// The event loop, made before the image is loaded.
pub struct Launch {
    pub(crate) event_loop: EventLoop<()>,
}

impl Launch {
    /// Makes the event loop, and on a Mac lets AppKit finish launching:
    /// answers the images Finder asked to open, in order (empty when
    /// started from a terminal or without a file).
    pub fn start() -> Result<(Launch, Vec<PathBuf>), String> {
        let event_loop = crate::window::event_loop()?;
        #[cfg(target_os = "macos")]
        let opened = mac::finish_launching(event_loop)?;
        #[cfg(not(target_os = "macos"))]
        let opened = (event_loop, Vec::new());
        let (event_loop, paths) = opened;
        Ok((Launch { event_loop }, paths))
    }
}

#[cfg(target_os = "macos")]
pub(crate) use mac::{install, set_proxy, take_opened};

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod mac {
    use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::NSApplication;
    use objc2_foundation::{NSArray, NSURL};
    use std::cell::{Cell, RefCell};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};
    use winit::application::ApplicationHandler;
    use winit::event::{StartCause, WindowEvent};
    use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
    use winit::platform::run_on_demand::EventLoopExtRunOnDemand;
    use winit::window::WindowId;

    /// How long to wait at launch, once AppKit has finished launching, for
    /// files to open, in case they come after `applicationDidFinishLaunching:`.
    const LAUNCH_WAIT: Duration = Duration::from_millis(150);

    thread_local! {
        /// Whether the method was added.
        static INSTALLED: Cell<bool> = const { Cell::new(false) };
        /// Files opened and not yet taken.
        static OPENED: RefCell<Vec<PathBuf>> = const { RefCell::new(Vec::new()) };
        /// Wakes the event loop when a file comes in.
        static PROXY: RefCell<Option<EventLoopProxy<()>>> = const { RefCell::new(None) };
    }

    /// `application:openURLs:`, added to the delegate's class.
    unsafe extern "C-unwind" fn open_urls(
        _this: *mut AnyObject,
        _cmd: Sel,
        _application: *mut AnyObject,
        urls: *mut NSArray<NSURL>,
    ) {
        // SAFETY: AppKit passes an NSArray of NSURLs, or nil.
        let Some(urls) = (unsafe { urls.as_ref() }) else {
            return;
        };
        let paths: Vec<PathBuf> = urls
            .iter()
            .filter(|url| url.isFileURL())
            .filter_map(|url| url.path())
            .map(|path| PathBuf::from(path.to_string()))
            .collect();
        if paths.is_empty() {
            return;
        }
        OPENED.with(|o| o.borrow_mut().extend(paths));
        PROXY.with(|p| {
            if let Some(proxy) = &*p.borrow() {
                let _ = proxy.send_event(());
            }
        });
    }

    /// Adds `application:openURLs:` to the class of the application's
    /// delegate, once. Call after the event loop is made, which registers
    /// winit's delegate.
    pub(crate) fn install() {
        if INSTALLED.with(Cell::get) {
            return;
        }
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else {
            eprintln!("st80: no application delegate: images opened from Finder are ignored");
            return;
        };
        INSTALLED.with(|i| i.set(true));
        let object: &AnyObject = delegate.as_ref();
        let class = object.class();
        let selector = sel!(application:openURLs:);
        if class.instance_method(selector).is_some() {
            return;
        }
        type OpenUrls =
            unsafe extern "C-unwind" fn(*mut AnyObject, Sel, *mut AnyObject, *mut NSArray<NSURL>);
        // SAFETY: the method's types are "v@:@@" (no result; self, _cmd and
        // two objects), as `open_urls` takes them; the class is a
        // registered class, and the method is added once, on the main
        // thread, before AppKit can send it.
        let added = unsafe {
            let imp: Imp = std::mem::transmute::<OpenUrls, Imp>(open_urls);
            objc2::ffi::class_addMethod(
                class as *const AnyClass as *mut AnyClass,
                selector,
                imp,
                c"v@:@@".as_ptr(),
            )
        };
        if !added.as_bool() {
            eprintln!("st80: cannot receive images opened from Finder");
        }
    }

    /// The event loop to wake when a file comes in.
    pub(crate) fn set_proxy(proxy: EventLoopProxy<()>) {
        PROXY.with(|p| *p.borrow_mut() = Some(proxy));
    }

    /// Images opened from Finder since the last call.
    pub(crate) fn take_opened() -> Vec<PathBuf> {
        OPENED.with(|o| std::mem::take(&mut *o.borrow_mut()))
    }

    /// Runs the event loop until AppKit has finished launching and a moment
    /// more, and answers the files it was asked to open meanwhile.
    pub(super) fn finish_launching(
        mut event_loop: EventLoop<()>,
    ) -> Result<(EventLoop<()>, Vec<PathBuf>), String> {
        install();
        crate::dialogs::set_app_icon();
        let mut starter = Starter { until: None };
        event_loop
            .run_app_on_demand(&mut starter)
            .map_err(|e| format!("cannot start the application: {e}"))?;
        Ok((event_loop, take_opened()))
    }

    /// Waits for the end of the launch.
    struct Starter {
        until: Option<Instant>,
    }

    impl ApplicationHandler for Starter {
        fn new_events(&mut self, el: &ActiveEventLoop, cause: StartCause) {
            if let StartCause::Init = cause {
                let until = Instant::now() + LAUNCH_WAIT;
                self.until = Some(until);
                el.set_control_flow(ControlFlow::WaitUntil(until));
            }
        }

        fn resumed(&mut self, _el: &ActiveEventLoop) {}

        fn user_event(&mut self, el: &ActiveEventLoop, _event: ()) {
            // A file came in: no need to wait longer.
            el.exit();
        }

        fn about_to_wait(&mut self, el: &ActiveEventLoop) {
            let opened = OPENED.with(|o| !o.borrow().is_empty());
            if opened || self.until.is_some_and(|t| Instant::now() >= t) {
                el.exit();
            }
        }

        fn window_event(&mut self, _el: &ActiveEventLoop, _id: WindowId, _event: WindowEvent) {}
    }
}
