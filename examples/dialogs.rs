//! dialogs — a gallery of saudade's dialog facilities.
//!
//! A launcher window with one button per dialog kind, each opened from its
//! handler through the [`EventCtx`], in the stack of dialogs the [`App`] keeps
//! over the window:
//!
//! * **Message boxes** — [`EventCtx::show_info`], [`show_warning`],
//!   [`show_error`] and [`show_message`] (a plain notice without an icon).
//! * **A message box with details** — a [`Form`] of labels under the message,
//!   with [`DialogHandle::with_details`](saudade::dialogs::DialogHandle::with_details).
//! * **A confirmation** — [`EventCtx::show_confirm`]: one action, and Cancel.
//! * **A choice** — [`EventCtx::show_choice`]: Save, Don't Save or Cancel, the
//!   one chosen handed to a single handler as a value of the app's own.
//! * **A prompt** — [`EventCtx::show_prompt`], a line of text checked before
//!   it is taken.
//! * **A color** — [`EventCtx::show_color`], the Color dialog.
//! * **A custom dialog** — a [`DialogFrame`] around a slider bound to the
//!   value it sets: it previews the value live in the launcher, keeps it on
//!   OK, and takes it back on Cancel, Escape or the window's close button.
//! * **A form** — a [`Form`] of controls bound to a draft, which
//!   [`DialogFrame::submit`] checks and hands back as the dialog's result.
//! * **A flow of dialogs** — a [task](saudade::tasks) asking one thing after
//!   another, each answer awaited where it is needed.
//!
//! Every button has a mnemonic: Alt with its underlined letter presses it.
//!
//! [`show_warning`]: EventCtx::show_warning
//! [`show_error`]: EventCtx::show_error
//! [`show_message`]: EventCtx::show_message

use saudade::{
    App, Button, Checkbox, Color, Column, DialogFrame, DialogFrameBuilder, DialogIcon, EventCtx,
    Form, Label, NumberInput, Shared, Slider, TextInput, ValueWidget, Widget, WindowConfig, clone,
    dialogs, shared, spawn,
};

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let (.., root) = build_app();
    (WindowConfig::new("Dialogs"), root)
}

/// What the choice box offers, besides Cancel.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Close {
    Save,
    Discard,
}

/// What the form edits: a mail account.
#[derive(Clone, Debug, Default, PartialEq)]
struct Account {
    server: String,
    user: String,
    port: u16,
    tls: bool,
}

/// The launcher and the state behind it: the value the custom dialog sets,
/// and the status line. Returned for the tests to drive and inspect.
fn build_app() -> (Shared<i32>, Shared<String>, Column) {
    let status = shared("Pick a dialog to open.".to_string());
    let value = shared(42);

    let root = Column::new()
        .with_padding(16)
        .with_spacing(6)
        .add(Label::fit("Dialogs").with_size(16.0))
        .add(Label::from(clone!(value, move || format!(
            "Current value: {}",
            value.get()
        ))))
        .add(
            Button::fit("&Information message").on_click(clone!(status, move |_, cx| {
                cx.show_info("Information", "Your changes have been saved.");
                status.set("Showed an information box.".into());
            })),
        )
        .add(
            Button::fit("&Warning message").on_click(clone!(status, move |_, cx| {
                cx.show_warning("Warning", "This may overwrite existing data.");
                status.set("Showed a warning box.".into());
            })),
        )
        .add(
            Button::fit("&Error message").on_click(clone!(status, move |_, cx| {
                cx.show_error("Error", "The file could not be opened.");
                status.set("Showed an error box.".into());
            })),
        )
        .add(
            Button::fit("&Plain message").on_click(clone!(status, move |_, cx| {
                cx.show_message(
                    "Notice",
                    "A plain message without an icon.",
                    DialogIcon::None,
                );
                status.set("Showed a plain box.".into());
            })),
        )
        .add(
            Button::fit("Message with &details").on_click(clone!(status, move |_, cx| {
                show_contact(cx);
                status.set("Showed a box with details.".into());
            })),
        )
        .add(
            Button::fit("&Confirmation…")
                .on_click(clone!(status, move |_, cx| confirm(cx, &status))),
        )
        .add(Button::fit("C&hoice…").on_click(clone!(status, move |_, cx| choose(cx, &status))))
        .add(Button::fit("P&rompt…").on_click(clone!(status, move |_, cx| rename(cx, &status))))
        .add(Button::fit("C&olor…").on_click(clone!(status, move |_, cx| pick_color(cx, &status))))
        .add(
            Button::fit("C&ustom dialog…").on_click(clone!(value, status, move |_, cx| {
                open_custom(cx, &value, &status)
            })),
        )
        .add(Button::fit("&Form…").on_click(clone!(status, move |_, cx| add_account(cx, &status))))
        .add(Button::fit("F&low of dialogs…").on_click(clone!(status, move |_, _| flow(&status))))
        .add(Label::from(clone!(status, move || status.get())).with_color(Color::MID_GRAY));

    (value, status, root)
}

/// A contact's card: the name as the message, the rest as a form of labels
/// under it.
fn show_contact(cx: &mut EventCtx) {
    let card = Form::new()
        .row_natural("Phone:", Label::fit("+44 20 7946 0018"))
        .row_natural("E-mail:", Label::fit("ada@analytical-engine.example"))
        .row_natural(
            "Address:",
            Label::fit("12 St James's Square\nLondon SW1Y 4JH"),
        )
        .row_natural("Birthday:", Label::fit("10 December 1815"));
    cx.show_info("Address", "Ada Lovelace\nAnalytical Engine Ltd.")
        .with_details(card);
}

fn confirm(cx: &mut EventCtx, status: &Shared<String>) {
    cx.show_confirm(
        "Delete file?",
        "This permanently deletes the file. This cannot be undone.",
        "&Delete",
        clone!(status, move |_| status
            .set("Confirmed — the file was deleted.".into())),
    )
    .on_cancel(clone!(status, move |_| {
        status.set("Cancelled — nothing was deleted.".into())
    }));
    status.set("Confirm or cancel the deletion…".into());
}

fn choose(cx: &mut EventCtx, status: &Shared<String>) {
    cx.show_choice("Close", "Save the changes to “Letter”?")
        .with_choice(Close::Save, "&Save")
        .with_choice(Close::Discard, "Do&n't Save")
        .with_default_button(0)
        .on_accept(clone!(status, move |_, choice| {
            status.set(match choice {
                Close::Save => "Saved the letter.".into(),
                Close::Discard => "Discarded the changes.".into(),
            })
        }))
        .on_cancel(clone!(status, move |_| status.set("Kept the letter open.".into())));
}

fn rename(cx: &mut EventCtx, status: &Shared<String>) {
    cx.show_prompt("Rename", "&New name:", "Letter")
        .non_empty("Please enter a name.")
        .with_ok_label("&Rename")
        .on_accept(clone!(status, move |_, name| {
            status.set(format!("Renamed to “{name}”."))
        }));
}

fn pick_color(cx: &mut EventCtx, status: &Shared<String>) {
    cx.show_color("Color", Color::rgb(0x00, 0x80, 0x80))
        .on_accept(clone!(status, move |_, color| {
            status.set(format!(
                "Picked #{:02x}{:02x}{:02x}.",
                color.red(),
                color.green(),
                color.blue()
            ))
        }));
}

/// The custom dialog's body: a slider bound to `value`, and a readout of it.
fn number_dialog(value: &Shared<i32>) -> DialogFrameBuilder {
    let body = Column::new()
        .with_spacing(10)
        .add(Label::fit("Drag to set the value (previews live):"))
        .add(Label::from(clone!(value, move || value.get().to_string())).with_size(24.0))
        .add(Slider::fit(0, 100).bind(value, |v| v));
    DialogFrame::ok_cancel(body)
}

fn open_custom(cx: &mut EventCtx, value: &Shared<i32>, status: &Shared<String>) {
    let original = value.get();
    cx.show_dialog("Set value", number_dialog(value))
        .on_accept(clone!(value, status, move |_, ()| {
            status.set(format!("Kept the value at {}.", value.get()));
        }))
        .on_cancel(clone!(value, status, move |_| {
            value.set(original);
            status.set(format!("Reverted to {original}."));
        }));
}

/// A form of controls bound to a draft account, checked and handed back on OK.
fn account_dialog() -> DialogFrameBuilder<Account> {
    let draft = shared(Account {
        port: 993,
        tls: true,
        ..Account::default()
    });
    let form = Form::new()
        .row(
            "&Server:",
            TextInput::fit(24).bind(&draft, |a| &mut a.server),
        )
        .row(
            "&User name:",
            TextInput::fit(24).bind(&draft, |a| &mut a.user),
        )
        .row_natural(
            "&Port:",
            NumberInput::fit(5).with_range(1.0, 65535.0).bind_with(
                &draft,
                |a| a.port.into(),
                |a, port| a.port = port as u16,
            ),
        )
        .unlabeled(Checkbox::fit("Use &TLS").bind(&draft, |a| &mut a.tls))
        .note("The port is usually 993 with TLS, and 143 without.");
    DialogFrame::submit(form, move |_| {
        let account = draft.get();
        if account.server.trim().is_empty() {
            return Err("Please enter the server's address.".into());
        }
        Ok(account)
    })
    .with_ok_label("&Add")
}

fn add_account(cx: &mut EventCtx, status: &Shared<String>) {
    cx.show_dialog("Add Account", account_dialog())
        .on_accept(clone!(status, move |_, account: Account| {
            status.set(format!(
                "Added {}@{}:{}.",
                account.user, account.server, account.port
            ));
        }));
}

/// One question after another, each answered before the next is asked: a
/// task, which awaits each dialog where its answer is needed.
fn flow(status: &Shared<String>) {
    spawn(clone!(status, async move {
        let choice = dialogs::show_choice("Close", "Save the changes to “Letter”?")
            .with_choice(Close::Save, "&Save")
            .with_choice(Close::Discard, "Do&n't Save")
            .with_default_button(0)
            .await;
        match choice {
            None => status.set("Kept the letter open.".into()),
            Some(Close::Discard) => status.set("Discarded the changes.".into()),
            Some(Close::Save) => {
                let name = dialogs::show_prompt("Save As", "&File name:", "Letter")
                    .non_empty("Please enter a name.")
                    .await;
                match name {
                    Some(name) => {
                        dialogs::show_info("Saved", format!("The letter is saved as “{name}”."))
                            .await;
                        status.set(format!("Saved as “{name}”."));
                    }
                    None => status.set("Didn't save after all.".into()),
                }
            }
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::mock::MockBackend;
    use saudade::{Event, Key, Modifiers, NamedKey};

    fn key(named: NamedKey, down: bool) -> Event {
        let key = Key::Named(named);
        let modifiers = Default::default();
        if down {
            Event::KeyDown { key, modifiers }
        } else {
            Event::KeyUp { key, modifiers }
        }
    }

    /// Alt with a letter: the launcher's buttons' mnemonics.
    fn alt(backend: &MockBackend, root: &mut Column, ch: char) {
        let modifiers = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        let key = Key::Char(ch);
        backend.dispatch(root, &Event::KeyDown { key, modifiers });
    }

    fn type_text(backend: &MockBackend, root: &mut Column, text: &str) {
        for ch in text.chars() {
            let modifiers = Default::default();
            backend.dispatch(root, &Event::Char { ch, modifiers });
        }
    }

    fn show_custom(value: &Shared<i32>, status: &Shared<String>) {
        let original = value.get();
        dialogs::show_dialog("Set value", number_dialog(value))
            .on_accept(clone!(value, status, move |_, ()| {
                status.set(format!("Kept the value at {}.", value.get()));
            }))
            .on_cancel(clone!(value, status, move |_| {
                value.set(original);
                status.set(format!("Reverted to {original}."));
            }));
    }

    /// Every dialog kind lays out and renders (main pass + popup pass) without
    /// panicking.
    #[test]
    fn every_dialog_kind_renders() {
        let (value, status, mut root) = build_app();
        let backend = MockBackend::new(320, 480);
        backend.render(&mut root);

        dialogs::show_info("Information", "Saved.");
        dialogs::show_warning("Warning", "Careful.");
        dialogs::show_error("Error", "Failed.");
        dialogs::show_message("Notice", "Plain.", DialogIcon::None);
        for _ in 0..4 {
            backend.render(&mut root);
            assert!(backend.close_dialog());
        }

        dialogs::show_confirm("Delete?", "Sure?", "Delete", |_| {});
        backend.render(&mut root);
        assert!(backend.close_dialog());

        show_custom(&value, &status);
        backend.render(&mut root);
        assert!(backend.close_dialog());

        dialogs::show_dialog("Add Account", account_dialog());
        backend.render(&mut root);
        assert!(backend.close_dialog());
    }

    /// Escape cancels the custom dialog and reverts the live-previewed value.
    #[test]
    fn custom_dialog_reverts_on_escape() {
        let (value, status, mut root) = build_app();
        let backend = MockBackend::new(320, 480);
        show_custom(&value, &status);
        backend.render(&mut root);

        value.set(80); // stand in for a slider drag
        backend.cancel_dialog(&mut root);

        assert_eq!(value.get(), 42, "Escape reverts to the opening value");
        assert!(backend.dialogs().is_empty(), "Escape closes the dialog");
        assert_eq!(status.get(), "Reverted to 42.");
    }

    /// Enter fires the default OK button on release, which keeps the value.
    #[test]
    fn custom_dialog_keeps_value_on_ok() {
        let (value, status, mut root) = build_app();
        let backend = MockBackend::new(320, 480);
        show_custom(&value, &status);
        backend.render(&mut root);

        value.set(80);
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));

        assert_eq!(value.get(), 80, "OK keeps the previewed value");
        assert!(backend.dialogs().is_empty(), "OK closes the dialog");
        assert_eq!(status.get(), "Kept the value at 80.");
    }

    /// The form checks the draft on OK, and hands it back once it is right.
    #[test]
    fn the_form_checks_the_account_and_hands_it_back() {
        let (_, status, mut root) = build_app();
        let backend = MockBackend::new(320, 480);
        backend.render(&mut root);
        alt(&backend, &mut root, 'f');
        assert_eq!(backend.dialogs()[0].title, "Add Account");

        // Enter from the empty Server field presses Add.
        backend.dispatch(&mut root, &key(NamedKey::Enter, true));
        backend.dispatch(&mut root, &key(NamedKey::Enter, false));
        assert_eq!(backend.dialogs().len(), 1, "no server: the form stays open");

        type_text(&backend, &mut root, "imap.example.com");
        backend.dispatch(&mut root, &key(NamedKey::Tab, true));
        type_text(&backend, &mut root, "ada");
        assert!(backend.click_dialog_button(&mut root, "Add"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(status.get(), "Added ada@imap.example.com:993.");
    }

    /// The flow asks for a name once Save is chosen, and tells what it did.
    #[test]
    fn the_flow_asks_one_thing_after_another() {
        let (_, status, mut root) = build_app();
        let backend = MockBackend::new(320, 480);
        backend.render(&mut root);
        alt(&backend, &mut root, 'l');
        assert_eq!(backend.dialogs()[0].title, "Close");

        assert!(backend.click_dialog_button(&mut root, "Save"));
        assert_eq!(backend.dialogs()[0].title, "Save As");
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert_eq!(backend.dialogs()[0].title, "Saved");
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(status.get(), "Saved as “Letter”.");
    }
}
