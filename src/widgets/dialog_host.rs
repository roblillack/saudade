//! The app's own dialogs, over its root widget: what opens the message boxes
//! and dialogs a handler asks for with [`EventCtx::show_info`],
//! [`EventCtx::show_modal`] and their siblings.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::DerefMut;
use std::rc::Rc;

use crate::event::{Event, EventCtx};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::theme::Theme;
use crate::widget::{Pane, PopupRequest, Widget};
use crate::widgets::{Dialog, DialogIcon, MessageRequest, Modal, ModalRequest};

/// What a handler asked to have opened, on its [`EventCtx`].
pub(crate) enum DialogRequest {
    /// A message or confirmation box: [`EventCtx::show_info`] and its
    /// siblings, [`EventCtx::show_confirm`].
    Message(MessageRequest),
    /// A dialog of the app's own: [`EventCtx::show_modal`].
    Modal(ModalRequest),
}

/// How far each dialog of the stack is moved from the one beneath it, right
/// and down, in logical pixels. A dialog's window is placed by the window
/// manager, so this doesn't show; it keeps two dialogs of the same size apart
/// in the popup pass, which tells a dialog's window by its rectangle.
const CASCADE: i32 = 1;

/// The dialogs a [`DialogHost`] keeps over its content, and the boxes waiting
/// to be shown.
pub(crate) struct Dialogs {
    /// The open dialogs, bottom to top. Only the top one gets events.
    open: Vec<Entry>,
    /// Message and confirmation boxes asked for while another one was on top,
    /// in the order they were asked for.
    waiting: VecDeque<MessageRequest>,
    /// The bounds the content was last laid out at: what a dialog is centered
    /// over.
    bounds: Rect,
    /// Whether the content's focus is suspended for the dialogs.
    suspended: bool,
    /// How many dialogs have been opened, ever: what tells whether one opened.
    opened: usize,
}

/// One open dialog.
struct Entry {
    /// A [`Dialog`] or a [`Modal`].
    window: Box<dyn Widget>,
    /// Whether it is a message or confirmation box, which others wait behind.
    message: bool,
    /// What it shows, for [`MockBackend::dialogs`](crate::mock::MockBackend::dialogs).
    shown: ShownDialog,
}

impl Entry {
    /// A dialog is open while it holds the pointer: a [`Modal`] exactly while
    /// it is open, a [`Dialog`] from when it is shown.
    fn is_open(&self) -> bool {
        self.window.captures_pointer()
    }
}

/// A dialog an app has open: one of those the
/// [`MockBackend`](crate::mock::MockBackend) keeps, as
/// [`MockBackend::dialogs`](crate::mock::MockBackend::dialogs) reports them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownDialog {
    /// The title of its window.
    pub title: String,
    /// What a message or confirmation box says; `None` for a dialog opened
    /// with [`EventCtx::show_modal`].
    pub message: Option<String>,
    /// A message or confirmation box's icon; `None` for a dialog opened with
    /// [`EventCtx::show_modal`].
    pub icon: Option<DialogIcon>,
    /// The affirmative button's label, for a confirmation box; `None`
    /// otherwise.
    pub affirm: Option<String>,
}

pub(crate) type DialogsHandle = Rc<RefCell<Dialogs>>;

impl Dialogs {
    pub(crate) fn handle() -> DialogsHandle {
        Rc::new(RefCell::new(Self {
            open: Vec::new(),
            waiting: VecDeque::new(),
            bounds: Rect::new(0, 0, 0, 0),
            suspended: false,
            opened: 0,
        }))
    }

    /// What is open, bottom to top.
    pub(crate) fn shown(&self) -> Vec<ShownDialog> {
        self.open.iter().map(|e| e.shown.clone()).collect()
    }

    fn top(&mut self) -> Option<&mut Entry> {
        self.open.last_mut()
    }

    fn top_is_message(&self) -> bool {
        self.open.last().is_some_and(|e| e.message)
    }

    /// The bounds the dialog at `depth` in the stack is centered over.
    fn bounds_at(&self, depth: usize) -> Rect {
        let shift = CASCADE * (depth as i32 + 1);
        Rect::new(
            self.bounds.x + shift,
            self.bounds.y + shift,
            self.bounds.w,
            self.bounds.h,
        )
    }

    /// Open what the handlers asked for on `ctx`, and repaint the window if
    /// anything opened: a message box measures itself in a paint before its
    /// window opens.
    pub(crate) fn take_requests(&mut self, ctx: &mut EventCtx) {
        let before = self.opened;
        self.prune();
        for request in std::mem::take(&mut ctx.dialog_requests) {
            match request {
                DialogRequest::Message(message) if self.top_is_message() => {
                    self.waiting.push_back(message)
                }
                DialogRequest::Message(message) => self.open_message(message),
                DialogRequest::Modal(modal) => self.open_modal(modal),
            }
        }
        if self.opened != before {
            ctx.request_paint();
        }
    }

    /// Forget the dialogs that closed, and show the box waiting next once no
    /// box is on top any more.
    fn prune(&mut self) {
        self.open.retain(Entry::is_open);
        if !self.top_is_message()
            && let Some(message) = self.waiting.pop_front()
        {
            self.open_message(message);
        }
    }

    fn open_message(&mut self, request: MessageRequest) {
        let shown = ShownDialog {
            title: request.title().to_string(),
            message: Some(request.message_text().to_string()),
            icon: Some(request.icon()),
            affirm: request.affirm().map(str::to_string),
        };
        let mut dialog = Dialog::new();
        dialog.layout(self.bounds_at(self.open.len()));
        dialog.show_request(request);
        self.opened += 1;
        self.open.push(Entry {
            window: Box::new(dialog),
            message: true,
            shown,
        });
    }

    fn open_modal(&mut self, request: ModalRequest) {
        let mut modal = Modal::new();
        modal.layout(self.bounds_at(self.open.len()));
        modal.open_request(request);
        let shown = ShownDialog {
            title: modal.title().to_string(),
            message: None,
            icon: None,
            affirm: None,
        };
        self.opened += 1;
        self.open.push(Entry {
            window: Box::new(modal),
            message: false,
            shown,
        });
    }

    /// Show the content's focus as suspended while a dialog is up, and as it
    /// was once they are all gone.
    fn sync_focus(&mut self, content: &mut dyn Widget) {
        let up = !self.open.is_empty();
        if up != self.suspended {
            self.suspended = up;
            content.set_focused(!up);
        }
    }
}

/// An app's root widget with its own dialogs floating over it, as overlays of
/// the app's own column would float: what [`App`](crate::App) runs, around
/// the root it owns, and what [`MockBackend`](crate::mock::MockBackend) puts
/// around the tree it is handed for each call.
///
/// Everything is the content's — the layout, the focus, the panes — but while
/// a dialog is up the top one takes every event and the content's focus reads
/// as suspended, as it would under an overlay.
///
/// What a handler asks for while an event is dispatched through the host is
/// opened as soon as the dispatch is back here. What is asked for anywhere
/// else — an [`on_update`](Widget::on_update) after the event, an item of the
/// macOS menu bar — the runtime opens with [`show_requested`], through the
/// [`DialogsHandle`] it kept.
pub(crate) struct DialogHost<C> {
    content: C,
    dialogs: DialogsHandle,
}

impl<C> DialogHost<C> {
    pub(crate) fn new(content: C, dialogs: DialogsHandle) -> Self {
        Self { content, dialogs }
    }
}

/// Open what a handler asked for on `ctx` outside a dispatch through the
/// [`DialogHost`] that keeps `dialogs`.
pub(crate) fn show_requested(dialogs: &DialogsHandle, ctx: &mut EventCtx) {
    if !ctx.dialog_requests.is_empty() {
        dialogs.borrow_mut().take_requests(ctx);
    }
}

impl<'a, C> Widget for DialogHost<C>
where
    C: DerefMut<Target = dyn Widget + 'a>,
{
    fn bounds(&self) -> Rect {
        self.content.bounds()
    }

    fn paint_bounds(&self) -> Rect {
        self.content.paint_bounds()
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        let mut dialogs = self.dialogs.borrow_mut();
        dialogs.sync_focus(&mut *self.content);
        self.content.paint(painter, theme);
        for entry in &mut dialogs.open {
            entry.window.paint(painter, theme);
        }
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.content.paint_overlay(painter, theme);
        for entry in &mut self.dialogs.borrow_mut().open {
            entry.window.paint_overlay(painter, theme);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        let mut dialogs = self.dialogs.borrow_mut();
        dialogs.sync_focus(&mut *self.content);
        match dialogs.top() {
            Some(top) => top.window.event(event, ctx),
            None => self.content.event(event, ctx),
        }
        dialogs.take_requests(ctx);
        dialogs.sync_focus(&mut *self.content);
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut *self.content);
        for entry in &mut self.dialogs.borrow_mut().open {
            f(entry.window.as_mut());
        }
    }

    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.content.on_cancel(ctx);
    }

    fn captures_pointer(&self) -> bool {
        !self.dialogs.borrow().open.is_empty() || self.content.captures_pointer()
    }

    fn focusable(&self) -> bool {
        self.content.focusable()
    }

    fn set_focused(&mut self, focused: bool) {
        let suspended = self.dialogs.borrow().suspended;
        self.content.set_focused(focused && !suspended);
    }

    fn accepts_accelerators(&self) -> bool {
        !self.dialogs.borrow().open.is_empty() || self.content.accepts_accelerators()
    }

    fn layout(&mut self, bounds: Rect) {
        self.content.layout(bounds);
        let mut dialogs = self.dialogs.borrow_mut();
        dialogs.bounds = bounds;
        for depth in 0..dialogs.open.len() {
            let at = dialogs.bounds_at(depth);
            dialogs.open[depth].window.layout(at);
        }
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        let dialogs = self.dialogs.borrow();
        dialogs
            .open
            .iter()
            .rev()
            .find_map(|e| e.window.popup_request())
            .or_else(|| self.content.popup_request())
    }

    /// The content's popups, then the dialogs', bottom to top: a dialog
    /// opened from inside one of the content's own is stacked on it.
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.content.collect_popups(out);
        for entry in &self.dialogs.borrow().open {
            entry.window.collect_popups(out);
        }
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
        self.dialogs
            .borrow()
            .open
            .iter()
            .any(|e| e.window.wants_ticks())
            || self.content.wants_ticks()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Key, Modifiers, MouseButton, NamedKey};
    use crate::geometry::Point;
    use crate::mock::MockBackend;
    use crate::widget::PopupKind;
    use crate::widgets::{Button, Column, Container, Label};
    use std::cell::Cell;

    const SHOW: Rect = Rect::new(8, 8, 80, 24);
    const COUNT: Rect = Rect::new(100, 8, 80, 24);

    type Host = DialogHost<Box<dyn Widget>>;

    /// An app's window, under a host of its own so a test can see the windows
    /// it opens: a button that runs `show` with its handler's context, and one
    /// that counts its clicks.
    fn window(show: impl FnMut(&mut EventCtx) + 'static) -> (MockBackend, Host, Rc<Cell<usize>>) {
        let mut show = show;
        let clicks = Rc::new(Cell::new(0));
        let counted = clicks.clone();
        let content = Container::new(400, 300)
            .add(Button::new(SHOW, "Show").on_click(move |_, cx| show(cx)))
            .add(Button::new(COUNT, "Count").on_click(move |_, _| counted.set(counted.get() + 1)));
        let mut host = DialogHost::new(Box::new(content) as Box<dyn Widget>, Dialogs::handle());
        let backend = MockBackend::new(400, 300);
        backend.render(&mut host);
        (backend, host, clicks)
    }

    fn click(backend: &MockBackend, root: &mut dyn Widget, at: Point) {
        let modifiers = Modifiers::default();
        let button = MouseButton::Left;
        backend.dispatch(
            root,
            &Event::PointerDown {
                pos: at,
                button,
                modifiers,
            },
        );
        backend.dispatch(
            root,
            &Event::PointerUp {
                pos: at,
                button,
                modifiers,
            },
        );
    }

    fn center(r: Rect) -> Point {
        Point::new(r.x + r.w / 2, r.y + r.h / 2)
    }

    fn key(named: NamedKey) -> Event {
        Event::KeyDown {
            key: Key::Named(named),
            modifiers: Modifiers::default(),
        }
    }

    /// Press and release `named`, as a button wants it to fire.
    fn press(backend: &MockBackend, root: &mut dyn Widget, named: NamedKey) {
        let modifiers = Modifiers::default();
        backend.dispatch(root, &key(named));
        let up = Event::KeyUp {
            key: Key::Named(named),
            modifiers,
        };
        backend.dispatch(root, &up);
    }

    fn titles(host: &Host) -> Vec<String> {
        host.dialogs
            .borrow()
            .shown()
            .into_iter()
            .map(|d| d.title)
            .collect()
    }

    /// The dialog windows the host asks the runtime for, bottom to top.
    fn windows(host: &Host) -> Vec<PopupRequest> {
        let mut popups = Vec::new();
        host.collect_popups(&mut popups);
        popups.retain(|p| p.kind == PopupKind::Dialog);
        popups
    }

    /// A dialog body: a label and an OK button that closes it.
    fn body(text: &str) -> Column {
        Column::new()
            .with_padding(16)
            .with_spacing(8)
            .add(Label::fit(text))
            .add(
                Button::fit("OK")
                    .with_default(true)
                    .on_click(|_, cx| cx.request_dismiss()),
            )
    }

    #[test]
    fn a_handler_shows_a_box_without_a_dialog_of_its_own() {
        let (backend, mut host, _) = window(|cx| cx.show_info("Note", "Saved."));
        click(&backend, &mut host, center(SHOW));
        assert_eq!(titles(&host), ["Note"], "the box is up at once");

        // It opens its window once a paint has measured its message.
        backend.render(&mut host);
        let shown = windows(&host);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title.as_deref(), Some("Note"));
    }

    #[test]
    fn a_dialog_takes_every_event_until_it_is_closed() {
        let (backend, mut host, clicks) = window(|cx| cx.show_warning("Careful", "Really?"));
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);

        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 0, "the window behind the box gets no click");

        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert!(titles(&host).is_empty(), "Escape closes the box");
        assert!(windows(&host).is_empty());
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
        let confirm = windows(&host).pop().expect("the confirmation is up").rect;

        // Yes and Cancel, each at least 70 wide, centered along the bottom
        // with 10 between them: Yes ends 5 left of the middle.
        let yes = Point::new(confirm.x + confirm.w / 2 - 40, confirm.bottom() - 16 - 13);
        click(&backend, &mut host, yes);
        assert!(confirmed.get(), "Yes runs the handler");
        assert_eq!(
            titles(&host),
            ["Deleted"],
            "the confirmation gave way to the next box"
        );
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
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert!(!confirmed.get());
        assert!(titles(&host).is_empty());
    }

    #[test]
    fn boxes_asked_for_together_show_one_after_another() {
        let (backend, mut host, _) = window(|cx| {
            cx.show_info("First", "One.");
            cx.show_error("Second", "Two.");
        });
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);
        assert_eq!(titles(&host), ["First"], "the second waits its turn");

        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(
            titles(&host),
            ["Second"],
            "and opens once the first is closed"
        );
        backend.render(&mut host);
        assert_eq!(windows(&host)[0].title.as_deref(), Some("Second"));
    }

    #[test]
    fn a_modal_shows_its_content_and_says_when_it_closes() {
        let dismissed = Rc::new(Cell::new(0));
        let seen = dismissed.clone();
        let (backend, mut host, clicks) = window(move |cx| {
            let seen = seen.clone();
            cx.show_modal("Settings", body("Nothing to set."))
                .on_dismiss(move |_| seen.set(seen.get() + 1));
        });
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);
        let shown = host.dialogs.borrow().shown();
        assert_eq!(shown[0].title, "Settings");
        assert_eq!(shown[0].message, None, "a modal is no message box");

        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 0, "the window behind is out of reach");

        // Enter presses the default OK, which asks the dialog to close.
        press(&backend, &mut host, NamedKey::Enter);
        assert!(titles(&host).is_empty());
        assert_eq!(dismissed.get(), 1, "on_dismiss runs once");
    }

    #[test]
    fn a_modal_sized_by_the_caller_opens_at_that_size() {
        let (backend, mut host, _) = window(|cx| {
            cx.show_modal("Canvas", body("x")).with_size(240, 120);
        });
        click(&backend, &mut host, center(SHOW));
        backend.render(&mut host);
        let rect = windows(&host)[0].rect;
        assert_eq!((rect.w, rect.h), (240, 120));
    }

    #[test]
    fn a_dialog_opened_from_a_dialog_is_stacked_on_it() {
        let (backend, mut host, _) = window(|cx| {
            let inner = Column::new().with_padding(16).add(
                Button::fit("More…").with_default(true).on_click(|_, cx| {
                    cx.show_modal("Inner", body("On top."));
                }),
            );
            cx.show_modal("Outer", inner);
        });
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        backend.render(&mut host);
        assert_eq!(titles(&host), ["Outer", "Inner"]);
        let shown = windows(&host);
        assert_eq!(shown.len(), 2);
        assert_eq!(
            shown[1].title.as_deref(),
            Some("Inner"),
            "the new one on top"
        );

        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(titles(&host), ["Outer"], "Escape closes only the top one");
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert!(titles(&host).is_empty(), "and then the one beneath");
    }

    #[test]
    fn a_box_from_inside_a_modal_opens_over_it_at_once() {
        let (backend, mut host, _) = window(|cx| {
            let inner = Column::new().with_padding(16).add(
                Button::fit("Check").with_default(true).on_click(|_, cx| {
                    cx.show_error("Problem", "That didn't work.");
                }),
            );
            cx.show_modal("Form", inner);
        });
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        assert_eq!(titles(&host), ["Form", "Problem"]);
        backend.render(&mut host);
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(
            titles(&host),
            ["Form"],
            "closing the box leaves the form open"
        );
    }

    #[test]
    fn stacked_dialogs_of_one_size_get_windows_of_their_own() {
        let (backend, mut host, _) = window(|cx| {
            let again = Column::new().with_padding(16).add(
                Button::fit("Again").with_default(true).on_click(|_, cx| {
                    cx.show_modal("Same", Container::new(200, 100));
                }),
            );
            cx.show_modal("Same", again).with_size(200, 100);
        });
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        backend.render(&mut host);
        let shown = windows(&host);
        assert_eq!(shown.len(), 2);
        assert_eq!(
            (shown[0].rect.w, shown[0].rect.h),
            (shown[1].rect.w, shown[1].rect.h)
        );
        assert_ne!(
            shown[0].rect, shown[1].rect,
            "the popup pass tells them apart"
        );
    }

    #[test]
    fn a_box_asked_for_outside_the_root_is_opened_through_the_handle() {
        let (backend, mut host, _) = window(|_| {});
        let mut ctx = EventCtx::new();
        ctx.show_error("Oops", "Something broke.");
        show_requested(&host.dialogs, &mut ctx);
        assert!(ctx.paint_requested, "the window is repainted to open it");
        backend.render(&mut host);
        assert_eq!(windows(&host)[0].title.as_deref(), Some("Oops"));
    }

    #[test]
    fn the_mock_keeps_the_dialogs_over_any_tree() {
        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300).add(
            Button::new(SHOW, "Show")
                .on_click(|_, cx| cx.show_confirm("Quit", "Quit now?", "Quit", |cx| cx.close())),
        );
        backend.render(&mut root);
        click(&backend, &mut root, center(SHOW));
        let shown = backend.dialogs();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title, "Quit");
        assert_eq!(shown[0].affirm.as_deref(), Some("Quit"));

        backend.render(&mut root);
        backend.dispatch(&mut root, &key(NamedKey::Escape));
        assert!(backend.dialogs().is_empty(), "keys go to the dialog on top");
    }
}
