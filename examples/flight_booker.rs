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

use saudade::{
    App, Button, Color, Column, Container, Dialog, Dropdown, Label, Rect, Shared, TextInput,
    Widget, WidgetExt, WindowConfig, clone,
};

const W: i32 = 300;
const H: i32 = 170;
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
    let flight_type = Dropdown::new(Rect::new(16, 16, 268, 24))
        .with_items(["one-way flight", "return flight"])
        .shared();
    let start = TextInput::new(Rect::new(16, 52, 170, 24))
        .with_text(INITIAL_DATE)
        .shared();
    // The return field starts disabled — the dropdown defaults to one-way.
    let back = TextInput::new(Rect::new(16, 84, 170, 24))
        .with_text(INITIAL_DATE)
        .with_enabled(false)
        .shared();
    let start_err = Label::new(Rect::new(192, 57, 92, 16), "")
        .with_color(Color::RED)
        .shared();
    let back_err = Label::new(Rect::new(192, 89, 92, 16), "")
        .with_color(Color::RED)
        .shared();
    let dialog = Dialog::new().shared();

    // Book button — the dialog's default action, so Enter books the flight.
    // While the dropdown's list is open it owns the keyboard (the container
    // suppresses the default-button accelerator), so Enter there commits the
    // highlighted row instead; once the list closes Enter books again. A
    // disabled Book button also gives up the accelerator, so Enter does
    // nothing while the dates are invalid.
    let book = Button::new(Rect::new(16, 124, 268, 26), "Book")
        .default(true)
        .on_click(clone!(flight_type, start, back, dialog, move |_, _| {
            let is_return = flight_type.with(Dropdown::selected_index) == Some(RETURN);
            let start_date = start.with(TextInput::text);
            let message = if is_return {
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
        .shared();

    // Re-validate whenever the flight type or either date changes.
    flight_type.update(clone!(start, back, book, start_err, back_err, move |f| {
        f.set_on_change(move |_, _, idx| {
            let is_return = idx == RETURN;
            back.update(move |b| b.set_enabled(is_return));
            let start_text = start.with(TextInput::text);
            let back_text = back.with(TextInput::text);
            revalidate(
                &start_text,
                &back_text,
                is_return,
                &book,
                &start_err,
                &back_err,
            );
        })
    }));

    start.update(clone!(
        flight_type,
        back,
        book,
        start_err,
        back_err,
        move |s| {
            s.set_on_change(move |_, _, text| {
                let is_return = flight_type.with(Dropdown::selected_index) == Some(RETURN);
                let back_text = back.with(TextInput::text);
                revalidate(text, &back_text, is_return, &book, &start_err, &back_err);
            })
        }
    ));

    back.update(clone!(
        flight_type,
        start,
        book,
        start_err,
        back_err,
        move |b| {
            b.set_on_change(move |_, _, text| {
                let is_return = flight_type.with(Dropdown::selected_index) == Some(RETURN);
                let start_text = start.with(TextInput::text);
                revalidate(&start_text, text, is_return, &book, &start_err, &back_err);
            })
        }
    ));

    let content = Container::new(W, H)
        .add(start.clone())
        .add(back.clone())
        .add(start_err.clone())
        .add(back_err.clone())
        .add(book.clone())
        // The dropdown is added last so its popup paints above its siblings in
        // the overlay pass.
        .add(flight_type.clone());

    // Like the picker example: wrap the fixed-size form as the fill child and
    // float the dialog as an overlay so the runtime can host it in its own
    // top-level window.
    let root = Column::new().add_fill(content).add_overlay(dialog.clone());

    (WindowConfig::new("Flight Booker", W, H), root)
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

/// Recompute the form's validity and push it into the widgets: the Book button
/// is enabled only when every relevant date is well-formed and in order, and a
/// red marker is shown beside any enabled field whose date is ill-formatted.
fn revalidate(
    start_text: &str,
    back_text: &str,
    is_return: bool,
    book: &Shared<Button>,
    start_err: &Shared<Label>,
    back_err: &Shared<Label>,
) {
    let start_date = parse_date(start_text);
    let back_date = parse_date(back_text);

    let start_bad = start_date.is_none();
    // The return date only matters — and can only be "invalid" — for a return
    // flight, when its field is enabled.
    let back_bad = is_return && back_date.is_none();
    let out_of_order =
        matches!((is_return, start_date, back_date), (true, Some(s), Some(b)) if b < s);

    let valid = !start_bad && !back_bad && !out_of_order;
    book.update(move |b| b.set_enabled(valid));
    start_err.update(move |l| l.set_text(invalid_text(start_bad)));
    back_err.update(move |l| l.set_text(invalid_text(back_bad)));
}

fn invalid_text(bad: bool) -> String {
    if bad {
        "invalid date".to_string()
    } else {
        String::new()
    }
}
