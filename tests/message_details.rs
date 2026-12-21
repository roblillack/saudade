//! A message box with details: a widget under the message, which the box
//! grows to fit and whose controls Tab reaches, as it does the buttons.

use std::cell::Cell;
use std::rc::Rc;

use saudade::mock::MockBackend;
use saudade::{
    Button, Canvas, Column, Event, Form, Key, Label, Modifiers, NamedKey, Painter, Rect, Theme,
    Widget, WidgetExt, dialogs,
};

fn press(backend: &MockBackend, root: &mut dyn Widget, key: NamedKey) {
    let (key, modifiers) = (Key::Named(key), Modifiers::default());
    backend.dispatch(root, &Event::KeyDown { key, modifiers });
    backend.dispatch(root, &Event::KeyUp { key, modifiers });
}

/// The box is as big as its details need, OK keeps the focus — Enter closes
/// the box — and Tab takes the focus into the details and back.
#[test]
fn a_message_box_seats_its_details_and_tabs_into_them() {
    let mut root = Column::new();
    let backend = MockBackend::new(800, 600);
    backend.render(&mut root);
    dialogs::show_info("Address", "Ada Lovelace");
    backend.render(&mut root);
    let plain = backend.dialogs()[0].rect;
    press(&backend, &mut root, NamedKey::Enter);
    assert!(backend.dialogs().is_empty(), "Enter presses OK");

    // Details 400 × 150 big: the box is as wide as they need beside the
    // icon, and as much taller as they are.
    dialogs::show_info("Address", "Ada Lovelace")
        .with_details(Canvas::new(|_: &mut Painter, _: &Theme, _: Rect| {}).with_size(400, 150));
    backend.render(&mut root);
    let grown = backend.dialogs()[0].rect;
    assert_eq!(grown.w, 16 + 32 + 16 + 400 + 16, "{grown:?}");
    // The padding, the details, the gap above the buttons, the buttons, the
    // padding.
    assert!(grown.h >= 16 + 150 + 16 + 26 + 16, "{grown:?}");
    assert!(grown.h > plain.h, "{grown:?} vs {plain:?}");
    press(&backend, &mut root, NamedKey::Enter);

    let copied = Rc::new(Cell::new(0));
    let copy = Button::fit("&Copy")
        .on_click({
            let copied = copied.clone();
            move |_, _| copied.set(copied.get() + 1)
        })
        .shared();
    let card = Form::new()
        .row_natural("Phone:", Label::fit("+49 30 1234567"))
        .row_natural(
            "E-mail:",
            Label::fit("ada.lovelace@analytical-engine.example"),
        )
        .row_natural("Address:", Label::fit("12 St James's Square\nLondon"))
        .row_natural("", copy.clone());
    dialogs::show_info("Address", "Ada Lovelace").with_details(card);
    backend.render(&mut root);
    assert_eq!(backend.dialogs()[0].buttons, ["OK"]);

    // OK has the focus: Tab moves it to the details' button, which Space
    // presses without closing the box; Tab again is back on OK.
    press(&backend, &mut root, NamedKey::Tab);
    assert!(copy.with(Button::is_focused), "Tab reaches the details");
    press(&backend, &mut root, NamedKey::Space);
    assert_eq!(copied.get(), 1);
    assert_eq!(backend.dialogs().len(), 1, "the box stays open");
    press(&backend, &mut root, NamedKey::Tab);
    assert!(!copy.with(Button::is_focused));
    press(&backend, &mut root, NamedKey::Enter);
    assert!(backend.dialogs().is_empty(), "Enter on OK closes it");
}

/// A box to choose in keeps its choices, and Cancel as the default, with
/// details under the message.
#[test]
fn a_choice_box_with_details_still_chooses() {
    let mut root = Column::new();
    let backend = MockBackend::new(800, 600);
    backend.render(&mut root);
    let chosen = Rc::new(Cell::new(None));
    dialogs::show_choice("Calendar Event", "Team sync")
        .with_details(Form::new().row_natural("When:", Label::fit("Monday, 10:00–10:30")))
        .with_choice(1, "&Join Call")
        .with_icon(saudade::DialogIcon::Info)
        .on_accept({
            let chosen = chosen.clone();
            move |_, c| chosen.set(Some(c))
        });
    backend.render(&mut root);
    assert_eq!(backend.dialogs()[0].buttons, ["&Join Call", "Cancel"]);
    press(&backend, &mut root, NamedKey::Enter);
    assert!(backend.dialogs().is_empty());
    assert_eq!(chosen.get(), None, "Enter presses Cancel, the default");

    dialogs::show_choice("Calendar Event", "Team sync")
        .with_details(Form::new().row_natural("When:", Label::fit("Monday, 10:00–10:30")))
        .with_choice(1, "&Join Call")
        .on_accept({
            let chosen = chosen.clone();
            move |_, c| chosen.set(Some(c))
        });
    backend.render(&mut root);
    assert!(backend.click_dialog_button(&mut root, "&Join Call"));
    assert_eq!(chosen.get(), Some(1));
}
