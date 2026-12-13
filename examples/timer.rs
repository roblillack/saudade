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
//! * the clock → a [`Timer`] that advances `e` by the time that really passed,
//!   stops itself once `e` reaches `d`, and is started again by S and R.
//!
//! Everything that more than one of those needs to touch (`e`, `d`, the gauge,
//! the elapsed label, the timer) lives behind a shared cell. Nobody asks for a
//! repaint: the gauge's and the labels' setters repaint them.

use std::time::Duration;

use saudade::{
    App, Button, Column, Label, ProgressBar, Rect, Row, Slider, Timer, Widget, WidgetExt,
    WindowConfig, clone, shared,
};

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
    // Elapsed time and duration, in seconds.
    let elapsed = shared(0.0f64);
    let duration = shared(DEFAULT_SECONDS as f64);
    // The gauge sets how wide the window is; everything else is stretched
    // across it.
    let gauge = ProgressBar::new(Rect::sized(268, 16)).shared();
    let elapsed_label = Label::fit("0.0 s").shared();
    let duration_label = Label::fit(format!("{DEFAULT_SECONDS} s")).shared();

    // Show `e` against `d`: fill the gauge, write the label.
    let show = clone!(elapsed, duration, gauge, elapsed_label, move || {
        let (e, d) = (elapsed.get(), duration.get());
        let frac = if d > 0.0 { (e / d).min(1.0) } else { 1.0 };
        gauge.update(move |g| g.set_fraction(frac as f32));
        elapsed_label.update(move |l| l.set_text(format!("{e:.1} s")));
    });

    let timer = Timer::new(Duration::from_millis(50))
        .on_tick(clone!(elapsed, duration, show, move |timer, _, dt| {
            let d = duration.get();
            let e = (elapsed.get() + dt.as_secs_f64()).min(d);
            elapsed.set(e);
            if e >= d {
                timer.stop();
            }
            show();
        }))
        .shared();

    // The gauge follows the duration immediately, even while the timer is
    // stopped; a duration past `e` starts it again.
    let slider = Slider::fit(0, MAX_SECONDS)
        .with_value(DEFAULT_SECONDS)
        .on_change(clone!(
            elapsed,
            duration,
            duration_label,
            timer,
            show,
            move |_, _, d| {
                duration.set(d as f64);
                duration_label.update(move |l| l.set_text(format!("{d} s")));
                if elapsed.get() < d as f64 {
                    timer.update(Timer::start);
                }
                show();
            }
        ));

    let reset = Button::fit("Reset").on_click(clone!(elapsed, timer, show, move |_, _| {
        elapsed.set(0.0);
        timer.update(Timer::start);
        show();
    }));

    // Each value beside what it is, over the gauge or slider showing it; the
    // timer takes no room beside the button that starts it again.
    let root = Column::new()
        .with_padding(16)
        .with_spacing(8)
        .add(caption("Elapsed time:", elapsed_label.clone()))
        .add(gauge.clone())
        .add(caption("Duration:", duration_label.clone()))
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
