//! The keyboard in forms and dialogs: Tab reaches every control of a form row
//! and of a dialog's button bar, a mnemonic works from outside its column, and
//! a list opened from the keyboard keeps Enter from the dialog's OK button.

use saudade::mock::MockBackend;
use saudade::{
    Button, Column, DialogFrame, Dropdown, Event, FocusLabel, Form, Key, Modifiers, NamedKey,
    NumberInput, Shared, Slider, TextInput, Widget, WidgetExt, dialogs,
};

fn key_down(key: Key, modifiers: Modifiers) -> Event {
    Event::KeyDown { key, modifiers }
}

fn press(backend: &MockBackend, root: &mut dyn Widget, key: NamedKey) {
    let key = Key::Named(key);
    let modifiers = Modifiers::default();
    backend.dispatch(root, &key_down(key, modifiers));
    backend.dispatch(root, &Event::KeyUp { key, modifiers });
}

fn alt(backend: &MockBackend, root: &mut dyn Widget, ch: char) {
    let modifiers = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    backend.dispatch(root, &key_down(Key::Char(ch), modifiers));
}

fn focused<W: Widget + 'static>(w: &Shared<W>, is_focused: fn(&W) -> bool) -> bool {
    w.with(is_focused)
}

#[test]
fn tab_reaches_every_control_of_a_form_row() {
    let number = NumberInput::fit(3).shared();
    let text = TextInput::fit(8).shared();
    let mut root = Column::new().add(
        Form::new()
            .row_with("&A:", Slider::fit(0, 10), number.clone())
            .row("&B:", text.clone()),
    );
    let backend = MockBackend::new(320, 200);
    backend.render(&mut root);
    assert!(root.focus_first(), "the slider takes the focus");

    press(&backend, &mut root, NamedKey::Tab);
    assert!(
        focused(&number, NumberInput::is_focused),
        "Tab: the number beside the slider"
    );
    press(&backend, &mut root, NamedKey::Tab);
    assert!(focused(&text, TextInput::is_focused), "Tab: the next row");
    // Shift+Tab goes back into the row, to its last control.
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    backend.dispatch(&mut root, &key_down(Key::Named(NamedKey::Tab), shift));
    assert!(
        focused(&number, NumberInput::is_focused),
        "Shift+Tab: back to the number"
    );
}

#[test]
fn tab_reaches_every_button_of_a_dialog_frame() {
    let text = TextInput::fit(8).shared();
    let delete = Button::fit("Delete").shared();
    let mut root = Column::new();
    let backend = MockBackend::new(400, 300);
    backend.render(&mut root);
    dialogs::show_dialog(
        "T",
        DialogFrame::ok_cancel(text.clone()).with_left_widget(delete.clone()),
    );
    backend.render(&mut root);
    assert!(
        focused(&text, TextInput::is_focused),
        "the field takes the focus"
    );

    press(&backend, &mut root, NamedKey::Tab);
    assert!(focused(&delete, Button::is_focused), "Tab: the left button");
    press(&backend, &mut root, NamedKey::Tab); // OK
    assert!(!focused(&delete, Button::is_focused));
    assert!(
        !focused(&text, TextInput::is_focused),
        "OK is a stop of its own"
    );
    press(&backend, &mut root, NamedKey::Tab); // Cancel
    assert!(
        !focused(&text, TextInput::is_focused),
        "Cancel is a stop of its own"
    );
    press(&backend, &mut root, NamedKey::Tab);
    assert!(
        focused(&text, TextInput::is_focused),
        "Tab: round to the field"
    );
}

#[test]
fn a_mnemonic_works_while_the_focus_is_outside_its_column() {
    let first = TextInput::fit(8).shared();
    let name = TextInput::fit(8).shared();
    let mut root = Column::new().add(first.clone()).add(
        Column::new()
            .add(FocusLabel::fit("&Name:"))
            .add(name.clone()),
    );
    let backend = MockBackend::new(320, 200);
    backend.render(&mut root);
    root.focus_first();
    assert!(focused(&first, TextInput::is_focused));

    alt(&backend, &mut root, 'n');
    assert!(
        focused(&name, TextInput::is_focused),
        "Alt+N: the field after the label"
    );
}

#[test]
fn a_mnemonic_in_a_form_works_from_the_dialog_buttons() {
    let a = TextInput::fit(8).shared();
    let b = TextInput::fit(8).shared();
    let mut root = Column::new();
    let backend = MockBackend::new(400, 300);
    backend.render(&mut root);
    dialogs::show_dialog(
        "T",
        DialogFrame::ok_cancel(Form::new().row("&A:", a.clone()).row("&B:", b.clone())),
    );
    backend.render(&mut root);
    // Tab past both fields to OK.
    press(&backend, &mut root, NamedKey::Tab);
    press(&backend, &mut root, NamedKey::Tab);
    assert!(!focused(&a, TextInput::is_focused) && !focused(&b, TextInput::is_focused));

    alt(&backend, &mut root, 'b');
    assert!(
        focused(&b, TextInput::is_focused),
        "Alt+B from the OK button"
    );
}

#[test]
fn enter_in_a_list_opened_from_the_keyboard_picks_rather_than_presses_ok() {
    let pick = Dropdown::fit().with_items(["One", "Two", "Three"]).shared();
    let accepted = saudade::shared(false);
    let mut root = Column::new();
    let backend = MockBackend::new(400, 300);
    backend.render(&mut root);
    dialogs::show_dialog(
        "T",
        DialogFrame::ok_cancel(Form::new().row_natural("&Pick:", pick.clone())),
    )
    .on_accept(saudade::clone!(accepted, move |_, _| accepted.set(true)));
    backend.render(&mut root);

    press(&backend, &mut root, NamedKey::Space);
    assert!(pick.with(Dropdown::is_open), "Space opens the list");
    press(&backend, &mut root, NamedKey::Down);
    press(&backend, &mut root, NamedKey::Enter);
    assert!(!pick.with(Dropdown::is_open), "Enter closes the list");
    assert_eq!(pick.with(Dropdown::selected_index), Some(1), "Enter picks");
    assert_eq!(backend.dialogs().len(), 1, "the dialog stays open");
    assert!(!accepted.get());

    // F4 and Alt+Down open it too, and close it on the highlighted row.
    press(&backend, &mut root, NamedKey::F4);
    assert!(pick.with(Dropdown::is_open), "F4 opens the list");
    press(&backend, &mut root, NamedKey::Down);
    press(&backend, &mut root, NamedKey::F4);
    assert!(!pick.with(Dropdown::is_open));
    assert_eq!(pick.with(Dropdown::selected_index), Some(2));
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    backend.dispatch(&mut root, &key_down(Key::Named(NamedKey::Down), alt));
    assert!(pick.with(Dropdown::is_open), "Alt+Down opens the list");
    press(&backend, &mut root, NamedKey::Escape);
    assert!(!pick.with(Dropdown::is_open));
    assert_eq!(backend.dialogs().len(), 1, "Escape closes just the list");

    press(&backend, &mut root, NamedKey::Enter);
    assert!(accepted.get(), "with the list closed, Enter presses OK");
}

#[test]
fn alt_and_the_marked_letter_toggles_a_checkbox_and_presses_a_button() {
    let done = saudade::Checkbox::fit("&Completed").shared();
    let pressed = saudade::shared(0);
    let text = TextInput::fit(8).shared();
    let mut root =
        Column::new()
            .add(text.clone())
            .add(done.clone())
            .add(
                Button::fit("&Delete").on_click(saudade::clone!(pressed, move |_, _| {
                    pressed.update(|n| *n += 1)
                })),
            );
    let backend = MockBackend::new(320, 200);
    backend.render(&mut root);
    root.focus_first();
    assert_eq!(
        done.with(|c| c.label().to_string()),
        "Completed",
        "the & isn't shown"
    );

    alt(&backend, &mut root, 'c');
    assert!(
        done.with(saudade::Checkbox::is_checked),
        "Alt+C toggles the box"
    );
    alt(&backend, &mut root, 'd');
    assert_eq!(pressed.get(), 1, "Alt+D presses the button");
}

#[test]
fn click_dialog_button_finds_a_label_with_a_mnemonic() {
    let mut root = Column::new();
    let backend = MockBackend::new(400, 300);
    backend.render(&mut root);
    let deleted = saudade::shared(false);
    dialogs::show_dialog(
        "T",
        DialogFrame::ok_cancel(TextInput::fit(8))
            .with_left_button(
                "&Delete",
                saudade::clone!(deleted, move |cx| {
                    deleted.set(true);
                    cx.request_dismiss();
                }),
            )
            .build(),
    );
    backend.render(&mut root);
    assert!(backend.click_dialog_button(&mut root, "Delete"));
    assert!(deleted.get());
}

/// A widget in a form that repaints itself once the model it showed has
/// changed — here a canvas — does: the form leaves the column inside it its
/// own redraw handle.
#[test]
fn a_widget_in_a_form_repaints_when_its_model_changes() {
    use saudade::{Canvas, Painter, Rect, Slider, Theme, ValueWidget};
    let mut backend = MockBackend::new(400, 300).with_damage_check(true);
    if let Some(f) = saudade::Font::load_sans() {
        backend = backend.with_sans_font(f);
    }
    let v = saudade::shared(10);
    let canvas = Canvas::new(saudade::clone!(
        v,
        move |p: &mut Painter, _: &Theme, area: Rect| {
            let c = (v.get() * 2) as u8;
            p.fill_rect(area, saudade::Color::rgb(c, c, c));
        }
    ))
    .with_size(60, 40)
    .repaint_on_change();
    let mut root = Column::new().add(
        Form::new()
            .full_width(saudade::Row::new().add(Column::new().add(canvas)))
            .row("&Value:", Slider::fit(0, 100).bind(&v, |v| v)),
    );
    backend.render(&mut root);
    root.focus_first();
    press(&backend, &mut root, NamedKey::End);
    assert_eq!(v.get(), 100);
}

/// Shift+Tab back from Cancel to OK leaves one control focused: none of the
/// form's fields shows the focus with it.
#[test]
fn shift_tab_between_the_buttons_focuses_one_widget() {
    let red_s = Slider::fit(0, 255).shared();
    let red_n = NumberInput::fit(3).shared();
    let blue_s = Slider::fit(0, 255).shared();
    let blue_n = NumberInput::fit(3).shared();
    let hex = TextInput::fit(7).shared();
    let mut root = Column::new();
    let backend = MockBackend::new(500, 400);
    backend.render(&mut root);
    dialogs::show_dialog(
        "Color",
        DialogFrame::ok_cancel(
            Form::new()
                .row_with("&Red:", red_s.clone(), red_n.clone())
                .row_with("Bl&ue:", blue_s.clone(), blue_n.clone())
                .row_natural("&Hex:", hex.clone()),
        ),
    );
    backend.render(&mut root);
    let focused = || {
        [
            ("red slider", red_s.with(Slider::is_focused)),
            ("red number", red_n.with(NumberInput::is_focused)),
            ("blue slider", blue_s.with(Slider::is_focused)),
            ("blue number", blue_n.with(NumberInput::is_focused)),
            ("hex", hex.with(TextInput::is_focused)),
        ]
        .into_iter()
        .filter(|(_, f)| *f)
        .map(|(n, _)| n)
        .collect::<Vec<_>>()
    };
    alt(&backend, &mut root, 'h');
    backend.render(&mut root);
    assert_eq!(focused(), ["hex"]);
    press(&backend, &mut root, NamedKey::Tab);
    backend.render(&mut root);
    assert_eq!(focused(), Vec::<&str>::new(), "Tab: OK");
    press(&backend, &mut root, NamedKey::Tab);
    backend.render(&mut root);
    assert_eq!(focused(), Vec::<&str>::new(), "Tab: Cancel");
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    backend.dispatch(&mut root, &key_down(Key::Named(NamedKey::Tab), shift));
    backend.dispatch(
        &mut root,
        &Event::KeyUp {
            key: Key::Named(NamedKey::Tab),
            modifiers: shift,
        },
    );
    backend.render(&mut root);
    assert_eq!(focused(), Vec::<&str>::new(), "Shift+Tab: back to OK");
    backend.dispatch(&mut root, &key_down(Key::Named(NamedKey::Tab), shift));
    backend.render(&mut root);
    assert_eq!(focused(), ["hex"], "Shift+Tab again: the last field alone");
    // And forward through the whole dialog, one widget at a time.
    for _ in 0..8 {
        press(&backend, &mut root, NamedKey::Tab);
        backend.render(&mut root);
        assert!(focused().len() <= 1, "{:?}", focused());
    }
}

/// A row's mnemonic focuses the row's first control — the slider, not the
/// number beside it — whichever row had the focus before, in any order, and
/// when Tab has been to the number before. Alt and a letter come as a key
/// press and as the character too, as Wayland sends them.
#[test]
fn a_mnemonic_focuses_the_first_control_of_its_row() {
    let rows = [(); 3].map(|_| (Slider::fit(0, 255).shared(), NumberInput::fit(3).shared()));
    let mut form = Form::new();
    for ((s, n), caption) in rows.iter().zip(["&Red:", "&Green:", "&Blue:"]) {
        form.push_row_with(caption, s.clone(), n.clone());
    }
    let mut root = Column::new();
    let backend = MockBackend::new(500, 400);
    backend.render(&mut root);
    dialogs::show_dialog("Color", DialogFrame::ok_cancel(form));
    backend.render(&mut root);
    // Tab from the red slider to its number, and on to the green slider:
    // the red row remembers its number as the control it had focused.
    press(&backend, &mut root, NamedKey::Tab);
    press(&backend, &mut root, NamedKey::Tab);
    let focused = || {
        rows.iter()
            .zip(["red", "green", "blue"])
            .flat_map(|((s, n), name)| {
                [
                    (format!("{name} slider"), s.with(Slider::is_focused)),
                    (format!("{name} number"), n.with(NumberInput::is_focused)),
                ]
            })
            .filter(|(_, f)| *f)
            .map(|(n, _)| n)
            .collect::<Vec<_>>()
    };
    assert_eq!(focused(), ["green slider"]);
    for ch in ['r', 'g', 'b', 'g', 'r', 'b', 'r'] {
        alt(&backend, &mut root, ch);
        let modifiers = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        backend.dispatch(&mut root, &Event::Char { ch, modifiers });
        backend.render(&mut root);
        let name = match ch {
            'r' => "red",
            'g' => "green",
            _ => "blue",
        };
        assert_eq!(focused(), [format!("{name} slider")], "Alt+{ch}");
    }
}
