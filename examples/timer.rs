//! timer — 7GUIs task 4.
//!
//! "A gauge G for the elapsed time e, a label showing e as a number, a slider
//! S to adjust the duration d while the timer runs, and a reset button R.
//! Adjusting S takes effect immediately. When e ≥ d the timer stops (G full);
//! raising d above e starts it ticking again. R resets e to zero."
//!
//! Pieces:
//! * G  → [`ProgressBar`] (the gauge), filled to `e / d`.
//! * S  → [`Slider`] over `0..=30` seconds; its `on_change` re-fills G live.
//! * R  → [`Button`] that zeroes `e`.
//! * the clock → an invisible `TimerEngine` widget that takes `Event::Tick`
//!   and advances `e` by real wall-clock time while `e < d`.
//!
//! Everything that more than one of those needs to touch (`e`, the gauge, the
//! elapsed label) lives behind a shared cell. Nobody asks for a repaint: the
//! gauge's and the labels' setters repaint them.

use std::time::Instant;

use saudade::{
    App, Button, Container, Event, EventCtx, Label, Painter, ProgressBar, Rect, Shared, Slider,
    Theme, Widget, WidgetExt, WindowConfig, clone, shared,
};

const W: i32 = 300;
const H: i32 = 176;
/// Longest duration the slider can dial in, in seconds.
const MAX_SECONDS: i32 = 30;
const DEFAULT_SECONDS: i32 = 15;

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    // Elapsed time in seconds. Shared between the clock engine (writes it),
    // the slider's live re-fill, and the reset button (zeroes it).
    let elapsed = shared(0.0f64);
    let gauge = ProgressBar::new(Rect::new(96, 16, 188, 16)).shared();
    let elapsed_label = Label::new(Rect::new(96, 40, 188, 16), "0.0 s").shared();
    let duration_label =
        Label::new(Rect::new(96, 96, 188, 16), format!("{DEFAULT_SECONDS} s")).shared();

    let slider = Slider::new(Rect::new(96, 64, 188, 24), 0, MAX_SECONDS)
        .with_value(DEFAULT_SECONDS)
        .on_change(clone!(elapsed, gauge, duration_label, move |_, _, d| {
            // The gauge must follow the duration *immediately*, even while
            // the timer is stopped — so recompute the fill right here
            // instead of waiting for the next tick.
            let e = elapsed.get();
            let frac = if d > 0 { (e / d as f64).min(1.0) } else { 1.0 };
            gauge.update(move |g| g.set_fraction(frac as f32));
            duration_label.update(move |l| l.set_text(format!("{d} s")));
        }));
    let slider = shared(slider);

    let reset = Button::new(Rect::new(110, 128, 80, 24), "Reset").on_click(clone!(
        elapsed,
        gauge,
        elapsed_label,
        move |_, _| {
            elapsed.set(0.0);
            gauge.update(|g| g.set_fraction(0.0));
            elapsed_label.update(|l| l.set_text("0.0 s".to_string()));
        }
    ));

    let engine = TimerEngine {
        elapsed: elapsed.clone(),
        gauge: gauge.clone(),
        elapsed_label: elapsed_label.clone(),
        slider: slider.clone(),
        last: None,
    };

    let root = Container::new(W, H)
        .add(Label::new(Rect::new(16, 16, 76, 16), "Elapsed:"))
        .add(gauge.clone())
        .add(elapsed_label.clone())
        .add(Label::new(Rect::new(16, 68, 76, 16), "Duration:"))
        .add(slider.clone())
        .add(duration_label.clone())
        .add(reset)
        .add(engine);

    (WindowConfig::new("Timer", W, H), root)
}

/// Invisible widget that turns `Event::Tick` into elapsed-time progress. It
/// owns nothing visible — zero bounds keep it out of hit-testing — and exists
/// purely to read the duration off the slider, accumulate wall-clock time into
/// `elapsed`, and push the result to the gauge and the elapsed label.
struct TimerEngine {
    elapsed: Shared<f64>,
    gauge: Shared<ProgressBar>,
    elapsed_label: Shared<Label>,
    slider: Shared<Slider>,
    /// Instant of the previous accumulating tick. Cleared whenever the timer
    /// isn't running so resuming (after raising the duration) never folds the
    /// idle gap into `elapsed`.
    last: Option<Instant>,
}

impl Widget for TimerEngine {
    fn bounds(&self) -> Rect {
        Rect::new(0, 0, 0, 0)
    }

    fn paint(&mut self, _painter: &mut Painter, _theme: &Theme) {}

    fn event(&mut self, event: &Event, _ctx: &mut EventCtx) {
        if !matches!(event, Event::Tick) {
            return;
        }
        let now = Instant::now();
        let d = self.slider.with(|s| s.value()) as f64;

        let mut elapsed = self.elapsed.get();
        if elapsed < d {
            if let Some(prev) = self.last {
                elapsed = (elapsed + now.duration_since(prev).as_secs_f64()).min(d);
            }
            // Keep ticking only while there's still time left; otherwise drop
            // `last` so a later resume doesn't count the paused interval.
            self.last = if elapsed < d { Some(now) } else { None };
        } else {
            self.last = None;
        }
        self.elapsed.set(elapsed);

        let frac = if d > 0.0 { (elapsed / d).min(1.0) } else { 1.0 };
        self.gauge.update(move |g| g.set_fraction(frac as f32));
        self.elapsed_label
            .update(move |l| l.set_text(format!("{elapsed:.1} s")));
    }

    fn wants_ticks(&self) -> bool {
        self.elapsed.get() < self.slider.with(|s| s.value()) as f64
    }
}
