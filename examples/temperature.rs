//! temperature — 7GUIs task 2.
//!
//! "Two textfields TC and TF for Celsius and Fahrenheit. When the user enters
//! a numerical value into TC the corresponding value in TF is automatically
//! updated and vice versa. A non-numerical string leaves the other field
//! untouched."
//!
//! The model is what was last typed, and into which field. Each field writes
//! it as the user types, and shows it converted with
//! [`update_with`](WidgetExt::update_with) when it was typed into the other —
//! so neither field needs to know the other is there. `TextInput::set_text`
//! doesn't fire `on_change`, so showing a conversion types nothing.

use saudade::{
    Align, App, Label, Row, Shared, TextInput, Updating, Widget, WidgetExt, WindowConfig, clone,
    shared,
};

#[derive(Clone, Copy, PartialEq)]
enum Scale {
    Celsius,
    Fahrenheit,
}

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let typed = shared(None);

    // A row of the two fields and their labels, centered on one line; the
    // window is as big as the row.
    let root = Row::new()
        .with_padding(16)
        .with_spacing(8)
        .with_align(Align::Center)
        .add(field(&typed, Scale::Celsius))
        .add(Label::fit("Celsius ="))
        .add(field(&typed, Scale::Fahrenheit))
        .add(Label::fit("Fahrenheit"));

    (WindowConfig::new("TempConv"), root)
}

/// What was last typed, and into which field.
type Typed = Shared<Option<(Scale, String)>>;

/// A field in `scale`: it says what is typed into it, and shows what was typed
/// into the other one, converted, as long as that is a number.
fn field(typed: &Typed, scale: Scale) -> Updating<TextInput> {
    TextInput::fit(9)
        .on_change(clone!(typed, move |_, _, text| {
            typed.set(Some((scale, text.to_string())))
        }))
        .update_with(clone!(typed, move |field, _| {
            let shown = typed.with(|typed| match typed {
                Some((from, text)) if *from != scale => convert(*from, text),
                _ => None,
            });
            if let Some(shown) = shown {
                field.set_text(&shown);
            }
        }))
}

/// `text`, typed in degrees `from`, in the other scale — or `None` if it isn't
/// a number.
fn convert(from: Scale, text: &str) -> Option<String> {
    let t: f64 = text.trim().parse().ok()?;
    let converted = match from {
        Scale::Celsius => t * 9.0 / 5.0 + 32.0,
        Scale::Fahrenheit => (t - 32.0) * 5.0 / 9.0,
    };
    Some(fmt_temp(converted))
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

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::mock::MockBackend;
    use saudade::{Event, Key, Modifiers, MouseButton, NamedKey, Point};

    /// The two fields side by side, each behind a handle to read it with.
    struct Converter {
        backend: MockBackend,
        root: Row,
        celsius: Shared<Updating<TextInput>>,
        fahrenheit: Shared<Updating<TextInput>>,
    }

    impl Converter {
        fn new() -> Self {
            let typed = shared(None);
            let celsius = field(&typed, Scale::Celsius).shared();
            let fahrenheit = field(&typed, Scale::Fahrenheit).shared();
            let mut root = Row::new()
                .with_spacing(10)
                .add(celsius.clone())
                .add(fahrenheit.clone());
            let backend = MockBackend::new(150, 24);
            backend.render(&mut root);
            Self {
                backend,
                root,
                celsius,
                fahrenheit,
            }
        }

        /// Click into the field in `scale`, wherever the row put it.
        fn click(&mut self, scale: Scale) {
            let field = match scale {
                Scale::Celsius => &self.celsius,
                Scale::Fahrenheit => &self.fahrenheit,
            };
            let b = field.bounds();
            let pos = Point::new(b.x + b.w / 2, b.y + b.h / 2);
            for event in [
                Event::PointerDown {
                    pos,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                },
                Event::PointerUp {
                    pos,
                    button: MouseButton::Left,
                    modifiers: Modifiers::default(),
                },
            ] {
                self.backend.dispatch(&mut self.root, &event);
            }
        }

        fn type_text(&mut self, text: &str) {
            for ch in text.chars() {
                let event = Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                };
                self.backend.dispatch(&mut self.root, &event);
            }
        }

        fn key(&mut self, key: NamedKey) {
            let event = Event::KeyDown {
                key: Key::Named(key),
                modifiers: Modifiers::default(),
            };
            self.backend.dispatch(&mut self.root, &event);
        }

        fn backspace(&mut self) {
            self.key(NamedKey::Backspace);
        }

        fn shown(&self) -> (String, String) {
            let text = |f: &Shared<Updating<TextInput>>| f.with(|f| f.widget().text());
            (text(&self.celsius), text(&self.fahrenheit))
        }
    }

    #[test]
    fn each_field_shows_what_is_typed_into_the_other_converted() {
        let mut c = Converter::new();
        c.click(Scale::Celsius);
        c.type_text("100");
        assert_eq!(c.shown(), ("100".into(), "212".into()));

        c.click(Scale::Fahrenheit);
        c.key(NamedKey::End);
        for _ in 0..3 {
            c.backspace();
        }
        c.type_text("50");
        assert_eq!(c.shown(), ("10".into(), "50".into()));
    }

    #[test]
    fn what_isnt_a_number_leaves_the_other_field_alone() {
        let mut c = Converter::new();
        c.click(Scale::Celsius);
        c.type_text("100");
        c.type_text("x");
        assert_eq!(c.shown(), ("100x".into(), "212".into()));

        // Emptied, a field stays empty — the other one's number isn't put
        // back — and the other field shows the last number there was: 1.
        for _ in 0..4 {
            c.backspace();
        }
        c.type_text("-");
        assert_eq!(c.shown(), ("-".into(), "33.8".into()));
        c.type_text("40");
        assert_eq!(c.shown(), ("-40".into(), "-40".into()));
    }
}
