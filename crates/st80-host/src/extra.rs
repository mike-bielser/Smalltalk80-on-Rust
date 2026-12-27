//! Host windows the image opens besides the display window (primitives
//! 170-176, see `st80_vm::windows`): one native window per form the image
//! shows, with the usual title bar, close button, resizing and full screen.
//!
//! Once a frame, [`Extras::sync`] opens and closes native windows to match
//! the VM's list, updates titles, and redraws the windows whose forms
//! changed. [`Extras::window_event`] turns a native window's events into
//! `st80_vm::WindowEvent`s for the image. The image draws; this module only
//! reads the forms.

use softbuffer::{Context, Surface};
use st80_vm::{Interpreter, WindowEvent as StEvent};
use std::num::NonZeroU32;
use std::rc::Rc;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, MouseButton, WindowEvent};
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::{Key, NamedKey};
use winit::window::{Window, WindowId};

const BLACK: u32 = 0x000000;
const WHITE: u32 = 0xFFFFFF;

/// One native window showing a form of the image.
struct Extra {
    /// The VM's number for the window.
    id: u32,
    window: Rc<Window>,
    // Kept for as long as the surface; softbuffer creates the surface from it.
    _context: Context<Rc<Window>>,
    surface: Surface<Rc<Window>, Rc<Window>>,
    /// The size the surface was last given, in physical pixels.
    surface_size: (u32, u32),
    title: String,
    /// The form as last drawn, one pixel per form pixel.
    pixels: Vec<u32>,
    form_size: (usize, usize),
    /// The inside size last reported to the image, in form pixels.
    reported_size: (i32, i32),
    /// Logical window pixels per form pixel (the display window's scale).
    scale: f64,
    /// The pointer as last reported, in form pixels.
    pointer: (i32, i32),
    /// The form smoothed (`smooth.rs`) at the physical pixels per form
    /// pixel given, while smoothing is on and the form has not changed
    /// since.
    smoothed: Option<(usize, Vec<u32>)>,
}

/// A window that feeds the image's input: the window, the size of its form,
/// and the size in physical pixels the form fills in it.
pub(crate) type InputWindow = (Rc<Window>, (usize, usize), PhysicalSize<u32>);

/// The native windows for the image's host windows.
#[derive(Default)]
pub(crate) struct Extras {
    list: Vec<Extra>,
    /// Windows opened so far, for placing the next one.
    opened: u32,
    /// Whether the forms are shown smoothed (Format menu, Smooth Pixels).
    smooth: bool,
}

impl Extras {
    /// Opens, closes, retitles and redraws native windows to match the
    /// image's host windows. `scale` is the display window's window pixels
    /// per Smalltalk pixel, used for a new window's size.
    pub(crate) fn sync(
        &mut self,
        el: &ActiveEventLoop,
        vm: &mut Interpreter,
        scale: usize,
    ) -> Result<Option<WindowId>, String> {
        let mut opened = None;
        let wanted: Vec<(u32, String)> = vm
            .host_windows()
            .into_iter()
            .map(|w| (w.id, w.title.to_string()))
            .collect();
        // Dropping a window closes it.
        self.list
            .retain(|e| wanted.iter().any(|(id, _)| *id == e.id));
        for (id, title) in wanted {
            let Some(size) = vm.window_form(id).map(|f| (f.width, f.height)) else {
                continue;
            };
            if !self.list.iter().any(|e| e.id == id) {
                let extra = open(el, id, &title, size, scale, self.opened)?;
                self.opened += 1;
                if vm.window_input(id) {
                    extra.window.focus_window();
                }
                opened = Some(extra.window.id());
                self.list.push(extra);
            }
            let Some(extra) = self.list.iter_mut().find(|e| e.id == id) else {
                continue;
            };
            if extra.title != title {
                extra.window.set_title(&title);
                extra.title = title;
            }
            if vm.take_window_changed(id) {
                extra.render(vm);
                extra.present(self.smooth)?;
            }
        }
        Ok(opened)
    }

    /// Whether the forms are shown smoothed.
    pub(crate) fn smooth(&self) -> bool {
        self.smooth
    }

    /// Shows the forms smoothed or as they are, redrawing every window.
    pub(crate) fn set_smooth(&mut self, on: bool) {
        if on != self.smooth {
            self.smooth = on;
            for extra in &mut self.list {
                extra.smoothed = None;
                extra.window.request_redraw();
            }
        }
    }

    /// The window `id`, the size of its form and the size in physical
    /// pixels the form fills in it, if it is one of these and feeds the
    /// image's input (primitive 176).
    pub(crate) fn input_window(&self, vm: &Interpreter, id: WindowId) -> Option<InputWindow> {
        let extra = self.list.iter().find(|e| e.window.id() == id)?;
        if !vm.window_input(extra.id) {
            return None;
        }
        let form = vm.window_form(extra.id)?;
        let (w, h) = (form.width, form.height);
        let per = extra.pixels_per_form_pixel();
        let size = PhysicalSize::new((w * per) as u32, (h * per) as u32);
        Some((extra.window.clone(), (w, h), size))
    }

    /// The windows that feed the image's input.
    pub(crate) fn input_windows(&self, vm: &Interpreter) -> Vec<Rc<Window>> {
        self.list
            .iter()
            .filter(|e| vm.window_input(e.id))
            .map(|e| e.window.clone())
            .collect()
    }

    /// These windows by the image's numbers for them.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(crate) fn by_number(&self) -> Vec<(u32, Rc<Window>)> {
        self.list.iter().map(|e| (e.id, e.window.clone())).collect()
    }

    /// Whether any of these windows feeds the image's input.
    pub(crate) fn any_input(&self, vm: &Interpreter) -> bool {
        self.list.iter().any(|e| vm.window_input(e.id))
    }

    /// Handles an event for one of these windows, reporting it to the image.
    /// Answers false if `id` is not one of them.
    pub(crate) fn window_event(
        &mut self,
        vm: &mut Interpreter,
        id: WindowId,
        event: &WindowEvent,
    ) -> Result<bool, String> {
        let Some(extra) = self.list.iter_mut().find(|e| e.window.id() == id) else {
            return Ok(false);
        };
        let window = extra.id;
        match event {
            WindowEvent::CloseRequested => vm.post_window_event(window, StEvent::CloseRequested),
            WindowEvent::RedrawRequested => extra.present(self.smooth)?,
            WindowEvent::Resized(size) => {
                let inside = form_size_for(*size, extra.window.scale_factor(), extra.scale);
                if inside != extra.reported_size {
                    extra.reported_size = inside;
                    vm.post_window_event(
                        window,
                        StEvent::Resized {
                            width: inside.0,
                            height: inside.1,
                        },
                    );
                }
                extra.window.request_redraw();
            }
            WindowEvent::Focused(active) => {
                vm.post_window_event(window, StEvent::Focus { active: *active })
            }
            WindowEvent::CursorMoved { position, .. } => {
                let at = extra.form_point(*position);
                if at != extra.pointer {
                    extra.pointer = at;
                    vm.post_window_event(window, StEvent::MouseMoved { x: at.0, y: at.1 });
                }
            }
            WindowEvent::MouseInput { state, button, .. } => {
                let button = match button {
                    MouseButton::Left => 1,
                    MouseButton::Right => 2,
                    MouseButton::Middle => 3,
                    _ => return Ok(true),
                };
                let (x, y) = extra.pointer;
                vm.post_window_event(
                    window,
                    StEvent::Button {
                        button,
                        down: *state == ElementState::Pressed,
                        x,
                        y,
                    },
                );
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let codes: Vec<i32> = match &event.logical_key {
                    Key::Named(NamedKey::Backspace) => vec![8],
                    Key::Named(NamedKey::Enter) => vec![13],
                    _ => event
                        .text
                        .as_deref()
                        .unwrap_or("")
                        .chars()
                        .filter(|c| (' '..='~').contains(c))
                        .map(|c| c as i32)
                        .collect(),
                };
                for code in codes {
                    vm.post_window_event(window, StEvent::Key { code });
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

impl Extra {
    /// Physical pixels per form pixel: the display window's scale times the
    /// screen's, at least 1. The form is drawn at this size from the top
    /// left corner, not stretched to the window, so that it keeps its look
    /// while the window is being resized and the image has not yet given it
    /// a form of the new size.
    fn pixels_per_form_pixel(&self) -> usize {
        ((self.scale * self.window.scale_factor()).round() as usize).max(1)
    }

    /// The form pixel under a pointer position in physical window pixels.
    fn form_point(&self, position: PhysicalPosition<f64>) -> (i32, i32) {
        let per = self.pixels_per_form_pixel() as f64;
        let (w, h) = self.form_size;
        (
            ((position.x / per).floor() as i32).clamp(0, w as i32 - 1),
            ((position.y / per).floor() as i32).clamp(0, h as i32 - 1),
        )
    }

    fn render(&mut self, vm: &Interpreter) {
        let Some(form) = vm.window_form(self.id) else {
            return;
        };
        let (w, h) = (form.width, form.height);
        if self.form_size != (w, h) {
            self.form_size = (w, h);
            self.pixels = vec![WHITE; w * h];
        }
        self.smoothed = None;
        let raster = form.raster();
        for y in 0..h {
            let line = &form.bits[y * raster..(y + 1) * raster];
            for (x, p) in self.pixels[y * w..(y + 1) * w].iter_mut().enumerate() {
                *p = if (line[x / 16] >> (15 - x % 16)) & 1 == 1 {
                    BLACK
                } else {
                    WHITE
                };
            }
        }
    }

    /// Shows the form, smoothed if `smooth`.
    fn present(&mut self, smooth: bool) -> Result<(), String> {
        let PhysicalSize { width, height } = self.window.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(width), NonZeroU32::new(height)) else {
            return Ok(());
        };
        let fail = |e: softbuffer::SoftBufferError| format!("cannot update window: {e}");
        if self.surface_size != (width, height) {
            self.surface.resize(w, h).map_err(fail)?;
            self.surface_size = (width, height);
        }
        let per = self.pixels_per_form_pixel();
        let (fw, fh) = self.form_size;
        if smooth && self.smoothed.as_ref().is_none_or(|(p, _)| *p != per) {
            let bits: Vec<bool> = self.pixels.iter().map(|&p| p == BLACK).collect();
            let levels = crate::smooth::smooth(&bits, fw, fh, per);
            let colours = levels.into_iter().map(crate::smooth::colour).collect();
            self.smoothed = Some((per, colours));
        }
        let mut buffer = self.surface.buffer_mut().map_err(fail)?;
        match &self.smoothed {
            // Already at the screen's pixels.
            Some((_, colours)) if smooth => draw_at(
                colours,
                fw * per,
                fh * per,
                1,
                &mut buffer,
                width as usize,
                height as usize,
            ),
            _ => draw_at(
                &self.pixels,
                fw,
                fh,
                per,
                &mut buffer,
                width as usize,
                height as usize,
            ),
        }
        self.window.pre_present_notify();
        buffer.present().map_err(fail)
    }
}

/// Draws `src` (`width` x `height`) into `dst` (`dst_width` x
/// `dst_height`) from the top left corner, each pixel as a `per` x `per`
/// block; what the form does not cover is white.
fn draw_at(
    src: &[u32],
    width: usize,
    height: usize,
    per: usize,
    dst: &mut [u32],
    dst_width: usize,
    dst_height: usize,
) {
    for y in 0..dst_height {
        let row = &mut dst[y * dst_width..(y + 1) * dst_width];
        let sy = y / per;
        if sy >= height {
            row.fill(WHITE);
            continue;
        }
        let line = &src[sy * width..(sy + 1) * width];
        for (x, out) in row.iter_mut().enumerate() {
            let sx = x / per;
            *out = if sx < width { line[sx] } else { WHITE };
        }
    }
}

/// Where the `nth` window opened goes on the screen, in logical pixels:
/// each a step down and to the right of the one before, so that none hides
/// another completely, starting again after ten.
fn cascade(nth: u32) -> LogicalPosition<f64> {
    let step = f64::from(nth % 10) * 32.0;
    LogicalPosition::new(80.0 + step, 60.0 + step)
}

/// The inside of a window of physical `size` in form pixels, at
/// `scale_factor` physical pixels per logical one and `scale` logical
/// pixels per form pixel.
fn form_size_for(size: PhysicalSize<u32>, scale_factor: f64, scale: f64) -> (i32, i32) {
    let logical = size.to_logical::<f64>(scale_factor);
    let per = scale.max(0.25);
    (
        ((logical.width / per).round() as i32).max(1),
        ((logical.height / per).round() as i32).max(1),
    )
}

fn open(
    el: &ActiveEventLoop,
    id: u32,
    title: &str,
    (width, height): (usize, usize),
    scale: usize,
    nth: u32,
) -> Result<Extra, String> {
    let attributes = Window::default_attributes()
        .with_title(title)
        .with_position(cascade(nth))
        .with_inner_size(LogicalSize::new(
            (width * scale) as f64,
            (height * scale) as f64,
        ))
        .with_resizable(true)
        // Shown below, once it follows the user's choice for tabs.
        .with_visible(false);
    // Grouped as tabs of one window when the user prefers tabs (System
    // Settings, Desktop & Dock), as macOS does for documents; separate
    // windows otherwise.
    #[cfg(target_os = "macos")]
    let attributes = {
        use winit::platform::macos::WindowAttributesExtMacOS;
        attributes.with_tabbing_identifier("st80.smalltalk")
    };
    let window = Rc::new(
        el.create_window(attributes)
            .map_err(|e| format!("cannot open window: {e}"))?,
    );
    #[cfg(target_os = "macos")]
    crate::dialogs::follow_tab_setting(&window);
    window.set_visible(true);
    let context = Context::new(window.clone()).map_err(|e| format!("cannot open window: {e}"))?;
    let surface =
        Surface::new(&context, window.clone()).map_err(|e| format!("cannot open window: {e}"))?;
    Ok(Extra {
        id,
        window,
        _context: context,
        surface,
        surface_size: (0, 0),
        title: title.to_string(),
        pixels: vec![WHITE; width * height],
        form_size: (width, height),
        reported_size: (width as i32, height as i32),
        scale: scale as f64,
        pointer: (-1, -1),
        smoothed: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forms_are_drawn_from_the_top_left_unstretched() {
        // A 2x1 form, black then white, at 2 pixels per form pixel, into a
        // 5x3 window.
        let src = [BLACK, WHITE];
        let mut dst = [0u32; 15];
        draw_at(&src, 2, 1, 2, &mut dst, 5, 3);
        assert_eq!(&dst[0..5], &[BLACK, BLACK, WHITE, WHITE, WHITE]);
        assert_eq!(&dst[5..10], &[BLACK, BLACK, WHITE, WHITE, WHITE]);
        assert_eq!(&dst[10..15], &[WHITE; 5]);
    }

    #[test]
    fn window_size_in_form_pixels() {
        // A Retina window (2 physical per logical) at 2 logical per form pixel.
        assert_eq!(
            form_size_for(PhysicalSize::new(1200, 800), 2.0, 2.0),
            (300, 200)
        );
        assert_eq!(
            form_size_for(PhysicalSize::new(640, 480), 1.0, 1.0),
            (640, 480)
        );
        assert_eq!(form_size_for(PhysicalSize::new(0, 0), 1.0, 2.0), (1, 1));
    }
}
