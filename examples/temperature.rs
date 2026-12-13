//! temperature — 7GUIs task 2.
//!
//! "Two textfields TC and TF for Celsius and Fahrenheit. When the user enters
//! a numerical value into TC the corresponding value in TF is automatically
//! updated and vice versa. A non-numerical string leaves the other field
//! untouched."
//!
//! The two `TextInput`s live behind shared cells so each one's `on_change`
//! handler can write the converted value into the other. `TextInput::set_text`
//! deliberately does *not* fire `on_change`, so updating one field from the
//! other can't trigger an infinite ping-pong.

use saudade::{Align, App, Label, Rect, Row, TextInput, Widget, WidgetExt, WindowConfig, clone};

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let celsius = TextInput::new(Rect::sized(70, 24)).shared();
    let fahrenheit = TextInput::new(Rect::sized(70, 24)).shared();

    celsius.update(clone!(fahrenheit, move |field| {
        field.set_on_change(move |_, _cx, text| {
            if let Ok(c) = text.trim().parse::<f64>() {
                let f = fmt_temp(c * 9.0 / 5.0 + 32.0);
                fahrenheit.update(move |field| field.set_text(&f));
            }
        })
    }));

    fahrenheit.update(clone!(celsius, move |field| {
        field.set_on_change(move |_, _cx, text| {
            if let Ok(f) = text.trim().parse::<f64>() {
                let c = fmt_temp((f - 32.0) * 5.0 / 9.0);
                celsius.update(move |field| field.set_text(&c));
            }
        })
    }));

    // A row of the two fields and their labels, centered on one line; the
    // window is as big as the row.
    let root = Row::new()
        .with_padding(16)
        .with_spacing(8)
        .with_align(Align::Center)
        .add(celsius.clone())
        .add(Label::new(Rect::sized(72, 16), "Celsius ="))
        .add(fahrenheit.clone())
        .add(Label::new(Rect::sized(64, 16), "Fahrenheit"));
    let size = root.bounds();

    (WindowConfig::new("TempConv", size.w, size.h), root)
}

/// Format a converted temperature: round to one decimal, then drop a trailing
/// ".0" so whole degrees show as integers ("32" rather than "32.0").
fn fmt_temp(v: f64) -> String {
    let rounded = (v * 10.0).round() / 10.0;
    if rounded == rounded.trunc() {
        format!("{}", rounded as i64)
    } else {
        format!("{rounded}")
    }
}
