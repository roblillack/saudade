//! counter — 7GUIs task 1.
//!
//! "Build a frame containing a label or read-only textfield T and a button B.
//! Initially the value in T is 0 and each click of B increases the value in T
//! by one."
//!
//! Here T is a [sunken](Label::sunken) `Label`, so it reads as a read-only
//! field, and B is a default `Button` as big as its label. The count lives in
//! the button's `on_click` itself; the label is shared with it, so the handler
//! can rewrite it, and its `set_text` repaints it.

use saudade::{App, Button, Label, Rect, Row, Widget, WidgetExt, WindowConfig, clone};

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    // As wide as a few digits; as tall as the button beside it.
    let display = Label::new(Rect::sized(88, 0), "0")
        .with_sunken_frame(true)
        .shared();

    let mut count = 0;
    let button = Button::fit("Count")
        .with_default(true)
        .on_click(clone!(display, move |_, _| {
            count += 1;
            display.update(move |d| d.set_text(count.to_string()));
        }));

    let root = Row::new()
        .with_padding(16)
        .with_spacing(16)
        .add(display.clone())
        .add(button);

    (WindowConfig::new("Counter"), root)
}
