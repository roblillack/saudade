//! counter — 7GUIs task 1.
//!
//! "Build a frame containing a label or read-only textfield T and a button B.
//! Initially the value in T is 0 and each click of B increases the value in T
//! by one."
//!
//! Here T is a `Label` sitting inside a sunken `Bevel` (so it reads as a
//! read-only field) and B is a default `Button`. The count lives in the
//! button's `on_click` itself; the label is shared with it, so the handler can
//! rewrite it, and its `set_text` repaints it.

use saudade::{App, Bevel, Button, Container, Label, Rect, Widget, WidgetExt, WindowConfig, clone};

const W: i32 = 220;
const H: i32 = 64;

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let display = Label::new(Rect::new(28, 24, 64, 16), "0").shared();

    let mut count = 0;
    let button = Button::new(Rect::new(120, 20, 84, 24), "Count")
        .default(true)
        .on_click(clone!(display, move |_, _| {
            count += 1;
            let text = count.to_string();
            display.update(move |d| d.set_text(text));
        }));

    let root = Container::new(W, H)
        .add(Bevel::sunken(Rect::new(16, 18, 88, 28)))
        .add(display.clone())
        .add(button);

    (WindowConfig::new("Counter").with_size(W, H), root)
}
