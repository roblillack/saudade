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
//! Nothing pushes the form's state into the widgets. The dropdown and the two
//! fields are the state; the return field, the two markers and the Book button
//! each pull what they show from them with
//! [`update_with`](WidgetExt::update_with), whenever they change.

use saudade::{
    Align, App, Button, Color, Column, Dialog, Dropdown, Label, Rect, Row, Shared, TextInput,
    Widget, WidgetExt, WindowConfig, clone,
};

/// Index of the "return flight" entry in the dropdown.
const RETURN: usize = 1;
const INITIAL_DATE: &str = "27.03.2014";

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let flight_type = Dropdown::new(Rect::sized(268, 24))
        .with_items(["one-way flight", "return flight"])
        .shared();
    let start = TextInput::new(Rect::sized(170, 24))
        .with_text(INITIAL_DATE)
        .shared();
    // The return field starts disabled — the dropdown defaults to one-way.
    let back = TextInput::new(Rect::sized(170, 24))
        .with_text(INITIAL_DATE)
        .with_enabled(false)
        .shared();
    let dialog = Dialog::new().shared();

    // What the form says right now, read from the dropdown and the fields.
    let form = clone!(flight_type, start, back, move || {
        Form::check(&flight_type, &start, &back)
    });

    let start_err = Label::new(Rect::sized(92, 16), "")
        .with_color(Color::RED)
        .update_with(clone!(form, move |l, _| {
            l.set_text(invalid_text(form().start_bad))
        }));
    let back_err = Label::new(Rect::sized(92, 16), "")
        .with_color(Color::RED)
        .update_with(clone!(form, move |l, _| l.set_text(invalid_text(form().back_bad))));

    // Book button — the dialog's default action, so Enter books the flight.
    // While the dropdown's list is open it owns the keyboard (the container
    // suppresses the default-button accelerator), so Enter there commits the
    // highlighted row instead; once the list closes Enter books again. A
    // disabled Book button also gives up the accelerator, so Enter does
    // nothing while the dates are invalid.
    let book = Button::new(Rect::sized(268, 26), "Book")
        .default(true)
        .on_click(clone!(flight_type, start, back, dialog, move |_, _| {
            let start_date = start.with(TextInput::text);
            let message = if is_return(&flight_type) {
                format!(
                    "You have booked a return flight leaving {} and returning {}.",
                    start_date,
                    back.with(TextInput::text),
                )
            } else {
                format!("You have booked a one-way flight on {}.", start_date)
            };
            dialog.update(move |d| d.show_info("Flight booked", message));
        }))
        .update_with(move |b, _| b.set_enabled(form().can_book()));

    let back = back.update_with(clone!(flight_type, move |back, _| {
        let enabled = is_return(&flight_type);
        back.update(move |b| b.set_enabled(enabled))
    }));

    // The form top to bottom, each date beside where it says it's invalid.
    // The dialog floats over it as an overlay so the runtime can host it in
    // its own top-level window; the window is as big as the form.
    let root = Column::new()
        .with_padding(16)
        .with_spacing(10)
        .add(flight_type)
        .add(date_row(start, start_err))
        .add(date_row(back, back_err))
        .add(book)
        .add_overlay(dialog);
    let size = root.bounds();

    (WindowConfig::new("Flight Booker", size.w, size.h), root)
}

/// A date field with the marker that says it's invalid beside it.
fn date_row(field: impl Widget + 'static, err: impl Widget + 'static) -> Row {
    Row::new()
        .with_spacing(6)
        .with_align(Align::Center)
        .add(field)
        .add(err)
}

fn is_return(flight_type: &Shared<Dropdown>) -> bool {
    flight_type.with(Dropdown::selected_index) == Some(RETURN)
}

/// The form's validity: which date is ill-formatted, and whether the dates are
/// in order.
struct Form {
    start_bad: bool,
    /// The return date only matters — and can only be "invalid" — for a return
    /// flight, when its field is enabled.
    back_bad: bool,
    out_of_order: bool,
}

impl Form {
    fn check(
        flight_type: &Shared<Dropdown>,
        start: &Shared<TextInput>,
        back: &Shared<TextInput>,
    ) -> Self {
        let is_return = is_return(flight_type);
        let start_date = start.with(|s| parse_date(&s.text()));
        let back_date = back.with(|b| parse_date(&b.text()));
        Self {
            start_bad: start_date.is_none(),
            back_bad: is_return && back_date.is_none(),
            out_of_order: matches!(
                (is_return, start_date, back_date),
                (true, Some(s), Some(b)) if b < s
            ),
        }
    }

    /// Every relevant date is well-formed and in order.
    fn can_book(&self) -> bool {
        !self.start_bad && !self.back_bad && !self.out_of_order
    }
}

/// Parse a 7GUIs `D.M.YYYY` date into a `(year, month, day)` tuple that orders
/// chronologically. Returns `None` for anything ill-formatted.
fn parse_date(text: &str) -> Option<(u32, u32, u32)> {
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

fn invalid_text(bad: bool) -> String {
    if bad {
        "invalid date".to_string()
    } else {
        String::new()
    }
}
