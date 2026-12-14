//! timer — 7GUIs task 4.
//!
//! "A gauge G for the elapsed time e, a label showing e as a number, a slider
//! S to adjust the duration d while the timer runs, and a reset button R.
//! Adjusting S takes effect immediately. When e ≥ d the timer stops (G full);
//! raising d above e starts it ticking again. R resets e to zero."
//!
//! The model is a [`Clock`]: `e` and `d`. Only three things change it — the
//! [`Timer`] advancing `e` by the time that really passed, S setting `d`, R
//! zeroing `e` — and everything else shows it, pulling what it shows with
//! [`update_with`](WidgetExt::update_with) whenever the clock changes: the
//! [`ProgressBar`] G filled to `e / d`, the two labels, and the timer itself,
//! which runs while the clock has time left to run. Nobody asks for a repaint:
//! the gauge's and the labels' setters repaint them.

use std::time::Duration;

use saudade::{
    App, Button, Column, Label, ProgressBar, Rect, Row, Slider, Timer, Widget, WidgetExt,
    WindowConfig, clone, shared,
};

/// Longest duration the slider can dial in, in seconds.
const MAX_SECONDS: i32 = 30;
const DEFAULT_SECONDS: i32 = 15;

/// How long the clock has run, and how long it is to run, in seconds.
#[derive(Clone, Copy)]
struct Clock {
    elapsed: f64,
    duration: f64,
}

impl Clock {
    /// How much of the duration has passed, from 0 to 1.
    fn fraction(self) -> f32 {
        if self.duration > 0.0 {
            (self.elapsed / self.duration).min(1.0) as f32
        } else {
            1.0
        }
    }

    fn is_done(self) -> bool {
        self.elapsed >= self.duration
    }
}

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let clock = shared(Clock {
        elapsed: 0.0,
        duration: DEFAULT_SECONDS as f64,
    });

    // The gauge sets how wide the window is; everything else is stretched
    // across it.
    let gauge = ProgressBar::new(Rect::sized(268, 16))
        .update_with(clone!(clock, move |g, _| g.set_fraction(clock.get().fraction())));
    let elapsed = Label::fit("0.0 s").update_with(clone!(clock, move |l, _| {
        l.set_text(format!("{:.1} s", clock.get().elapsed))
    }));
    let duration = Label::fit(format!("{DEFAULT_SECONDS} s"))
        .update_with(clone!(clock, move |l, _| l
            .set_text(format!("{} s", clock.get().duration))));

    // Stops itself once the clock is done, and starts again once the slider
    // or Reset give it time to run.
    let timer = Timer::new(Duration::from_millis(50))
        .on_tick(clone!(clock, move |timer, _, dt| {
            clock.update(move |c| c.elapsed = (c.elapsed + dt.as_secs_f64()).min(c.duration));
            if clock.get().is_done() {
                timer.stop();
            }
        }))
        .update_with(clone!(clock, move |timer, _| {
            if !clock.get().is_done() {
                timer.start();
            }
        }));

    let slider = Slider::fit(0, MAX_SECONDS)
        .with_value(DEFAULT_SECONDS)
        .on_change(clone!(clock, move |_, _, d| {
            clock.update(move |c| c.duration = d as f64)
        }));
    let reset =
        Button::fit("Reset").on_click(clone!(clock, move |_, _| clock.update(|c| c.elapsed = 0.0)));

    // Each value beside what it is, over the gauge or slider showing it; the
    // timer takes no room beside the button that starts it again.
    let root = Column::new()
        .with_padding(16)
        .with_spacing(8)
        .add(caption("Elapsed time:", elapsed))
        .add(gauge)
        .add(caption("Duration:", duration))
        .add(slider)
        .add(Row::new().add_fill(reset).add(timer));

    (WindowConfig::new("Timer"), root)
}

/// `text` with the `value` it captions beside it.
fn caption(text: &str, value: impl Widget + 'static) -> Row {
    Row::new()
        .with_spacing(4)
        .add(Label::fit(text))
        .add_fill(value)
}
