//! The app's own message box, over its root widget: what shows the boxes a
//! handler asks for with [`EventCtx::show_info`] and its siblings.

use crate::event::{Event, EventCtx};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::shared::Shared;
use crate::theme::Theme;
use crate::widget::{Pane, PopupRequest, Widget};
use crate::widgets::Dialog;

/// An app's root widget with a [`Dialog`] floating over it, as an overlay of
/// the app's own column would float — what [`App`](crate::App) runs, so that
/// any handler can show a message box without a `Dialog` of its own.
///
/// Everything is the content's — the layout, the focus, the panes — but while
/// the box is up it takes every event and the content's focus reads as
/// suspended, as it would under an overlay.
///
/// A box asked for while an event is dispatched through the host is shown as
/// soon as the dispatch is back here. One asked for anywhere else — an
/// [`on_update`](Widget::on_update) after the event, an item of the macOS menu
/// bar — the runtime hands to [`show_requested`] with the [`handle`](Self::handle)
/// it kept.
pub(crate) struct DialogHost {
    content: Box<dyn Widget>,
    dialog: Shared<Dialog>,
    /// Whether the content's focus is suspended for the box.
    suspended: bool,
}

impl DialogHost {
    pub(crate) fn new(content: Box<dyn Widget>) -> Self {
        Self {
            content,
            dialog: Shared::new(Dialog::new()),
            suspended: false,
        }
    }

    /// The dialog, for the runtime to show the boxes asked for outside an
    /// event with.
    pub(crate) fn handle(&self) -> Shared<Dialog> {
        self.dialog.clone()
    }

    fn dialog_up(&self) -> bool {
        self.dialog.captures_pointer()
    }

    /// Show the content's focus as suspended while the box is up, and as it
    /// was once it is gone.
    fn sync_focus(&mut self) {
        let up = self.dialog_up();
        if up != self.suspended {
            self.suspended = up;
            self.content.set_focused(!up);
        }
    }
}

/// Show the box a handler asked for on `ctx`, if one did, in `dialog` — and
/// repaint the window, which the box measures itself in before it opens.
pub(crate) fn show_requested(dialog: &Shared<Dialog>, ctx: &mut EventCtx) {
    if let Some(request) = ctx.dialog_request.take() {
        dialog.update(move |d| d.show_request(request));
        ctx.request_paint();
    }
}

impl Widget for DialogHost {
    fn bounds(&self) -> Rect {
        self.content.bounds()
    }

    fn paint_bounds(&self) -> Rect {
        self.content.paint_bounds()
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.sync_focus();
        self.content.paint(painter, theme);
        self.dialog.paint(painter, theme);
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.content.paint_overlay(painter, theme);
        self.dialog.paint_overlay(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.sync_focus();
        if self.dialog_up() {
            self.dialog.event(event, ctx);
        } else {
            self.content.event(event, ctx);
        }
        show_requested(&self.dialog, ctx);
        self.sync_focus();
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(self.content.as_mut());
        f(&mut self.dialog);
    }

    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.content.on_cancel(ctx);
    }

    fn captures_pointer(&self) -> bool {
        self.dialog_up() || self.content.captures_pointer()
    }

    fn focusable(&self) -> bool {
        self.content.focusable()
    }

    fn set_focused(&mut self, focused: bool) {
        self.content.set_focused(focused && !self.suspended);
    }

    fn accepts_accelerators(&self) -> bool {
        self.dialog.accepts_accelerators() || self.content.accepts_accelerators()
    }

    fn layout(&mut self, bounds: Rect) {
        self.content.layout(bounds);
        self.dialog.layout(bounds);
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        self.dialog
            .popup_request()
            .or_else(|| self.content.popup_request())
    }

    /// The content's popups, then the box's: a box shown from inside a dialog
    /// of the content's own is stacked on top of it.
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.content.collect_popups(out);
        self.dialog.collect_popups(out);
    }

    fn collect_panes(&self, out: &mut Vec<Pane>) {
        self.content.collect_panes(out);
    }

    fn paint_pane(&mut self, id: u64, painter: &mut Painter, theme: &Theme) {
        self.content.paint_pane(id, painter, theme);
    }

    fn focus_first(&mut self) -> bool {
        self.content.focus_first()
    }

    fn focus_last(&mut self) -> bool {
        self.content.focus_last()
    }

    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        self.content.focus_next(dir, ctx)
    }

    fn focus_count(&self) -> usize {
        self.content.focus_count()
    }

    fn paints_own_background(&self) -> bool {
        self.content.paints_own_background()
    }

    fn wants_ticks(&self) -> bool {
        self.dialog.wants_ticks() || self.content.wants_ticks()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Key, Modifiers, MouseButton, NamedKey};
    use crate::geometry::Point;
    use crate::mock::MockBackend;
    use crate::widget::PopupKind;
    use crate::widgets::{Button, Container};
    use std::cell::Cell;
    use std::rc::Rc;

    const SHOW: Rect = Rect::new(8, 8, 80, 24);
    const COUNT: Rect = Rect::new(100, 8, 80, 24);

    /// An app's window: a button that shows a box — whatever `show` does with
    /// the handler's context — and one that counts its clicks, under the host.
    fn window(
        show: impl FnMut(&mut EventCtx) + 'static,
    ) -> (MockBackend, DialogHost, Rc<Cell<usize>>) {
        let mut show = show;
        let clicks = Rc::new(Cell::new(0));
        let counted = clicks.clone();
        let content = Container::new(400, 300)
            .add(Button::new(SHOW, "Show").on_click(move |_, cx| show(cx)))
            .add(Button::new(COUNT, "Count").on_click(move |_, _| counted.set(counted.get() + 1)));
        let mut host = DialogHost::new(Box::new(content));
        let backend = MockBackend::new(400, 300);
        backend.render(&mut host);
        (backend, host, clicks)
    }

    fn click(backend: &MockBackend, host: &mut DialogHost, at: Point) {
        for event in [
            Event::PointerDown {
                pos: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            backend.dispatch(host, &event);
        }
    }

    fn center(r: Rect) -> Point {
        Point::new(r.x + r.w / 2, r.y + r.h / 2)
    }

    fn escape() -> Event {
        Event::KeyDown {
            key: Key::Named(NamedKey::Escape),
            modifiers: Modifiers::default(),
        }
    }

    /// The dialog windows the host asks the runtime for, bottom to top.
    fn dialogs(host: &DialogHost) -> Vec<PopupRequest> {
        let mut popups = Vec::new();
        host.collect_popups(&mut popups);
        popups.retain(|p| p.kind == PopupKind::Dialog);
        popups
    }

    #[test]
    fn a_handler_shows_a_box_without_a_dialog_of_its_own() {
        let (backend, mut host, _) = window(|cx| cx.show_info("Note", "Saved."));
        click(&backend, &mut host, center(SHOW));
        assert!(host.handle().with(Dialog::is_open), "the box is up at once");

        // It opens its window once a paint has measured its message.
        backend.render(&mut host);
        let shown = dialogs(&host);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title.as_deref(), Some("Note"));
    }

    #[test]
    fn the_box_takes_every_event_until_it_is_closed() {
        let (backend, mut host, clicks) = window(|cx| cx.show_warning("Careful", "Really?"));
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);

        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 0, "the window behind the box gets no click");

        backend.dispatch(&mut host, &escape());
        assert!(
            !host.handle().with(Dialog::is_open),
            "Escape closes the box"
        );
        assert!(dialogs(&host).is_empty());
        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 1, "and the window has its clicks back");
    }

    #[test]
    fn confirming_runs_the_handler_which_can_show_another_box() {
        let confirmed = Rc::new(Cell::new(false));
        let seen = confirmed.clone();
        let (backend, mut host, _) = window(move |cx| {
            let seen = seen.clone();
            cx.show_confirm("Delete", "Delete it?", "Yes", move |cx| {
                seen.set(true);
                cx.show_info("Deleted", "It is gone.");
            });
        });
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);
        let confirm = dialogs(&host).pop().expect("the confirmation is up").rect;

        // Yes and Cancel, each at least 70 wide, centered along the bottom
        // with 10 between them: Yes ends 5 left of the middle.
        let yes = Point::new(confirm.x + confirm.w / 2 - 40, confirm.bottom() - 16 - 13);
        click(&backend, &mut host, yes);
        assert!(confirmed.get(), "Yes runs the handler");

        backend.render(&mut host);
        let shown = dialogs(&host);
        assert_eq!(shown.len(), 1, "the confirmation gave way to the next box");
        assert_eq!(shown[0].title.as_deref(), Some("Deleted"));
    }

    #[test]
    fn cancelling_runs_nothing() {
        let confirmed = Rc::new(Cell::new(false));
        let seen = confirmed.clone();
        let (backend, mut host, _) = window(move |cx| {
            let seen = seen.clone();
            cx.show_confirm("Delete", "Delete it?", "Yes", move |_| seen.set(true));
        });
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);
        backend.dispatch(&mut host, &escape());
        assert!(!confirmed.get());
        assert!(!host.handle().with(Dialog::is_open));
    }

    #[test]
    fn a_box_asked_for_outside_the_root_is_shown_by_whoever_holds_the_handle() {
        let (backend, mut host, _) = window(|_| {});
        let mut ctx = EventCtx::new();
        ctx.show_error("Oops", "Something broke.");
        show_requested(&host.handle(), &mut ctx);
        assert!(ctx.paint_requested, "the window is repainted to open it");
        backend.render(&mut host);
        assert_eq!(dialogs(&host)[0].title.as_deref(), Some("Oops"));
    }

    #[test]
    fn without_a_host_the_mock_notes_the_box() {
        let backend = MockBackend::new(200, 100);
        let mut root = Container::new(200, 100).add(
            Button::new(SHOW, "Show")
                .on_click(|_, cx| cx.show_confirm("Quit", "Quit now?", "Quit", |cx| cx.close())),
        );
        backend.render(&mut root);
        let at = center(SHOW);
        for event in [
            Event::PointerDown {
                pos: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            backend.dispatch(&mut root, &event);
        }
        let shown = backend.take_dialog().expect("the click asked for a box");
        assert_eq!(shown.title, "Quit");
        assert_eq!(shown.affirm.as_deref(), Some("Quit"));
        assert_eq!(backend.take_dialog(), None, "taking it forgets it");
    }
}
