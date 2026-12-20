//! dialogs — a gallery of saudade's dialog facilities.
//!
//! A launcher window with one button per dialog kind:
//!
//! * **Message boxes** — [`EventCtx::show_info`] / [`EventCtx::show_warning`] /
//!   [`EventCtx::show_error`] / [`EventCtx::show_message`] (a plain, icon-less
//!   notice). Each opens in the dialog stack the [`App`] keeps over the window.
//! * **A confirmation box** — [`EventCtx::show_confirm`], whose affirmative
//!   button runs a handler and whose Cancel / Escape / window-close run
//!   [`ConfirmHandle::on_cancel`](saudade::ConfirmHandle::on_cancel).
//! * **A custom dialog** — [`EventCtx::show_modal`] hosting our own body. The
//!   body is just a [`Container`] of standard widgets (a slider + OK / Cancel),
//!   so no bespoke widget is needed; it previews a value live in the launcher
//!   while open, commits on [`ModalHandle::on_accept`](saudade::ModalHandle::on_accept),
//!   and reverts on [`ModalHandle::on_cancel`](saudade::ModalHandle::on_cancel)
//!   (Cancel, Escape, or the window's close button).

use std::cell::Cell;
use std::rc::Rc;

use saudade::{
    App, Button, Column, Container, DialogIcon, Event, EventCtx, Label, Painter, Rect, Redraw,
    Shared, Slider, Theme, Widget, WindowConfig, clone, shared,
};

const W: i32 = 320;
const H: i32 = 320;
/// Logical size of the custom dialog.
const CUSTOM_W: i32 = 280;
const CUSTOM_H: i32 = 160;
/// Standard launcher-button geometry.
const BTN_X: i32 = 16;
const BTN_W: i32 = W - 32;
const BTN_H: i32 = 26;

type SharedStatus = Shared<String>;
type SharedValue = Rc<Cell<i32>>;

fn main() {
    let (config, root) = window();
    App::new(config, root).run();
}

/// The window and the widget tree inside it, kept apart from `main` so
/// `examples/screenshots.rs` can render the same window offscreen.
pub fn window() -> (WindowConfig, impl Widget) {
    let (.., root) = build_app();
    (WindowConfig::new("Dialogs").with_size(W, H), root)
}

/// Assemble the launcher plus the shared state behind it. Returns the shared
/// handles too, so tests can drive and inspect the same tree the mock backend
/// renders.
fn build_app() -> (SharedValue, SharedStatus, Column) {
    let status: SharedStatus = shared("Pick a dialog to open.".to_string());
    let value: SharedValue = Rc::new(Cell::new(42));

    let mut y = 70;
    let mut next_row = || {
        let r = Rect::new(BTN_X, y, BTN_W, BTN_H);
        y += BTN_H + 6;
        r
    };

    let info = Button::new(next_row(), "Information message").on_click(clone!(
        status,
        move |_, cx| {
            cx.show_info("Information", "Your changes have been saved.");
            status.set("Showed an information box.".to_string());
        }
    ));
    let warning =
        Button::new(next_row(), "Warning message").on_click(clone!(status, move |_, cx| {
            cx.show_warning("Warning", "This may overwrite existing data.");
            status.set("Showed a warning box.".to_string());
        }));
    let error = Button::new(next_row(), "Error message").on_click(clone!(status, move |_, cx| {
        cx.show_error("Error", "The file could not be opened.");
        status.set("Showed an error box.".to_string());
    }));
    let plain = Button::new(next_row(), "Plain message (no icon)").on_click(clone!(
        status,
        move |_, cx| {
            cx.show_message(
                "Notice",
                "A plain message with no icon decoration.",
                DialogIcon::None,
            );
            status.set("Showed a plain box.".to_string());
        }
    ));
    let confirm_btn =
        Button::new(next_row(), "Confirmation\u{2026}").on_click(clone!(status, move |_, cx| {
            cx.show_confirm(
                "Delete file?",
                "This permanently deletes the file. This cannot be undone.",
                "Delete",
                clone!(status, move |_| {
                    status.set("Confirmed — the file was deleted.".to_string());
                }),
            )
            .on_cancel(clone!(status, move |_| {
                status.set("Cancelled — nothing was deleted.".to_string());
            }));
            status.set("Confirm or cancel the deletion\u{2026}".to_string());
        }));
    let custom_btn = Button::new(next_row(), "Custom dialog\u{2026}").on_click(clone!(
        value,
        status,
        move |_, cx| {
            open_custom(cx, &value, &status);
        }
    ));

    let buttons = Container::new(W, H)
        .add(info)
        .add(warning)
        .add(error)
        .add(plain)
        .add(confirm_btn)
        .add(custom_btn);

    let launcher = Launcher {
        value: value.clone(),
        status: status.clone(),
        buttons,
        rect: Rect::new(0, 0, 0, 0),
        shown: (value.get(), status.get()),
        redraw: Redraw::polling(),
    };

    // No dialog overlays needed: `EventCtx::show_*` opens every dialog in the
    // stack `App` keeps over the window.
    let root = Column::new().add_fill(launcher);

    (value, status, root)
}

fn open_custom(cx: &mut EventCtx, value: &SharedValue, status: &SharedStatus) {
    let original = value.get();
    cx.show_modal("Set value", NumberDialog::new(value.clone()))
        .on_accept(clone!(value, status, move |_, _| {
            status.set(format!("Kept the value at {}.", value.get()));
        }))
        .on_cancel(clone!(value, status, move |_| {
            value.set(original);
            status.set(format!("Reverted to {original}."));
        }));
}

// ============================================================================
// Launcher — the main window: a heading, the live value, the launcher buttons,
// and a status line. A custom widget so the value / status text can be read
// straight from the shared state at paint time — and repainted, in
// `on_update`, when the dialogs change it.
// ============================================================================

struct Launcher {
    value: SharedValue,
    status: SharedStatus,
    buttons: Container,
    rect: Rect,
    /// The value and the status as the last `on_update` saw them.
    shown: (i32, String),
    /// Polls: `on_update` runs after every event.
    redraw: Redraw,
}

impl Launcher {
    fn value_rect(&self) -> Rect {
        Rect::new(self.rect.x, self.rect.y + 40, self.rect.w, 20)
    }

    fn status_rect(&self) -> Rect {
        Rect::new(self.rect.x, self.rect.bottom() - 26, self.rect.w, 20)
    }
}

impl Widget for Launcher {
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.buttons);
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = bounds;
        self.buttons.layout(bounds);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.text(
            self.rect.x + 16,
            self.rect.y + 14,
            "Dialogs",
            16.0,
            theme.text,
        );
        painter.text(
            self.rect.x + 16,
            self.rect.y + 40,
            &format!("Current value: {}", self.value.get()),
            theme.font_size,
            theme.text,
        );
        self.buttons.paint(painter, theme);
        painter.text(
            self.rect.x + 16,
            self.rect.bottom() - 26,
            &self.status.get(),
            theme.font_size,
            theme.disabled_text,
        );
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.buttons.event(event, ctx);
    }

    /// The value and the status change in the buttons' and the dialogs'
    /// handlers: repaint their lines when they did.
    fn on_update(&mut self, ctx: &mut EventCtx) {
        if self.value.get() != self.shown.0 {
            self.shown.0 = self.value.get();
            ctx.request_paint_rect(self.value_rect());
        }
        if self.status.with(|status| *status != self.shown.1) {
            self.shown.1 = self.status.get();
            ctx.request_paint_rect(self.status_rect());
        }
    }

    fn focusable(&self) -> bool {
        self.buttons.focusable()
    }

    fn focus_first(&mut self) -> bool {
        self.buttons.focus_first()
    }

    fn captures_pointer(&self) -> bool {
        self.buttons.captures_pointer()
    }
}

// ============================================================================
// NumberDialog — a custom modal body. Just a Container of standard widgets that
// previews `value` live (the launcher reads it while the dialog is open), keeps
// the change on OK, and reverts it on Cancel / Escape / window-close.
// ============================================================================

struct NumberDialog {
    value: SharedValue,
    body: Container,
    rect: Rect,
    /// The value its readout showed at the last `on_update`.
    shown: i32,
    /// Polls: `on_update` runs after every event.
    redraw: Redraw,
}

impl NumberDialog {
    fn new(value: SharedValue) -> Self {
        let original = value.get();
        let local = Rect::new(0, 0, CUSTOM_W, CUSTOM_H);

        // The slider writes the shared value live, so both this dialog's readout
        // and the launcher behind it update as it moves.
        let slider = Slider::new(Self::slider_rect(local), 0, 100)
            .with_value(original)
            .on_change(clone!(value, move |_, _, v| value.set(v)));
        let ok = Button::new(Self::ok_rect(local), "OK")
            .with_default(true)
            .on_click(|_, cx| cx.request_accept());
        let cancel = Button::new(Self::cancel_rect(local), "Cancel")
            .on_click(|_, cx| cx.request_cancel());

        let body = Container::new(CUSTOM_W, CUSTOM_H)
            .add(Label::new(
                Rect::new(16, 14, CUSTOM_W - 32, 16),
                "Drag to set the value (previews live):",
            ))
            .add(slider)
            .add(ok)
            .add(cancel);

        Self {
            redraw: Redraw::polling(),
            value,
            body,
            // As big as the dialog it fills, until it is laid out there.
            rect: local,
            shown: original,
        }
    }

    /// Where the value shows, big, above the slider.
    fn readout_rect(base: Rect) -> Rect {
        Rect::new(base.x, base.y + 36, base.w, 32)
    }

    fn slider_rect(base: Rect) -> Rect {
        Rect::new(base.x + 16, base.y + 84, base.w - 32, 20)
    }

    fn ok_rect(base: Rect) -> Rect {
        Rect::new(
            base.right() - 16 - 70 - 10 - 70,
            base.bottom() - 16 - 26,
            70,
            26,
        )
    }

    fn cancel_rect(base: Rect) -> Rect {
        Rect::new(base.right() - 16 - 70, base.bottom() - 16 - 26, 70, 26)
    }
}

impl Widget for NumberDialog {
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.body);
    }

    fn bounds(&self) -> Rect {
        self.rect
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = bounds;
        self.body.layout(bounds);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.text_centered(
            Self::readout_rect(self.rect),
            &self.value.get().to_string(),
            28.0,
            theme.text,
        );
        self.body.paint(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.body.event(event, ctx);
    }

    /// The slider's handler sets the value: repaint the readout when it did.
    fn on_update(&mut self, ctx: &mut EventCtx) {
        if self.value.get() != self.shown {
            self.shown = self.value.get();
            ctx.request_paint_rect(Self::readout_rect(self.rect));
        }
    }

    fn focusable(&self) -> bool {
        self.body.focusable()
    }

    fn focus_first(&mut self) -> bool {
        self.body.focus_first()
    }

    fn captures_pointer(&self) -> bool {
        self.body.captures_pointer()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use saudade::dialogs;
    use saudade::mock::MockBackend;
    use saudade::{Key, NamedKey};

    fn show_custom(value: &SharedValue, status: &SharedStatus) {
        let original = value.get();
        dialogs::show_modal("Set value", NumberDialog::new(value.clone()))
            .on_accept(clone!(value, status, move |_, _| {
                status.set(format!("Kept the value at {}.", value.get()));
            }))
            .on_cancel(clone!(value, status, move |_| {
                value.set(original);
                status.set(format!("Reverted to {original}."));
            }));
    }

    fn key(named: NamedKey, down: bool) -> Event {
        let key = Key::Named(named);
        let modifiers = Default::default();
        if down {
            Event::KeyDown { key, modifiers }
        } else {
            Event::KeyUp { key, modifiers }
        }
    }

    /// Every dialog kind lays out and renders (main pass + popup pass) without
    /// panicking — including the confirm box, which nothing else exercises.
    #[test]
    fn every_dialog_kind_renders() {
        let (value, status, mut root) = build_app();
        let backend = MockBackend::new(W, H);
        backend.render(&mut root);

        dialogs::show_info("Information", "Saved.");
        backend.render(&mut root);
        assert!(backend.close_dialog());

        dialogs::show_warning("Warning", "Careful.");
        backend.render(&mut root);
        assert!(backend.close_dialog());

        dialogs::show_error("Error", "Failed.");
        backend.render(&mut root);
        assert!(backend.close_dialog());

        dialogs::show_message("Notice", "Plain.", DialogIcon::None);
        backend.render(&mut root);
        assert!(backend.close_dialog());

        dialogs::show_confirm("Delete?", "Sure?", "Delete", |_| {});
        backend.render(&mut root);
        assert!(backend.close_dialog());

        show_custom(&value, &status);
        backend.render(&mut root);
        assert!(backend.close_dialog());
    }

    /// Escape cancels the custom dialog and reverts the live-previewed value —
    /// driven through the `ModalHandle::on_cancel` handler by a real Escape.
    #[test]
    fn custom_dialog_reverts_on_escape() {
        let (value, status, mut root) = build_app();
        let backend = MockBackend::new(W, H);
        show_custom(&value, &status);
        backend.render(&mut root); // lays the dialog out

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
        let backend = MockBackend::new(W, H);
        show_custom(&value, &status);
        backend.render(&mut root);

        value.set(80);
        backend.dispatch(&mut root, &key(NamedKey::Enter, true)); // arms OK
        backend.dispatch(&mut root, &key(NamedKey::Enter, false)); // fires it

        assert_eq!(value.get(), 80, "OK keeps the previewed value");
        assert!(backend.dialogs().is_empty(), "OK closes the dialog");
        assert_eq!(status.get(), "Kept the value at 80.");
    }
    /// Runs `poke` on a tick before handing it on, as a handler changing the
    /// shared state in the middle of an event would.
    struct Poke<W> {
        inner: W,
        poke: Box<dyn FnMut()>,
    }

    impl<W: Widget> Widget for Poke<W> {
        fn bounds(&self) -> Rect {
            self.inner.bounds()
        }
        fn layout(&mut self, bounds: Rect) {
            self.inner.layout(bounds);
        }
        fn paint(&mut self, painter: &mut saudade::Painter, theme: &Theme) {
            self.inner.paint(painter, theme);
        }
        fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
            if matches!(event, Event::Tick) {
                (self.poke)();
            }
            self.inner.event(event, ctx);
        }
        fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
            f(&mut self.inner);
        }
    }

    /// What the dialogs set on the shared value and status, the launcher
    /// repaints by itself — just those lines, as the damage check confirms.
    #[test]
    fn the_launcher_repaints_the_lines_the_dialogs_change() {
        let (.., value, status, root) = build_app();
        let font = include_bytes!("../tests/fonts/DejaVuSans.ttf").to_vec();
        let backend = MockBackend::new(W, H)
            .with_sans_font(saudade::Font::from_sans_bytes(font).expect("bundled DejaVuSans.ttf"))
            .with_damage_check(true);
        let step = Rc::new(Cell::new(0));
        let mut root = Poke {
            inner: root,
            poke: Box::new(clone!(step, move || match step.get() {
                1 => status.set("Something else.".to_string()),
                2 => value.set(7),
                _ => {}
            })),
        };
        backend.render(&mut root);

        step.set(1);
        let damage = backend.dispatch(&mut root, &Event::Tick).damage;
        assert_eq!(damage.rects().len(), 1, "the status line: {damage:?}");

        step.set(2);
        let damage = backend.dispatch(&mut root, &Event::Tick).damage;
        assert_eq!(damage.rects().len(), 1, "the value line: {damage:?}");
    }
}
