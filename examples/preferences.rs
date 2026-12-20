//! preferences — a Preferences dialog, as a desktop app has one.
//!
//! The main window says what the preferences are and opens the dialog. The
//! dialog changes them as its controls are used, the way Preferences do, and
//! closes with Close:
//!
//! * **A list with its buttons.** The mail accounts, filled from the model
//!   ([`List::with_items_from`]); Add… and Edit… open a form over the
//!   dialog, and Remove asks first. Edit and Remove are enabled only while an
//!   account is selected ([`WidgetExt::enabled_when`]).
//! * **A nested form.** The account form is a [`Form`] of controls bound to a
//!   draft account ([`ValueWidget::bind`]), which [`DialogFrame::submit`]
//!   checks and hands back as the dialog's result.
//! * **A group enabled from a model.** The sync settings are greyed out,
//!   captions and all, until "Sync automatically" is checked
//!   ([`Form::enabled_group`]).
//! * **A control of the app's own.** The highlight color is picked from a row
//!   of swatches, a widget written here, which binds to the model like the
//!   built-in controls because it is a [`ValueWidget`] too.

use saudade::{
    App, Button, Checkbox, Color, Column, DialogFrame, DialogFrameBuilder, Dropdown, Event,
    EventCtx, Form, Key, Label, List, MouseButton, NamedKey, Painter, Rect, Redraw, Row, Shared,
    TextInput, Theme, ValueWidget, Widget, WidgetExt, WindowConfig, clone, shared,
};

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let (_, root) = build_app();
    (WindowConfig::new("Preferences"), root)
}

/// A mail account.
#[derive(Clone, Debug, Default, PartialEq)]
struct Account {
    name: String,
    server: String,
    user: String,
}

/// How often to sync.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Every {
    Minute,
    Quarter,
    Hour,
}

impl Every {
    const ALL: [Every; 3] = [Every::Minute, Every::Quarter, Every::Hour];
    const LABELS: [&'static str; 3] = ["minute", "15 minutes", "hour"];
}

/// What the preferences hold.
#[derive(Clone, Debug, PartialEq)]
struct Prefs {
    accounts: Vec<Account>,
    sync: bool,
    every: Every,
    wifi_only: bool,
    /// An index into [`PALETTE`].
    highlight: usize,
}

const PALETTE: [Color; 6] = [
    Color::rgb(0x00, 0x00, 0x80),
    Color::rgb(0x00, 0x80, 0x80),
    Color::rgb(0x00, 0x80, 0x00),
    Color::rgb(0x80, 0x80, 0x00),
    Color::rgb(0x80, 0x00, 0x00),
    Color::rgb(0x80, 0x00, 0x80),
];

fn build_app() -> (Shared<Prefs>, Column) {
    let prefs = shared(Prefs {
        accounts: vec![Account {
            name: "Work".into(),
            server: "imap.example.com".into(),
            user: "ada".into(),
        }],
        sync: false,
        every: Every::Quarter,
        wifi_only: true,
        highlight: 0,
    });
    let root = Column::new()
        .with_padding(16)
        .with_spacing(8)
        .add(Label::from(clone!(prefs, move || summary(&prefs.get()))))
        .add(
            Button::fit("&Preferences…")
                .with_default(true)
                .on_click(clone!(prefs, move |_, cx| {
                    cx.show_dialog("Preferences", preferences(&prefs));
                })),
        );
    (prefs, root)
}

/// What the main window says about the preferences.
fn summary(prefs: &Prefs) -> String {
    let accounts = match prefs.accounts.len() {
        1 => "1 account".to_string(),
        n => format!("{n} accounts"),
    };
    let sync = if prefs.sync {
        let i = Every::ALL
            .iter()
            .position(|e| *e == prefs.every)
            .unwrap_or(0);
        format!("synced every {}", Every::LABELS[i])
    } else {
        "synced by hand".to_string()
    };
    format!("{accounts}, {sync}.")
}

/// The Preferences dialog: it changes `prefs` as its controls are used.
fn preferences(prefs: &Shared<Prefs>) -> DialogFrameBuilder {
    let list = List::new(Rect::sized(220, 96))
        .with_items_from(clone!(prefs, move || {
            prefs.with(|p| {
                p.accounts
                    .iter()
                    .enumerate()
                    .map(|(i, a)| (i, a.name.clone()))
                    .collect::<Vec<_>>()
            })
        }))
        .shared();
    let selected = clone!(list, move || list.with(List::selected_key::<usize>));

    let buttons = Column::new()
        .with_spacing(6)
        .add(Button::fit("&Add…").on_click(clone!(prefs, move |_, cx| {
            cx.show_dialog("Add Account", account_form(Account::default()))
                .on_accept(clone!(prefs, move |_, account| {
                    prefs.update(move |p| p.accounts.push(account))
                }));
        })))
        .add(
            Button::fit("&Edit…")
                .on_click(clone!(prefs, selected, move |_, cx| {
                    let Some(i) = selected() else { return };
                    let account = prefs.with(|p| p.accounts[i].clone());
                    cx.show_dialog("Edit Account", account_form(account))
                        .on_accept(clone!(prefs, move |_, account| {
                            prefs.update(move |p| p.accounts[i] = account)
                        }));
                }))
                .enabled_when(clone!(selected, move || selected().is_some())),
        )
        .add(
            Button::fit("&Remove")
                .on_click(clone!(prefs, selected, move |_, cx| {
                    let Some(i) = selected() else { return };
                    let name = prefs.with(|p| p.accounts[i].name.clone());
                    cx.show_confirm(
                        "Remove Account",
                        format!("Remove the account “{name}”?"),
                        "&Remove",
                        clone!(prefs, move |_| {
                            prefs.update(move |p| {
                                p.accounts.remove(i);
                            })
                        }),
                    );
                }))
                .enabled_when(clone!(selected, move || selected().is_some())),
        );

    let sync_on = clone!(prefs, move || prefs.with(|p| p.sync));
    let form = Form::new()
        .row_top(
            "Acc&ounts:",
            Row::new().with_spacing(8).add(list).add(buttons),
        )
        .unlabeled(Checkbox::fit("&Sync automatically").bind(prefs, |p| &mut p.sync))
        .enabled_group(sync_on, |form| {
            form.push_row_natural(
                "E&very:",
                Dropdown::fit().with_items(Every::LABELS).bind_with(
                    prefs,
                    |p| Every::ALL.iter().position(|e| *e == p.every).unwrap_or(0),
                    |p, i| p.every = Every::ALL[i],
                ),
            );
            form.push_unlabeled(Checkbox::fit("Only on &Wi-Fi").bind(prefs, |p| &mut p.wifi_only));
        })
        .row_natural(
            "&Highlight:",
            Swatches::new(&PALETTE).bind(prefs, |p| &mut p.highlight),
        );
    DialogFrame::close(form)
}

/// The account form, starting out from `account`: hands back the account
/// edited once it has a name and a server.
fn account_form(account: Account) -> DialogFrameBuilder<Account> {
    let draft = shared(account);
    let form = Form::new()
        .row("&Name:", TextInput::fit(24).bind(&draft, |a| &mut a.name))
        .row(
            "&Server:",
            TextInput::fit(24).bind(&draft, |a| &mut a.server),
        )
        .row(
            "&User name:",
            TextInput::fit(24).bind(&draft, |a| &mut a.user),
        );
    DialogFrame::submit(form, move |_| {
        let account = draft.get();
        if account.name.trim().is_empty() {
            return Err("Please give the account a name.".into());
        }
        if account.server.trim().is_empty() {
            return Err("Please enter the server's address.".into());
        }
        Ok(account)
    })
}

// ============================================================================
// Swatches — a control of the app's own: a row of colors to pick one from.
// It binds to a model like any built-in control because it is a ValueWidget:
// it says what its value is, how to show another, and how to hear of the
// user changing it.
// ============================================================================

const SWATCH: i32 = 18;
const GAP: i32 = 4;

type PickHandler = Box<dyn FnMut(&mut Swatches, &mut EventCtx, &usize)>;

struct Swatches {
    colors: Vec<Color>,
    picked: usize,
    focused: bool,
    enabled: bool,
    rect: Rect,
    on_pick: Vec<PickHandler>,
    redraw: Redraw,
}

impl Swatches {
    fn new(colors: &[Color]) -> Self {
        let n = colors.len() as i32;
        Self {
            colors: colors.to_vec(),
            picked: 0,
            focused: false,
            enabled: true,
            rect: Rect::sized(n * SWATCH + (n - 1) * GAP + 4, SWATCH + 4),
            on_pick: Vec::new(),
            redraw: Redraw::new(),
        }
    }

    fn swatch(&self, i: usize) -> Rect {
        let x = self.rect.x + 2 + i as i32 * (SWATCH + GAP);
        Rect::new(x, self.rect.y + 2, SWATCH, SWATCH)
    }

    /// The user picked `i`: show it, and tell the handlers.
    fn pick(&mut self, i: usize, ctx: &mut EventCtx) {
        if i == self.picked || i >= self.colors.len() {
            return;
        }
        self.set_value(i);
        let mut handlers = std::mem::take(&mut self.on_pick);
        for handler in &mut handlers {
            handler(self, ctx, &i);
        }
        self.on_pick = handlers;
        ctx.note_handler_ran();
    }
}

impl ValueWidget for Swatches {
    type Value = usize;

    fn value(&self) -> usize {
        self.picked
    }

    fn set_value(&mut self, value: usize) {
        if value != self.picked {
            self.picked = value;
            self.redraw.request_rect(self.rect.inset(-2));
        }
    }

    fn on_edit(mut self, handler: impl FnMut(&mut Self, &mut EventCtx, &usize) + 'static) -> Self {
        self.on_pick.push(Box::new(handler));
        self
    }
}

impl Widget for Swatches {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = Rect::new(bounds.x, bounds.y, self.rect.w, self.rect.h);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        for (i, color) in self.colors.iter().enumerate() {
            let r = self.swatch(i);
            let color = if self.enabled {
                *color
            } else {
                theme.disabled_text
            };
            painter.fill_rect(r, color);
            painter.stroke_rect(r, theme.border);
        }
        let picked = self.swatch(self.picked).inset(-2);
        painter.stroke_rect(picked, theme.text);
        if self.focused {
            painter.focus_rect(self.rect, theme.text);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.enabled {
            return;
        }
        match event {
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                ..
            } if self.rect.contains(*pos) => {
                ctx.request_focus();
                if let Some(i) = (0..self.colors.len()).find(|&i| self.swatch(i).contains(*pos)) {
                    self.pick(i, ctx);
                }
            }
            Event::KeyDown { key, .. } if self.focused => match key {
                Key::Named(NamedKey::Left) => self.pick(self.picked.saturating_sub(1), ctx),
                Key::Named(NamedKey::Right) => self.pick(self.picked + 1, ctx),
                _ => {}
            },
            _ => {}
        }
    }

    fn focusable(&self) -> bool {
        self.enabled
    }

    fn set_focused(&mut self, focused: bool) {
        if focused != self.focused {
            self.focused = focused;
            self.redraw.request_rect(self.rect.inset(-2));
        }
    }

    fn set_enabled(&mut self, enabled: bool) {
        if enabled != self.enabled {
            self.enabled = enabled;
            self.redraw.request_rect(self.rect.inset(-2));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::Modifiers;
    use saudade::mock::MockBackend;

    fn alt(backend: &MockBackend, root: &mut Column, ch: char) {
        let modifiers = Modifiers {
            alt: true,
            ..Modifiers::default()
        };
        backend.dispatch(
            root,
            &Event::KeyDown {
                key: Key::Char(ch),
                modifiers,
            },
        );
    }

    fn key(backend: &MockBackend, root: &mut Column, named: NamedKey) {
        let (key, modifiers) = (Key::Named(named), Modifiers::default());
        backend.dispatch(root, &Event::KeyDown { key, modifiers });
        backend.dispatch(root, &Event::KeyUp { key, modifiers });
    }

    fn type_text(backend: &MockBackend, root: &mut Column, text: &str) {
        for ch in text.chars() {
            let modifiers = Modifiers::default();
            backend.dispatch(root, &Event::Char { ch, modifiers });
        }
    }

    fn open() -> (Shared<Prefs>, Column, MockBackend) {
        let (prefs, mut root) = build_app();
        let backend = MockBackend::new(320, 120);
        backend.render(&mut root);
        key(&backend, &mut root, NamedKey::Enter);
        assert_eq!(backend.dialogs()[0].title, "Preferences");
        (prefs, root, backend)
    }

    #[test]
    fn the_summary_follows_the_preferences() {
        let mut prefs = build_app().0.get();
        assert_eq!(summary(&prefs), "1 account, synced by hand.");
        prefs.sync = true;
        prefs.accounts.push(Account::default());
        assert_eq!(summary(&prefs), "2 accounts, synced every 15 minutes.");
    }

    #[test]
    fn an_account_is_added_through_the_nested_form() {
        let (prefs, mut root, backend) = open();
        alt(&backend, &mut root, 'a');
        assert_eq!(
            backend.dialogs().len(),
            2,
            "the form opens over Preferences"
        );

        key(&backend, &mut root, NamedKey::Enter);
        assert_eq!(backend.dialogs().len(), 2, "no name: the form stays open");
        type_text(&backend, &mut root, "Home");
        key(&backend, &mut root, NamedKey::Tab);
        type_text(&backend, &mut root, "mail.example.org");
        key(&backend, &mut root, NamedKey::Enter);
        assert_eq!(backend.dialogs().len(), 1, "back to Preferences");
        assert_eq!(prefs.with(|p| p.accounts[1].name.clone()), "Home");
    }

    #[test]
    fn the_sync_settings_follow_the_checkbox() {
        let (prefs, mut root, backend) = open();
        alt(&backend, &mut root, 'v');
        assert!(
            !prefs.with(|p| p.sync),
            "a disabled group's mnemonics are off"
        );

        alt(&backend, &mut root, 's');
        assert!(prefs.with(|p| p.sync), "Alt+S checks the box");
        alt(&backend, &mut root, 'w');
        assert!(
            !prefs.with(|p| p.wifi_only),
            "Alt+W reaches the enabled group"
        );
    }

    #[test]
    fn edit_and_remove_need_a_selection() {
        let (prefs, mut root, backend) = open();
        alt(&backend, &mut root, 'r');
        assert_eq!(
            backend.dialogs().len(),
            1,
            "nothing selected: Remove is disabled"
        );

        alt(&backend, &mut root, 'o'); // to the list
        key(&backend, &mut root, NamedKey::Down);
        alt(&backend, &mut root, 'r');
        assert_eq!(backend.dialogs()[1].title, "Remove Account");
        assert!(backend.click_dialog_button(&mut root, "Remove"));
        assert!(prefs.with(|p| p.accounts.is_empty()));
    }

    #[test]
    fn the_swatches_bind_like_a_built_in_control() {
        let (prefs, mut root, backend) = open();
        alt(&backend, &mut root, 'h');
        key(&backend, &mut root, NamedKey::Right);
        key(&backend, &mut root, NamedKey::Right);
        assert_eq!(prefs.with(|p| p.highlight), 2);
    }
}
