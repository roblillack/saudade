//! flight_booker — 7GUIs task 3.
//!
//! "A combobox C with two options 'one-way flight' and 'return flight', two
//! textfields T1 and T2 for the start and return date, and a button B for
//! submitting the selected flight. T2 is enabled iff C is 'return flight'.
//! When C is 'return flight' and T2's date is strictly before T1's, B is
//! disabled. When a non-disabled textfield carries an ill-formatted date it is
//! marked invalid and B is disabled. Clicking B shows a confirmation."
//!
//! This is the example that drives the [`Dropdown`] widget — picking a flight
//! type reactively enables / disables the return-date field and re-validates
//! the form. Dates use the 7GUIs `D.M.YYYY` format (e.g. `27.03.2014`).
//!
//! Per the widget set's conventions we surface "ill-formatted" not by coloring
//! the field but with a small red [`Label`] beside it — `TextInput` /
//! `Dropdown` / `Button` instead grow a proper *disabled* state, which is what
//! the return field and the Book button toggle through here.
//!
//! The model is the booking as it is being filled in. The dropdown and the
//! two fields are [bound](ValueWidget::bind) to it — the dropdown choosing a
//! [`Kind`] rather than an index — and everything else follows it: the
//! return field and the Book button are [enabled
//! while](WidgetExt::enabled_when) the booking says so, and the markers show
//! [what it says](Label::from) about each date.

use saudade::{
    Align, App, Button, Color, Column, Dropdown, Label, Row, TextInput, ValueWidget, Widget,
    WidgetExt, WindowConfig, clone, shared,
};

const INITIAL_DATE: &str = "27.03.2014";

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// One-way, or there and back.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    OneWay,
    Return,
}

/// The booking, as the form has it.
#[derive(Clone)]
struct Booking {
    kind: Kind,
    start: String,
    back: String,
}

impl Booking {
    fn start(&self) -> Option<Date> {
        parse_date(&self.start)
    }

    fn back(&self) -> Option<Date> {
        parse_date(&self.back)
    }

    fn start_bad(&self) -> bool {
        self.start().is_none()
    }

    /// The return date only counts for a return flight.
    fn back_bad(&self) -> bool {
        self.kind == Kind::Return && self.back().is_none()
    }

    fn can_book(&self) -> bool {
        match (self.kind, self.start(), self.back()) {
            (Kind::OneWay, Some(_), _) => true,
            (Kind::Return, Some(start), Some(back)) => back >= start,
            _ => false,
        }
    }

    fn confirmation(&self) -> String {
        match self.kind {
            Kind::OneWay => format!("You have booked a one-way flight on {}.", self.start),
            Kind::Return => format!(
                "You have booked a return flight leaving {} and returning {}.",
                self.start, self.back
            ),
        }
    }
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let booking = shared(Booking {
        kind: Kind::OneWay,
        start: INITIAL_DATE.into(),
        back: INITIAL_DATE.into(),
    });

    let kind = Dropdown::fit()
        .with_choices([
            (Kind::OneWay, "one-way flight"),
            (Kind::Return, "return flight"),
        ])
        .bind(&booking, |b| &mut b.kind);
    let start = TextInput::fit(10).bind(&booking, |b| &mut b.start);
    let back = TextInput::fit(10)
        .bind(&booking, |b| &mut b.back)
        .enabled_when(clone!(booking, move || booking.with(|b| b.kind == Kind::Return)));

    let marker = |bad: fn(&Booking) -> bool| {
        Label::from(clone!(booking, move || {
            if booking.with(bad) {
                "invalid date"
            } else {
                ""
            }
            .to_string()
        }))
        .with_color(Color::RED)
    };

    let book = Button::fit("Book")
        .with_default(true)
        .on_click(clone!(booking, move |_, cx| {
            cx.show_info("Flight booked", booking.with(Booking::confirmation));
        }))
        .enabled_when(clone!(booking, move || booking.with(Booking::can_book)));

    let root = Column::new()
        .with_padding(16)
        .with_spacing(10)
        .add(kind)
        .add(date_row(start, marker(Booking::start_bad)))
        .add(date_row(back, marker(Booking::back_bad)))
        .add(book);
    (WindowConfig::new("Flight Booker"), root)
}

fn date_row(field: impl Widget + 'static, marker: impl Widget + 'static) -> Row {
    Row::new()
        .with_spacing(6)
        .with_align(Align::Center)
        .add(field)
        .add_fixed(marker, 92)
}

/// A date as `(year, month, day)`, which compares in time order.
type Date = (u32, u32, u32);

fn parse_date(text: &str) -> Option<Date> {
    let parts: Vec<&str> = text.trim().split('.').collect();
    if parts.len() != 3 {
        return None;
    }
    let day: u32 = parts[0].parse().ok()?;
    let month: u32 = parts[1].parse().ok()?;
    let year: u32 = parts[2].parse().ok()?;
    if !(1..=31).contains(&day) || !(1..=12).contains(&month) {
        return None;
    }
    Some((year, month, day))
}

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::mock::MockBackend;
    use saudade::{Key, Modifiers, NamedKey};

    #[test]
    fn a_return_flight_needs_a_return_date_no_earlier_than_the_start() {
        let (config, mut root) = window();
        let backend = MockBackend::new(0, 0).sized_for(&config, &mut root);
        backend.render(&mut root);

        // One-way, on the initial date: bookable.
        assert!(backend.click(&mut root, "Book"));
        assert_eq!(backend.dialogs().len(), 1);
        assert!(backend.click(&mut root, "OK"));

        // A return flight, back before it leaves: not.
        let key = |root: &mut dyn Widget, key| {
            backend.keystroke(root, Key::Named(key), Modifiers::default())
        };
        root.focus_first();
        key(&mut root, NamedKey::Down);
        key(&mut root, NamedKey::Tab);
        key(&mut root, NamedKey::Tab);
        key(&mut root, NamedKey::End);
        for _ in 0..4 {
            key(&mut root, NamedKey::Backspace);
        }
        backend.type_text(&mut root, "2013");
        backend.click(&mut root, "Book");
        assert!(backend.dialogs().is_empty(), "Book is disabled");
    }
}
