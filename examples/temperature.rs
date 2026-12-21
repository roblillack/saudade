//! temperature — 7GUIs task 2.
//!
//! "Two textfields TC and TF for Celsius and Fahrenheit. When the user enters
//! a numerical value into TC the corresponding value in TF is automatically
//! updated and vice versa. A non-numerical string leaves the other field
//! untouched."
//!
//! The model is the temperature, once one was typed. Both fields are
//! [bound](ValueWidget::bind_with) to it, each in its own scale: a field shows
//! the temperature converted, and sets it to what is typed as long as that is
//! a number — so neither field needs to know the other is there. A bound field
//! isn't rewritten while the user is typing in it, so what they type stays as
//! they typed it.

use saudade::{
    Align, App, Label, Row, Shared, TextInput, Updating, ValueWidget, Widget, WindowConfig, shared,
};

#[derive(Clone, Copy, PartialEq)]
enum Scale {
    Celsius,
    Fahrenheit,
}

impl Scale {
    /// `celsius` in this scale.
    fn of_celsius(self, celsius: f64) -> f64 {
        match self {
            Scale::Celsius => celsius,
            Scale::Fahrenheit => celsius * 9.0 / 5.0 + 32.0,
        }
    }

    /// `degrees` in this scale, in Celsius.
    fn to_celsius(self, degrees: f64) -> f64 {
        match self {
            Scale::Celsius => degrees,
            Scale::Fahrenheit => (degrees - 32.0) * 5.0 / 9.0,
        }
    }
}

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let celsius = shared(None);

    // A row of the two fields and their labels, centered on one line; the
    // window is as big as the row.
    let root = Row::new()
        .with_padding(16)
        .with_spacing(8)
        .with_align(Align::Center)
        .add(field(&celsius, Scale::Celsius))
        .add(Label::fit("Celsius ="))
        .add(field(&celsius, Scale::Fahrenheit))
        .add(Label::fit("Fahrenheit"));

    (WindowConfig::new("TempConv"), root)
}

/// The temperature in degrees Celsius, once one was typed.
type Temperature = Shared<Option<f64>>;

/// A field showing the temperature in `scale`, and setting it to what is
/// typed into it, as long as that is a number.
fn field(celsius: &Temperature, scale: Scale) -> Updating<TextInput> {
    TextInput::fit(9).bind_with(
        celsius,
        move |c| {
            c.map(|c| fmt_temp(scale.of_celsius(c)))
                .unwrap_or_default()
        },
        move |c, text| {
            if let Ok(degrees) = text.trim().parse::<f64>() {
                *c = Some(scale.to_celsius(degrees));
            }
        },
    )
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
    use saudade::{Key, Modifiers, NamedKey, WidgetExt};

    /// The two fields side by side, each behind a handle to read it with.
    struct Converter {
        backend: MockBackend,
        root: Row,
        celsius: Shared<Updating<TextInput>>,
        fahrenheit: Shared<Updating<TextInput>>,
    }

    impl Converter {
        fn new() -> Self {
            let temperature = shared(None);
            let celsius = field(&temperature, Scale::Celsius).shared();
            let fahrenheit = field(&temperature, Scale::Fahrenheit).shared();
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
            self.backend.click_on(&mut self.root, field);
        }

        fn type_text(&mut self, text: &str) {
            self.backend.type_text(&mut self.root, text);
        }

        fn key(&mut self, key: NamedKey) {
            let modifiers = Modifiers::default();
            self.backend
                .keystroke(&mut self.root, Key::Named(key), modifiers);
        }

        fn backspace(&mut self) {
            self.key(NamedKey::Backspace);
        }

        fn shown(&self) -> (String, String) {
            let text = |f: &Shared<Updating<TextInput>>| f.with(|f| f.text());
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
