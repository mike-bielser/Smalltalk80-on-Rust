//! Frame trace for the display window (`--trace FILE.csv`): one CSV line per
//! frame with where the frame's time went, and a summary on exit.
//!
//! The window samples mouse and keyboard state once per pump of the host's
//! event queue (each time `winit` calls `about_to_wait`), and the events carry
//! no time stamps. So the trace measures from that pump:
//!
//! * `input_age_us`: how long input sampled at the last pump waited before
//!   the image started running on it;
//! * `latency_us`: from the pump that sampled the input to the end of the
//!   first present after the image received it.
//!
//! The real delay from the user's hand also includes the time between the
//! event and the pump (up to one pump interval) and whatever the window
//! system and display add after the present; neither is visible from here.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::time::{Duration, Instant};

/// What happened in one frame.
#[derive(Default)]
pub struct Frame {
    /// Input events passed to the image (mouse moves, buttons, keys).
    pub events: u32,
    pub input_age: Duration,
    pub run: Duration,
    pub bytecodes: u64,
    pub idle: bool,
    pub redraw: bool,
    pub convert: Duration,
    pub present: Duration,
    pub sleep: Duration,
}

pub struct Trace {
    out: BufWriter<File>,
    start: Instant,
    frames: u64,
    /// When the pump that sampled input still waiting to be shown happened.
    pending: Option<Instant>,
    latencies: Vec<Duration>,
    input_ages: Vec<Duration>,
    busy: Duration,
    slept: Duration,
    redraws: u64,
}

impl Trace {
    pub fn create(path: &str) -> std::io::Result<Trace> {
        let mut out = BufWriter::new(File::create(path)?);
        writeln!(
            out,
            "frame,t_ms,events,input_age_us,run_us,bytecodes,idle,redraw,convert_us,present_us,sleep_us,latency_us"
        )?;
        Ok(Trace {
            out,
            start: Instant::now(),
            frames: 0,
            pending: None,
            latencies: Vec::new(),
            input_ages: Vec::new(),
            busy: Duration::ZERO,
            slept: Duration::ZERO,
            redraws: 0,
        })
    }

    /// Records a frame. `pumped` is when the pump that sampled this frame's
    /// input started; `presented` is when this frame's present ended.
    pub fn frame(&mut self, f: &Frame, frame_start: Instant, pumped: Instant, presented: Instant) {
        if f.events > 0 {
            self.input_ages.push(f.input_age);
            self.pending.get_or_insert(pumped);
        }
        let mut latency = None;
        if f.idle && !f.redraw {
            // The image handled the input and had nothing to show for it
            // (a button press over the background, a modifier key).
            self.pending = None;
        }
        if f.redraw {
            self.redraws += 1;
            if let Some(p) = self.pending.take() {
                let l = presented.saturating_duration_since(p);
                self.latencies.push(l);
                latency = Some(l);
            }
        }
        self.busy += f.run + f.convert + f.present;
        self.slept += f.sleep;
        let _ = writeln!(
            self.out,
            "{},{:.3},{},{},{},{},{},{},{},{},{},{}",
            self.frames,
            frame_start.duration_since(self.start).as_secs_f64() * 1e3,
            f.events,
            f.input_age.as_micros(),
            f.run.as_micros(),
            f.bytecodes,
            u8::from(f.idle),
            u8::from(f.redraw),
            f.convert.as_micros(),
            f.present.as_micros(),
            f.sleep.as_micros(),
            latency.map_or(String::new(), |l| l.as_micros().to_string()),
        );
        self.frames += 1;
        // Keep the file usable if the runner is interrupted.
        if self.frames.is_multiple_of(60) {
            let _ = self.out.flush();
        }
    }

    /// Writes out the file and prints a summary.
    pub fn finish(mut self) {
        let _ = self.out.flush();
        let total = self.start.elapsed();
        eprintln!(
            "frame trace: {} frames in {:.1} s ({} redrawn)",
            self.frames,
            total.as_secs_f64(),
            self.redraws
        );
        if self.frames > 0 {
            eprintln!(
                "  average frame {:.2} ms; Smalltalk, drawing and presenting {:.0}% of the time, sleeping {:.0}%",
                total.as_secs_f64() * 1e3 / self.frames as f64,
                self.busy.as_secs_f64() / total.as_secs_f64() * 100.0,
                self.slept.as_secs_f64() / total.as_secs_f64() * 100.0
            );
        }
        print_spread("input age at hand-over", &mut self.input_ages);
        print_spread("pump to present (latency)", &mut self.latencies);
    }
}

fn print_spread(name: &str, v: &mut [Duration]) {
    if v.is_empty() {
        eprintln!("  {name}: no samples");
        return;
    }
    v.sort_unstable();
    let at = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize].as_secs_f64() * 1e3;
    eprintln!(
        "  {name}: {} samples, median {:.1} ms, 95% {:.1} ms, max {:.1} ms",
        v.len(),
        at(0.5),
        at(0.95),
        at(1.0)
    );
}
