//! The keyboard in forms and dialogs: Tab reaches every control of a form row
//! and of a dialog's button bar, a mnemonic works from outside its column, and
//! a list opened from the keyboard keeps Enter from the dialog's OK button.

use saudade::mock::MockBackend;
use saudade::{
    Button, ButtonGroup, Checkbox, Column, DialogFrame, Dropdown, Event, FocusLabel, Form, Key,
    List, ListItem, Modifiers, NamedKey, NumberInput, Part, Rect, Shared, Slider, TextEditor,
    TextInput, ValueWidget, Widget, WidgetExt, dialogs,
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
            .row_parts(
                "&A:",
                [
                    Part::fill(Slider::fit(0, 10)),
                    Part::natural(number.clone()),
                ],
            )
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
        DialogFrame::ok_cancel(Form::new().row("&Pick:", pick.clone())),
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
                .row_parts(
                    "&Red:",
                    [Part::fill(red_s.clone()), Part::natural(red_n.clone())],
                )
                .row_parts(
                    "Bl&ue:",
                    [Part::fill(blue_s.clone()), Part::natural(blue_n.clone())],
                )
                .row_parts("&Hex:", [Part::natural(hex.clone())]),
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
/// when Tab has been to the number before.
#[test]
fn a_mnemonic_focuses_the_first_control_of_its_row() {
    let rows = [(); 3].map(|_| (Slider::fit(0, 255).shared(), NumberInput::fit(3).shared()));
    let mut form = Form::new();
    for ((s, n), caption) in rows.iter().zip(["&Red:", "&Green:", "&Blue:"]) {
        form = form.row_parts(caption, [Part::fill(s.clone()), Part::natural(n.clone())]);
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
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    for ch in ['r', 'g', 'b', 'g', 'r', 'b', 'r'] {
        backend.keystroke(&mut root, Key::Char(ch), alt);
        backend.render(&mut root);
        let name = match ch {
            'r' => "red",
            'g' => "green",
            _ => "blue",
        };
        assert_eq!(focused(), [format!("{name} slider")], "Alt+{ch}");
    }
}

/// Alt and a letter, pressed as the backends hand it on — a key press, then
/// the letter it types — works a mnemonic once: a checkbox toggles, a button
/// presses once, and a caption focuses its field, the letter typed nowhere.
#[test]
fn a_mnemonic_keystroke_works_once() {
    let presses = std::rc::Rc::new(std::cell::Cell::new(0));
    let check = Checkbox::fit("&Wrap lines").shared();
    let name = TextInput::fit(10).shared();
    let mut root = Column::new()
        .add(check.clone())
        .add(Button::fit("&Apply").on_click({
            let presses = presses.clone();
            move |_, _| presses.set(presses.get() + 1)
        }))
        .add(Form::new().row("&Name:", name.clone()));
    let backend = MockBackend::new(320, 200);
    backend.render(&mut root);
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };

    backend.keystroke(&mut root, Key::Char('w'), alt);
    assert!(check.with(Checkbox::is_checked), "toggled once, not twice");
    backend.keystroke(&mut root, Key::Char('a'), alt);
    assert_eq!(presses.get(), 1, "pressed once");
    backend.keystroke(&mut root, Key::Char('n'), alt);
    assert!(name.with(TextInput::is_focused));
    assert_eq!(
        name.with(|n| n.text().to_string()),
        "",
        "the letter isn't typed"
    );
}

/// Keys typed into one field reach nothing else: not the controls in the
/// other rows of the form — each of which their row remembers as its own
/// focused control, once Tab has been there — and not by way of the captions
/// that let those rows hear mnemonics. The field gets them all.
#[test]
fn keys_typed_in_one_field_leave_the_other_rows_alone() {
    let text = TextInput::fit(8).with_text("abc").shared();
    let number = NumberInput::fit(4).with_value(5.0).shared();
    let slider = Slider::fit(0, 100).with_value(50).shared();
    let pick = Dropdown::fit()
        .with_items(["One", "Two", "Three"])
        .with_selected(1)
        .shared();
    let group = ButtonGroup::fit_horizontal()
        .with_buttons(["A", "B", "C"])
        .with_selected(1)
        .shared();
    let check = Checkbox::fit("&Check").shared();
    let editor = TextEditor::new(Rect::sized(120, 50))
        .with_text("xyz")
        .shared();
    let list = List::new(Rect::sized(120, 60))
        .with_items(
            ["one", "two", "three"]
                .into_iter()
                .map(ListItem::new)
                .collect(),
        )
        .shared();
    let target = TextInput::fit(8).shared();
    let form = Form::new()
        .row("&Text:", text.clone())
        .row("&Number:", number.clone())
        .row("&Slider:", slider.clone())
        .row("&Pick:", pick.clone())
        .row("&Group:", group.clone())
        .unlabeled(check.clone())
        .row_top("&Editor:", editor.clone())
        .row_top("&List:", list.clone())
        .row("&Focus:", target.clone());
    let mut root = Column::new();
    let backend = MockBackend::new(600, 600);
    backend.render(&mut root);
    dialogs::show_dialog("Everything", DialogFrame::ok_cancel(form));
    backend.render(&mut root);

    let state = || {
        format!(
            "{:?}",
            (
                text.with(|w| w.value()),
                number.with(|w| w.value()),
                slider.with(|w| w.value()),
                pick.with(|w| w.value()),
                group.with(|w| w.value()),
                check.with(|w| w.value()),
                editor.with(|w| w.value()),
                list.with(|w| w.selected_index()),
            )
        )
    };
    let before = state();
    // Tab through every control, so that each row remembers its own.
    for _ in 0..12 {
        backend.keystroke(&mut root, Key::Named(NamedKey::Tab), Modifiers::default());
    }
    let alt = Modifiers {
        alt: true,
        ..Modifiers::default()
    };
    backend.keystroke(&mut root, Key::Char('f'), alt);
    backend.render(&mut root);
    assert!(target.with(TextInput::is_focused));
    let before_typing = state();
    assert_eq!(before, before_typing, "Tab alone changed something");

    let none = Modifiers::default();
    let shift = Modifiers {
        shift: true,
        ..Modifiers::default()
    };
    for (key, modifiers) in [
        (Key::Char('h'), none),
        (Key::Char('i'), none),
        (Key::Named(NamedKey::Left), none),
        (Key::Named(NamedKey::Right), none),
        (Key::Named(NamedKey::Up), none),
        (Key::Named(NamedKey::Down), none),
        (Key::Named(NamedKey::Home), none),
        (Key::Named(NamedKey::End), none),
        (Key::Named(NamedKey::PageUp), none),
        (Key::Named(NamedKey::PageDown), none),
        (Key::Named(NamedKey::Space), none),
        (Key::Char('!'), shift),
        (Key::Named(NamedKey::Left), shift),
        (Key::Named(NamedKey::Delete), none),
        (Key::Named(NamedKey::Backspace), none),
        (Key::Char('z'), none),
    ] {
        backend.keystroke(&mut root, key, modifiers);
        backend.render(&mut root);
        assert_eq!(state(), before_typing, "{key:?} reached another row");
    }
    assert_eq!(
        target.with(|t| t.text().to_string()),
        "hiz",
        "the field got the keys"
    );
}

/// Enter in a dialog presses its default button — but a multi-line editor
/// takes it for a new line. Read-only, it leaves Enter to the button.
#[test]
fn enter_in_an_editor_starts_a_new_line() {
    let editor = TextEditor::new(Rect::sized(160, 60)).shared();
    let mut root = Column::new();
    let backend = MockBackend::new(500, 400);
    backend.render(&mut root);
    let accepted = std::rc::Rc::new(std::cell::Cell::new(false));
    dialogs::show_dialog(
        "Note",
        DialogFrame::ok_cancel(Form::new().row_top("&Note:", editor.clone())),
    )
    .on_accept({
        let accepted = accepted.clone();
        move |_, ()| accepted.set(true)
    });
    backend.render(&mut root);
    let none = Modifiers::default();
    backend.keystroke(&mut root, Key::Char('a'), none);
    backend.keystroke(&mut root, Key::Named(NamedKey::Enter), none);
    backend.keystroke(&mut root, Key::Char('b'), none);
    backend.render(&mut root);
    assert_eq!(
        backend.dialogs().len(),
        1,
        "Enter in the editor keeps the dialog open"
    );
    assert_eq!(editor.with(|e| e.value()), "a\nb");

    editor.update(|e| e.set_read_only(true));
    backend.keystroke(&mut root, Key::Named(NamedKey::Enter), none);
    backend.render(&mut root);
    assert!(backend.dialogs().is_empty());
    assert!(accepted.get(), "a read-only editor leaves Enter to OK");
}
