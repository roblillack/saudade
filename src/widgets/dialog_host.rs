//! The dialogs an app keeps over its root widget: what opens the message
//! boxes and dialogs asked for with [`EventCtx::show_info`],
//! [`EventCtx::show_modal`], [`dialogs::show_info`](crate::dialogs::show_info)
//! and their siblings.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::DerefMut;
use std::rc::Rc;

use crate::dialogs::{self, DialogHandle, Queued, Request};
use crate::event::{Event, EventCtx, Key, Modifiers};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::theme::Theme;
use crate::widget::{Pane, PopupRequest, Widget};
use crate::widgets::{Dialog, DialogIcon, Modal};

/// How far a dialog is moved from where it would be centered, right and
/// down, in logical pixels, for each dialog open when it opened. A dialog's
/// window is placed by the window manager, so this doesn't show; it keeps two
/// dialogs of the same size apart in the popup pass, which tells a dialog's
/// window by its rectangle.
const CASCADE: i32 = 1;

/// `rect` moved `by` pixels right and down.
fn shifted(rect: Rect, by: i32) -> Rect {
    Rect::new(rect.x + by, rect.y + by, rect.w, rect.h)
}

/// The dialogs a [`DialogHost`] keeps over its content: a tree, as the
/// dialogs are open over each other. A dialog asked for while an event is
/// handled in another one is that one's own — opened over it, centered on it,
/// and closed with it — and one the app's root, or code outside an event,
/// asks for is the root's.
pub(crate) struct Dialogs {
    /// The root's dialogs, bottom to top, each with the dialogs it opened.
    open: Vec<Entry>,
    /// Message and confirmation boxes asked for while another one was on top,
    /// in the order they were asked for.
    waiting: VecDeque<Queued>,
    /// The bounds the content was last laid out at: what the root's dialogs
    /// are centered over.
    bounds: Rect,
    /// Whether the content's focus is suspended for the dialogs.
    suspended: bool,
    /// Monotonic counter for [`CASCADE`] offsets while dialogs are open;
    /// resets to 0 once all dialogs have closed so offsets never collide
    /// after out-of-order closes.
    next_offset: i32,
}

/// One open dialog, and the dialogs it opened.
struct Entry {
    window: Window,
    handle: DialogHandle,
    /// What it shows, for [`MockBackend::dialogs`](crate::mock::MockBackend::dialogs).
    shown: ShownDialog,
    /// The dialogs opened from it, bottom to top: they are over it, and go
    /// when it goes.
    children: Vec<Entry>,
    /// How far it is moved off center: see [`CASCADE`].
    offset: i32,
}

/// What an open dialog is.
enum Window {
    /// A message or confirmation box, which others wait behind.
    Message(Dialog),
    /// A dialog of the app's own, or a file dialog.
    Modal(Modal),
}

impl Window {
    fn widget(&self) -> &dyn Widget {
        match self {
            Window::Message(d) => d,
            Window::Modal(m) => m,
        }
    }

    fn widget_mut(&mut self) -> &mut dyn Widget {
        match self {
            Window::Message(d) => d,
            Window::Modal(m) => m,
        }
    }

    fn is_open(&self) -> bool {
        match self {
            Window::Message(d) => d.is_open(),
            Window::Modal(m) => m.is_open(),
        }
    }

    /// Where the window is, in the root widget's coordinates: what the
    /// dialogs it opens are centered over.
    fn rect(&self) -> Rect {
        match self {
            Window::Message(d) => d.rect(),
            Window::Modal(m) => m.rect(),
        }
    }

    fn find_button_rect(&mut self, label: &str) -> Option<Rect> {
        match self {
            Window::Message(d) => d.find_button_rect(label),
            Window::Modal(m) => m.find_button_rect(label),
        }
    }

    fn dismiss(&mut self) {
        match self {
            Window::Message(d) => d.dismiss(),
            Window::Modal(m) => m.dismiss(),
        }
    }

    fn cancel(&mut self, ctx: &mut EventCtx) {
        match self {
            Window::Message(d) => d.cancel(ctx),
            Window::Modal(m) => m.cancel(ctx),
        }
    }
}

impl Entry {
    /// Close the dialogs this one opened, top to bottom, each after its own:
    /// cancelled, with their handlers, where there is a `ctx` to run them
    /// with; closed without them otherwise.
    fn close_children(&mut self, ctx: &mut Option<&mut EventCtx>) {
        while let Some(mut child) = self.children.pop() {
            child.close(ctx);
        }
    }

    /// Close this dialog and those it opened — see [`Self::close_children`].
    fn close(&mut self, ctx: &mut Option<&mut EventCtx>) {
        self.close_children(ctx);
        match ctx {
            Some(ctx) => self.window.cancel(ctx),
            None => self.window.dismiss(),
        }
        self.handle.set_closed();
    }

    /// Lay the dialogs this one opened out over it.
    fn layout_children(&mut self) {
        let over = self.window.rect();
        for child in &mut self.children {
            child
                .window
                .widget_mut()
                .layout(shifted(over, child.offset));
            child.layout_children();
        }
    }
}

/// Run `f` on every entry of `entries` and their children, parents first,
/// with the path of dialogs from the root down to each.
fn walk_mut(
    entries: &mut [Entry],
    path: &mut Vec<DialogHandle>,
    f: &mut dyn FnMut(&mut Entry, &[DialogHandle]),
) {
    for entry in entries {
        path.push(entry.handle.clone());
        f(entry, path);
        walk_mut(&mut entry.children, path, f);
        path.pop();
    }
}

fn walk<'a>(entries: &'a [Entry], f: &mut dyn FnMut(&'a Entry, Option<&'a Entry>)) {
    fn go<'a>(
        entries: &'a [Entry],
        parent: Option<&'a Entry>,
        f: &mut dyn FnMut(&'a Entry, Option<&'a Entry>),
    ) {
        for entry in entries {
            f(entry, parent);
            go(&entry.children, Some(entry), f);
        }
    }
    go(entries, None, f);
}

/// The entry of `handle` among `entries` and their children.
fn find_mut<'a>(entries: &'a mut [Entry], handle: &DialogHandle) -> Option<&'a mut Entry> {
    for entry in entries {
        if entry.handle == *handle {
            return Some(entry);
        }
        if let Some(found) = find_mut(&mut entry.children, handle) {
            return Some(found);
        }
    }
    None
}

/// Close the dialogs among `entries` (and their descendants) that were closed
/// from outside via [`DialogHandle::close`], without running any handlers.
fn prune_requested(entries: &mut Vec<Entry>) {
    entries.retain_mut(|entry| {
        if entry.handle.close_requested() {
            entry.close(&mut None);
            false
        } else {
            prune_requested(&mut entry.children);
            true
        }
    });
}

/// Forget the dialogs among `entries` that closed — closing what they opened
/// with them — and do the same among the children of those still open.
fn prune(entries: &mut Vec<Entry>, ctx: &mut Option<&mut EventCtx>) {
    entries.retain_mut(|entry| {
        if entry.window.is_open() {
            prune(&mut entry.children, ctx);
            true
        } else {
            entry.close_children(ctx);
            entry.handle.set_closed();
            false
        }
    });
}

/// A dialog an app has open: one of those the
/// [`MockBackend`](crate::mock::MockBackend) keeps, as
/// [`MockBackend::dialogs`](crate::mock::MockBackend::dialogs) reports them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShownDialog {
    /// The title of its window.
    pub title: String,
    /// What a message or confirmation box says; `None` for a dialog opened
    /// with [`show_modal`](crate::dialogs::show_modal) or a file dialog.
    pub message: Option<String>,
    /// A message or confirmation box's icon; `None` otherwise.
    pub icon: Option<DialogIcon>,
    /// A message or confirmation box's buttons, left to right — `["OK"]`, or
    /// the actions and `"Cancel"`; empty otherwise.
    pub buttons: Vec<String>,
    /// The title of the dialog it was opened from, which it is over and goes
    /// with — `None` for one of the root's.
    pub opener: Option<String>,
    /// Where its window is, in the root widget's coordinates: its size is the
    /// window's, without the frame the window manager puts around it.
    pub rect: Rect,
}

pub(crate) type DialogsHandle = Rc<RefCell<Dialogs>>;

impl Dialogs {
    pub(crate) fn handle() -> DialogsHandle {
        Rc::new(RefCell::new(Self {
            open: Vec::new(),
            waiting: VecDeque::new(),
            bounds: Rect::new(0, 0, 0, 0),
            suspended: false,
            next_offset: 0,
        }))
    }

    /// What is open, each dialog after the one it was opened from.
    pub(crate) fn shown(&self) -> Vec<ShownDialog> {
        let mut out = Vec::new();
        walk(&self.open, &mut |entry, parent| {
            out.push(ShownDialog {
                opener: parent.map(|p| p.shown.title.clone()),
                rect: entry.window.rect(),
                ..entry.shown.clone()
            });
        });
        out
    }

    /// Bounds of the button labeled `label` inside the topmost open dialog,
    /// in root widget coordinates.
    pub(crate) fn top_button_rect(&mut self, label: &str) -> Option<Rect> {
        self.top_mut()?.0.window.find_button_rect(label)
    }

    /// Close the topmost open dialog programmatically (without running its
    /// handlers), along with any waiting update bookkeeping. Returns `true` if
    /// a dialog was open.
    pub(crate) fn close_top(&mut self) -> bool {
        let Some((top, _)) = self.top_mut() else {
            return false;
        };
        top.window.dismiss();
        self.prune(&mut None);
        self.publish_state();
        true
    }

    /// The dialog on top — the last one opened over the root's last.
    fn top(&self) -> Option<&Entry> {
        let mut entry = self.open.last()?;
        while let Some(child) = entry.children.last() {
            entry = child;
        }
        Some(entry)
    }

    /// Mirror the open count and topmost dialog title into [`dialogs`] so
    /// [`dialogs::any_open`] and [`dialogs::top_title`] work safely during
    /// event dispatch.
    pub(crate) fn publish_state(&self) {
        let count = self.fingerprint().len();
        let top = self.top().map(|e| e.shown.title.clone());
        dialogs::set_open_state(count, top);
    }

    /// The dialog on top — the last one opened over the root's last — with
    /// the path of dialogs from the root down to it.
    fn top_mut(&mut self) -> Option<(&mut Entry, Vec<DialogHandle>)> {
        let mut path = Vec::new();
        let mut entry = self.open.last_mut()?;
        loop {
            path.push(entry.handle.clone());
            if entry.children.is_empty() {
                return Some((entry, path));
            }
            entry = entry.children.last_mut()?;
        }
    }

    fn top_is_message(&mut self) -> bool {
        self.top_mut()
            .is_some_and(|(e, _)| matches!(e.window, Window::Message(_)))
    }

    /// Bring the dialogs in line with what was asked for since the last time
    /// — open what was asked for, close what was closed from outside, forget
    /// what closed, along with what it opened, and open the box waiting next —
    /// and say whether that changed anything, which the window is repainted
    /// for. A dialog whose opener closes is cancelled, with its handlers,
    /// where there is a `ctx` to run them with.
    pub(crate) fn update(&mut self, mut ctx: Option<&mut EventCtx>) -> bool {
        let before = self.fingerprint();
        let (queued, closing) = dialogs::take_queued();
        if closing {
            prune_requested(&mut self.open);
        }
        self.prune(&mut ctx);
        for request in queued {
            if request.handle.is_message() && self.top_is_message() {
                self.waiting.push_back(request);
            } else {
                self.open_queued(request);
            }
        }
        self.publish_state();
        self.fingerprint() != before
    }

    /// What changes when a dialog opens or closes: which are open.
    fn fingerprint(&self) -> Vec<DialogHandle> {
        let mut out = Vec::new();
        walk(&self.open, &mut |entry, _| out.push(entry.handle.clone()));
        out
    }

    /// Forget the dialogs that closed, with what they opened, and open the
    /// box waiting next once no box is on top any more.
    fn prune(&mut self, ctx: &mut Option<&mut EventCtx>) {
        prune(&mut self.open, ctx);
        while !self.top_is_message()
            && let Some(request) = self.waiting.pop_front()
        {
            self.open_queued(request);
        }
    }

    /// Open what was asked for over the dialog it belongs to — the last of
    /// its openers still open, or the root — unless it was closed before it
    /// opened.
    fn open_queued(&mut self, queued: Queued) {
        let Queued { handle, openers } = queued;
        let Some(request) = handle.take_request() else {
            return;
        };
        if self.open.is_empty() {
            self.next_offset = 0;
        }
        self.next_offset += 1;
        let offset = CASCADE * self.next_offset;
        let opener = openers
            .iter()
            .rev()
            .find_map(|h| find_mut(&mut self.open, h).map(|e| e.handle.clone()));
        let (siblings, over) = match opener {
            Some(h) => {
                let entry = find_mut(&mut self.open, &h).expect("just found");
                let over = entry.window.rect();
                (&mut entry.children, over)
            }
            None => (&mut self.open, self.bounds),
        };
        let over = shifted(over, offset);
        let (window, shown) = match request {
            Request::Message(request) => {
                let shown = ShownDialog {
                    title: request.title().to_string(),
                    message: Some(request.message_text().to_string()),
                    icon: Some(request.icon()),
                    buttons: request.button_labels(),
                    opener: None,
                    rect: Rect::sized(0, 0),
                };
                let mut dialog = Dialog::new();
                dialog.layout(over);
                dialog.show_request(request);
                (Window::Message(dialog), shown)
            }
            Request::Modal(request) => {
                let shown = ShownDialog {
                    title: request.title.clone(),
                    message: None,
                    icon: None,
                    buttons: Vec::new(),
                    opener: None,
                    rect: Rect::sized(0, 0),
                };
                let mut modal = Modal::new();
                modal.layout(over);
                modal.open_request(request);
                (Window::Modal(modal), shown)
            }
            Request::Prompt(prompt) => {
                let request = prompt.into_modal_request();
                let shown = ShownDialog {
                    title: request.title.clone(),
                    message: None,
                    icon: None,
                    buttons: Vec::new(),
                    opener: None,
                    rect: Rect::sized(0, 0),
                };
                let mut modal = Modal::new();
                modal.layout(over);
                modal.open_request(request);
                (Window::Modal(modal), shown)
            }
        };
        let mut window = window;
        match &mut window {
            Window::Message(d) => d.set_outcome_slot(handle.outcome_slot()),
            Window::Modal(m) => m.set_outcome_slot(handle.outcome_slot()),
        }
        handle.set_open();
        siblings.push(Entry {
            window,
            handle,
            shown,
            children: Vec::new(),
            offset,
        });
    }

    /// Cancel every dialog, top to bottom, and drop the boxes waiting: the
    /// app's window is closing.
    fn cancel_all(&mut self, ctx: &mut EventCtx) {
        let mut ctx = Some(ctx);
        while let Some(mut entry) = self.open.pop() {
            entry.close(&mut ctx);
        }
        for queued in self.waiting.drain(..) {
            queued.handle.set_closed();
        }
        self.publish_state();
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

/// An app's root widget with its dialogs floating over it, as overlays of the
/// app's own column would float: what [`App`](crate::App) runs, around the
/// root it owns, and what [`MockBackend`](crate::mock::MockBackend) puts
/// around the tree it is handed for each call.
///
/// Everything is the content's — the layout, the focus, the panes — but while
/// a dialog is up the one on top takes the input, and the content's focus
/// reads as suspended, as it would under an overlay. Events that aren't input
/// reach everything. Whatever handles an event, it does so as the dialog it is
/// in, so what it asks for is that dialog's own.
///
/// The dialogs are brought in line with what was asked for at the end of
/// every event dispatched through the host; the runtime does it as well before
/// it waits for the next one, for what was asked for anywhere else, through
/// the [`DialogsHandle`] it kept.
pub(crate) type DialogKeyHandler = Box<dyn FnMut(Key, Modifiers, &mut EventCtx) -> bool>;

pub(crate) struct DialogHost<C> {
    content: C,
    dialogs: DialogsHandle,
    on_key: Option<DialogKeyHandler>,
}

impl<C> DialogHost<C> {
    pub(crate) fn new(content: C, dialogs: DialogsHandle) -> Self {
        Self {
            content,
            dialogs,
            on_key: None,
        }
    }

    pub(crate) fn with_on_key(mut self, on_key: Option<DialogKeyHandler>) -> Self {
        self.on_key = on_key;
        self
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
        // A dialog draws its body in the overlay pass of its own window. An
        // opaque window — a dialog on Wayland, or on a surface without alpha —
        // is painted with `paint` alone, so pass it on here, as a `Column`
        // does for its overlays; outside a dialog's pass it draws nothing.
        walk_mut(&mut dialogs.open, &mut Vec::new(), &mut |entry, _| {
            let window = entry.window.widget_mut();
            window.paint(painter, theme);
            window.paint_overlay(painter, theme);
        });
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.content.paint_overlay(painter, theme);
        walk_mut(
            &mut self.dialogs.borrow_mut().open,
            &mut Vec::new(),
            &mut |entry, _| entry.window.widget_mut().paint_overlay(painter, theme),
        );
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        let mut fallback_key: Option<(Key, Modifiers, Vec<DialogHandle>)> = None;
        {
            let mut dialogs = self.dialogs.borrow_mut();
            dialogs.sync_focus(&mut *self.content);
            if !event.is_keyboard() && event.position().is_none() {
                // Not input — a tick, the window coming to the front, the pointer
                // leaving: everything hears of it, each dialog as itself.
                self.content.event(event, ctx);
                walk_mut(&mut dialogs.open, &mut Vec::new(), &mut |entry, path| {
                    let window = entry.window.widget_mut();
                    dialogs::with_opener(path.to_vec(), || window.event(event, ctx));
                });
            } else {
                match dialogs.top_mut() {
                    Some((top, path)) => {
                        let window = top.window.widget_mut();
                        dialogs::with_opener(path.clone(), || window.event(event, ctx));
                        if let Event::KeyDown { key, modifiers } = *event
                            && !ctx.is_consumed()
                            && top.window.is_open()
                        {
                            fallback_key = Some((key, modifiers, path));
                        }
                    }
                    None => self.content.event(event, ctx),
                }
            }
            if dialogs.update(Some(ctx)) {
                ctx.request_paint();
            }
            dialogs.sync_focus(&mut *self.content);
        }
        if let Some((key, modifiers, path)) = fallback_key {
            let handled = dialogs::with_opener(path, || {
                if let Some(on_key) = self.on_key.as_mut()
                    && on_key(key, modifiers, ctx)
                {
                    return true;
                }
                self.content.on_dialog_key(key, modifiers, ctx)
            });
            if handled {
                ctx.consume_event();
            }
            let mut dialogs = self.dialogs.borrow_mut();
            if dialogs.update(Some(ctx)) {
                ctx.request_paint();
            }
            dialogs.sync_focus(&mut *self.content);
        }
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut *self.content);
        walk_mut(
            &mut self.dialogs.borrow_mut().open,
            &mut Vec::new(),
            &mut |entry, _| f(entry.window.widget_mut()),
        );
    }

    /// The app's window is closing: the dialogs are cancelled, top to bottom,
    /// before the root hears of it.
    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.dialogs.borrow_mut().cancel_all(ctx);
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

    fn takes_key(&self, key: crate::event::Key, modifiers: crate::event::Modifiers) -> bool {
        self.content.takes_key(key, modifiers)
    }

    fn layout(&mut self, bounds: Rect) {
        self.content.layout(bounds);
        let mut dialogs = self.dialogs.borrow_mut();
        dialogs.bounds = bounds;
        for entry in &mut dialogs.open {
            entry
                .window
                .widget_mut()
                .layout(shifted(bounds, entry.offset));
            entry.layout_children();
        }
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        let dialogs = self.dialogs.borrow();
        let mut last = None;
        walk(&dialogs.open, &mut |entry, _| {
            if let Some(req) = entry.window.widget().popup_request() {
                last = Some(req);
            }
        });
        last.or_else(|| self.content.popup_request())
    }

    /// The content's popups, then the dialogs', each after the one it was
    /// opened from: bottom to top, as the runtime stacks the windows.
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.content.collect_popups(out);
        walk(&self.dialogs.borrow().open, &mut |entry, _| {
            entry.window.widget().collect_popups(out)
        });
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
        let mut wants = self.content.wants_ticks();
        walk(&self.dialogs.borrow().open, &mut |entry, _| {
            wants |= entry.window.widget().wants_ticks();
        });
        wants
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
        let (backend, mut host, _) = window(|cx| {
            cx.show_info("Note", "Saved.");
        });
        click(&backend, &mut host, center(SHOW));
        assert_eq!(titles(&host), ["Note"], "the box is up at once");
        let shown = windows(&host);
        assert_eq!(
            shown.len(),
            1,
            "measured as it is shown, it asks for its window"
        );
        assert_eq!(shown[0].title.as_deref(), Some("Note"));
    }

    #[test]
    fn a_dialog_takes_the_input_until_it_is_closed() {
        let (backend, mut host, clicks) = window(|cx| {
            cx.show_warning("Careful", "Really?");
        });
        click(&backend, &mut host, center(SHOW));
        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 0, "the window behind the box gets no click");

        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert!(
            titles(&host).is_empty(),
            "Escape closes the box, painted or not"
        );
        assert!(windows(&host).is_empty());
        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 1, "and the window has its clicks back");
    }

    #[test]
    fn ticks_reach_the_dialogs_beneath_the_top_one() {
        let ticks = Rc::new(Cell::new(0));
        let seen = ticks.clone();
        let (backend, mut host, _) = window(move |cx| {
            let seen = seen.clone();
            let progress = crate::widgets::Timer::new(std::time::Duration::ZERO)
                .on_tick(move |_, _, _| seen.set(seen.get() + 1));
            cx.show_modal(
                "Working",
                Column::new()
                    .with_padding(16)
                    .add(Label::fit("…"))
                    .add(progress),
            );
            cx.show_info("Note", "On top.");
        });
        click(&backend, &mut host, center(SHOW));
        assert_eq!(titles(&host), ["Working", "Note"]);
        // A timer's first tick sets it going; the next one fires it.
        let before = ticks.get();
        backend.dispatch(&mut host, &Event::Tick);
        backend.dispatch(&mut host, &Event::Tick);
        assert!(ticks.get() > before, "the timer under the box runs on");
    }

    #[test]
    fn ticks_reach_the_root_while_a_dialog_is_up() {
        let ticks = Rc::new(Cell::new(0));
        let seen = ticks.clone();
        let content = Container::new(400, 300)
            .add(Button::new(SHOW, "Show").on_click(|_, cx| {
                cx.show_info("Busy", "Still working.");
            }))
            .add(
                crate::widgets::Timer::new(std::time::Duration::ZERO)
                    .on_tick(move |_, _, _| seen.set(seen.get() + 1)),
            );
        let mut host = DialogHost::new(Box::new(content) as Box<dyn Widget>, Dialogs::handle());
        let backend = MockBackend::new(400, 300);
        backend.render(&mut host);
        click(&backend, &mut host, center(SHOW));
        assert_eq!(titles(&host), ["Busy"]);
        // A timer's first tick sets it going; the next one fires it.
        let before = ticks.get();
        backend.dispatch(&mut host, &Event::Tick);
        backend.dispatch(&mut host, &Event::Tick);
        assert!(
            ticks.get() > before,
            "the window's timer runs on under the box"
        );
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
        assert!(host.dialogs.borrow_mut().top_button_rect("Yes").is_some());
        let rect = host.dialogs.borrow_mut().top_button_rect("Yes").unwrap();
        click(&backend, &mut host, center(rect));
        assert!(confirmed.get(), "Yes runs the handler");
        assert_eq!(
            titles(&host),
            ["Deleted"],
            "the confirmation gave way to the next box"
        );
    }

    #[test]
    fn cancelling_runs_the_cancel_handler_however_it_is_cancelled() {
        for how in ["escape", "button", "enter"] {
            let (confirmed, cancelled) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
            let outcomes = Rc::new(RefCell::new(Vec::new()));
            let (c, x, o) = (confirmed.clone(), cancelled.clone(), outcomes.clone());
            let (backend, mut host, _) = window(move |cx| {
                let (c, x, o) = (c.clone(), x.clone(), o.clone());
                cx.show_confirm("Delete", "Delete it?", "Yes", move |_| c.set(c.get() + 1))
                    .on_cancel(move |_| x.set(x.get() + 1))
                    .on_close(move |_, outcome| o.borrow_mut().push(outcome));
            });
            click(&backend, &mut host, center(SHOW));
            match how {
                "escape" => backend.dispatch(&mut host, &key(NamedKey::Escape)),
                "button" => {
                    let rect = host.dialogs.borrow_mut().top_button_rect("Cancel").unwrap();
                    click(&backend, &mut host, center(rect));
                    Default::default()
                }
                _ => {
                    press(&backend, &mut host, NamedKey::Enter);
                    Default::default()
                }
            };
            assert_eq!(confirmed.get(), 0, "{how} doesn't confirm");
            assert_eq!(cancelled.get(), 1, "{how} cancels, once");
            assert_eq!(
                *outcomes.borrow(),
                [crate::CloseOutcome::Cancelled],
                "{how} reports Cancelled"
            );
            assert!(titles(&host).is_empty(), "{how} closes the box");
        }
    }

    #[test]
    fn confirming_reports_accepted_close_outcome() {
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let o = outcomes.clone();
        let (backend, mut host, _) = window(move |cx| {
            let o = o.clone();
            cx.show_confirm("Delete", "Delete it?", "Delete", |_| {})
                .on_close(move |_, outcome| o.borrow_mut().push(outcome));
        });
        click(&backend, &mut host, center(SHOW));
        let rect = host.dialogs.borrow_mut().top_button_rect("Delete").unwrap();
        click(&backend, &mut host, center(rect));
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Accepted]);
        assert!(titles(&host).is_empty());
    }

    #[test]
    fn confirm_handle_supports_custom_cancel_label_omission_and_default() {
        let confirmed = Rc::new(Cell::new(0));
        let cancelled = Rc::new(Cell::new(0));
        let (c, x) = (confirmed.clone(), cancelled.clone());
        let (backend, mut host, _) = window(move |cx| {
            let (c, x) = (c.clone(), x.clone());
            cx.show_confirm("Overwrite", "Replace the file?", "Replace", move |_| {
                c.set(c.get() + 1)
            })
            .with_cancel_label("Keep")
            .with_default_button(0)
            .on_cancel(move |_| x.set(x.get() + 1));
        });
        click(&backend, &mut host, center(SHOW));
        assert_eq!(
            host.dialogs.borrow().shown()[0].buttons,
            ["Replace", "Keep"]
        );
        press(&backend, &mut host, NamedKey::Enter);
        assert_eq!((confirmed.get(), cancelled.get()), (1, 0));

        let cancelled2 = Rc::new(Cell::new(0));
        let x2 = cancelled2.clone();
        let (backend, mut host, _) = window(move |cx| {
            let x2 = x2.clone();
            cx.show_confirm("Proceed", "Continue?", "Yes", |_| {})
                .without_cancel()
                .on_cancel(move |_| x2.set(x2.get() + 1));
        });
        click(&backend, &mut host, center(SHOW));
        assert_eq!(host.dialogs.borrow().shown()[0].buttons, ["Yes"]);
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(cancelled2.get(), 1);

        let (backend, mut host, _) = window(|cx| {
            cx.show_confirm("Calendar Event", "Standup at 10:00", "Join Call", |_| {})
                .with_icon(DialogIcon::Info)
                .with_cancel_label("Close");
        });
        click(&backend, &mut host, center(SHOW));
        let shown = host.dialogs.borrow().shown();
        assert_eq!(shown[0].icon, Some(DialogIcon::Info));
        assert_eq!(shown[0].buttons, ["Join Call", "Close"]);
    }

    #[test]
    fn a_choice_box_offers_several_choices_and_hands_on_the_one_chosen() {
        #[derive(Debug, PartialEq)]
        enum Close {
            Save,
            Discard,
        }
        let chosen = Rc::new(RefCell::new(Vec::new()));
        let seen = chosen.clone();
        let (backend, mut host, _) = window(move |cx| {
            let seen = seen.clone();
            cx.show_choice("Close", "Save the changes?")
                .with_choice(Close::Save, "&Save")
                .with_choice(Close::Discard, "&Discard")
                .on_accept(move |_, choice| seen.borrow_mut().push(choice));
        });
        click(&backend, &mut host, center(SHOW));
        let shown = host.dialogs.borrow().shown();
        assert_eq!(shown[0].buttons, ["&Save", "&Discard", "Cancel"]);

        let rect = host
            .dialogs
            .borrow_mut()
            .top_button_rect("Discard")
            .unwrap();
        click(&backend, &mut host, center(rect));
        assert_eq!(*chosen.borrow(), [Close::Discard]);
        assert!(titles(&host).is_empty());
    }

    #[test]
    fn boxes_asked_for_together_show_one_after_another() {
        let (backend, mut host, _) = window(|cx| {
            cx.show_info("First", "One.");
            cx.show_error("Second", "Two.");
        });
        click(&backend, &mut host, center(SHOW));
        assert_eq!(titles(&host), ["First"], "the second waits its turn");

        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(
            titles(&host),
            ["Second"],
            "and opens once the first is closed"
        );
        assert_eq!(windows(&host)[0].title.as_deref(), Some("Second"));
    }

    #[test]
    fn a_modal_shows_its_content_and_says_how_it_closed() {
        let (dismissed, cancelled) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (d, c) = (dismissed.clone(), cancelled.clone());
        let (backend, mut host, clicks) = window(move |cx| {
            let (d, c) = (d.clone(), c.clone());
            cx.show_modal("Settings", body("Nothing to set."))
                .on_close(move |_, _| d.set(d.get() + 1))
                .on_cancel(move |_| c.set(c.get() + 1));
        });
        click(&backend, &mut host, center(SHOW));
        let shown = host.dialogs.borrow().shown();
        assert_eq!(shown[0].title, "Settings");
        assert_eq!(shown[0].message, None, "a modal is no message box");

        click(&backend, &mut host, center(COUNT));
        assert_eq!(clicks.get(), 0, "the window behind is out of reach");

        // Enter presses the default OK, which asks the dialog to close.
        press(&backend, &mut host, NamedKey::Enter);
        assert!(titles(&host).is_empty());
        assert_eq!(
            (dismissed.get(), cancelled.get()),
            (1, 0),
            "closed, not cancelled"
        );

        click(&backend, &mut host, center(SHOW));
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(
            (dismissed.get(), cancelled.get()),
            (2, 1),
            "Escape cancels it"
        );
    }

    #[test]
    fn a_modal_distinguishes_accept_cancel_and_close_outcome() {
        let accepted = Rc::new(Cell::new(0));
        let cancelled = Rc::new(Cell::new(0));
        let dismissed = Rc::new(Cell::new(0));
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let (a, c, d, o) = (
            accepted.clone(),
            cancelled.clone(),
            dismissed.clone(),
            outcomes.clone(),
        );
        let (backend, mut host, _) = window(move |cx| {
            let (a, c, d, o) = (a.clone(), c.clone(), d.clone(), o.clone());
            let body = Column::new()
                .with_padding(16)
                .with_spacing(8)
                .add(Label::fit("x"))
                .add(
                    Button::fit("OK")
                        .with_default(true)
                        .on_click(|_, cx| cx.request_accept()),
                )
                .add(Button::fit("Cancel").on_click(|_, cx| cx.request_cancel()));
            cx.show_modal("Edit", body)
                .on_accept(move |_, _| a.set(a.get() + 1))
                .on_cancel(move |_| c.set(c.get() + 1))
                .on_close(move |_, outcome| {
                    d.set(d.get() + 1);
                    o.borrow_mut().push(outcome);
                });
        });
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        assert_eq!(
            (accepted.get(), cancelled.get(), dismissed.get()),
            (1, 0, 1)
        );
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Accepted]);

        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Tab);
        press(&backend, &mut host, NamedKey::Space);
        assert_eq!(
            (accepted.get(), cancelled.get(), dismissed.get()),
            (1, 1, 2)
        );
        assert_eq!(
            *outcomes.borrow(),
            [
                crate::CloseOutcome::Accepted,
                crate::CloseOutcome::Cancelled
            ]
        );
    }

    #[test]
    fn a_modal_sized_by_the_caller_opens_at_that_size() {
        let (backend, mut host, _) = window(|cx| {
            cx.show_modal("Canvas", body("x")).with_size(240, 120);
        });
        click(&backend, &mut host, center(SHOW));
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
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(
            titles(&host),
            ["Form"],
            "closing the box leaves the form open"
        );
    }

    #[test]
    fn stacked_dialogs_of_one_size_get_windows_of_their_own() {
        // Bigger than the window, so centering clamps them both.
        let (backend, mut host, _) = window(|cx| {
            let again = Column::new().with_padding(16).add(
                Button::fit("Again").with_default(true).on_click(|_, cx| {
                    cx.show_modal("Same", Container::new(10, 10))
                        .with_size(500, 400);
                }),
            );
            cx.show_modal("Same", again).with_size(500, 400);
        });
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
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
    fn cascade_offsets_do_not_collide_after_out_of_order_close() {
        let (_backend, host, _) = window(|_| {});
        let a = crate::dialogs::show_modal("A", Container::new(10, 10)).with_size(500, 400);
        let _b = crate::dialogs::show_modal("B", Container::new(10, 10)).with_size(500, 400);
        host.dialogs.borrow_mut().update(None);
        assert_eq!(titles(&host), ["A", "B"]);

        // Closing the earlier dialog leaves B open at offset 2.
        a.close();
        host.dialogs.borrow_mut().update(None);
        assert_eq!(titles(&host), ["B"]);

        // Opening C while only B is open must not reuse B's offset.
        let _c = crate::dialogs::show_modal("C", Container::new(10, 10)).with_size(500, 400);
        host.dialogs.borrow_mut().update(None);
        let shown = windows(&host);
        assert_eq!(shown.len(), 2);
        assert_ne!(
            shown[0].rect, shown[1].rect,
            "B and C keep distinct rects for the popup pass"
        );
    }

    #[test]
    fn code_that_isnt_a_handler_opens_dialogs_too() {
        let (backend, mut host, _) = window(|_| {});
        let handle = crate::dialogs::show_error("Oops", "Something broke.");
        assert!(handle.is_open(), "asked for, it counts as open");
        assert!(titles(&host).is_empty(), "until the stack takes it");

        assert!(
            host.dialogs.borrow_mut().update(None),
            "which repaints the window"
        );
        assert_eq!(titles(&host), ["Oops"]);
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert!(!handle.is_open(), "closed, the handle says so");
    }

    #[test]
    fn a_handle_closes_its_dialog_from_outside() {
        let dismissed = Rc::new(Cell::new(0));
        let seen = dismissed.clone();
        let (_backend, host, _) = window(|_| {});
        let working = crate::dialogs::show_modal("Working", body("Please wait."))
            .on_close(move |_, _| seen.set(seen.get() + 1));
        host.dialogs.borrow_mut().update(None);
        assert_eq!(titles(&host), ["Working"]);

        working.close();
        assert!(host.dialogs.borrow_mut().update(None));
        assert!(titles(&host).is_empty());
        assert!(!working.is_open());
        assert_eq!(dismissed.get(), 0, "closed from outside, no handler runs");

        let never = crate::dialogs::show_info("Never", "Closed before it opened.");
        never.close();
        host.dialogs.borrow_mut().update(None);
        assert!(
            titles(&host).is_empty(),
            "a dialog closed before it opened never does"
        );
    }

    #[test]
    fn closing_the_window_cancels_the_dialogs_top_down() {
        let order = Rc::new(RefCell::new(Vec::new()));
        let seen = order.clone();
        let (backend, mut host, _) = window(move |cx| {
            let (a, b) = (seen.clone(), seen.clone());
            cx.show_modal("Below", body("x"))
                .on_cancel(move |_| a.borrow_mut().push("below"));
            cx.show_modal("Above", body("y"))
                .on_cancel(move |_| b.borrow_mut().push("above"));
        });
        click(&backend, &mut host, center(SHOW));
        assert_eq!(titles(&host), ["Below", "Above"]);
        host.on_cancel(&mut EventCtx::new());
        assert_eq!(*order.borrow(), ["above", "below"]);
        assert!(titles(&host).is_empty());
    }

    /// An outer dialog with a button that opens an inner one over it, each
    /// counting how often it was cancelled.
    fn nested(
        outer_cancels: Rc<Cell<usize>>,
        inner_cancels: Rc<Cell<usize>>,
    ) -> impl FnMut(&mut EventCtx) {
        move |cx| {
            let inner_cancels = inner_cancels.clone();
            let outer_cancels = outer_cancels.clone();
            let more = Button::fit("More…")
                .with_default(true)
                .on_click(move |_, cx| {
                    let inner_cancels = inner_cancels.clone();
                    cx.show_modal("Inner", body("Over the outer one."))
                        .on_cancel(move |_| inner_cancels.set(inner_cancels.get() + 1));
                });
            let outer = Column::new()
                .with_padding(16)
                .add(more)
                .add(Label::fit("Outer"));
            cx.show_modal("Outer", outer)
                .with_size(300, 200)
                .on_cancel(move |_| outer_cancels.set(outer_cancels.get() + 1));
        }
    }

    #[test]
    fn a_dialog_opened_from_a_dialog_is_its_own() {
        let (backend, mut host, _) = window(nested(Rc::new(Cell::new(0)), Rc::new(Cell::new(0))));
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        let shown = host.dialogs.borrow().shown();
        assert_eq!(shown[0].opener, None, "the root opened the outer one");
        assert_eq!(shown[1].opener.as_deref(), Some("Outer"));

        // Centered on the dialog it was opened from, not on the window.
        let [outer, inner] = &windows(&host)[..] else {
            panic!("two windows");
        };
        let center = |r: Rect| (r.x + r.w / 2, r.y + r.h / 2);
        let (dx, dy) = (
            center(inner.rect).0 - center(outer.rect).0,
            center(inner.rect).1 - center(outer.rect).1,
        );
        assert!(dx.abs() <= 2 && dy.abs() <= 2, "off center by {dx}, {dy}");
        assert_ne!(
            outer.rect.w, 400,
            "test setup: the outer one is smaller than the window"
        );
    }

    #[test]
    fn closing_a_dialog_closes_the_ones_it_opened() {
        let (outer_cancels, inner_cancels) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (backend, mut host, _) = window(nested(outer_cancels.clone(), inner_cancels.clone()));
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        assert_eq!(titles(&host), ["Outer", "Inner"]);

        // The window closing cancels them, the inner one first.
        host.on_cancel(&mut EventCtx::new());
        assert!(titles(&host).is_empty());
        assert_eq!((outer_cancels.get(), inner_cancels.get()), (1, 1));
    }

    #[test]
    fn a_dialog_closed_from_outside_takes_its_children_with_it() {
        let inner_cancels = Rc::new(Cell::new(0));
        let (_backend, host, _) = window(|_| {});
        let outer = crate::dialogs::show_modal("Preferences", body("Accounts"));
        host.dialogs.borrow_mut().update(None);
        // What a handler in the preferences asks for is theirs.
        let seen = inner_cancels.clone();
        let path = vec![outer.clone().into()];
        crate::dialogs::with_opener(path, || {
            crate::dialogs::show_modal("Add Account", body("Server"))
                .on_cancel(move |_| seen.set(seen.get() + 1));
            crate::dialogs::show_error("Problem", "Can't reach the server.");
        });
        host.dialogs.borrow_mut().update(None);
        assert_eq!(titles(&host), ["Preferences", "Add Account", "Problem"]);

        outer.close();
        host.dialogs.borrow_mut().update(None);
        assert!(
            titles(&host).is_empty(),
            "the preferences took their dialogs along"
        );
        assert_eq!(
            inner_cancels.get(),
            0,
            "closed from outside, no handler runs"
        );
    }

    #[test]
    fn closing_a_dialog_from_outside_in_an_event_runs_no_child_handlers() {
        let outer_handle: Rc<RefCell<Option<DialogHandle>>> = Rc::new(RefCell::new(None));
        let close_now = Rc::new(Cell::new(false));
        let (outer_cancels, outer_dismisses) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));
        let (inner_cancels, inner_dismisses) = (Rc::new(Cell::new(0)), Rc::new(Cell::new(0)));

        let outer_slot = outer_handle.clone();
        let (oc, od, ic, id) = (
            outer_cancels.clone(),
            outer_dismisses.clone(),
            inner_cancels.clone(),
            inner_dismisses.clone(),
        );
        let flag = close_now.clone();
        let content = Container::new(400, 300)
            .add(Button::new(SHOW, "Show").on_click(move |_, cx| {
                let (ic, id) = (ic.clone(), id.clone());
                let (oc, od) = (oc.clone(), od.clone());
                let more = Button::fit("More…")
                    .with_default(true)
                    .on_click(move |_, cx| {
                        let (ic, id) = (ic.clone(), id.clone());
                        cx.show_modal("Inner", body("Child"))
                            .on_cancel(move |_| ic.set(ic.get() + 1))
                            .on_close(move |_, _| id.set(id.get() + 1));
                    });
                let outer = cx
                    .show_modal("Outer", Column::new().with_padding(16).add(more))
                    .on_cancel(move |_| oc.set(oc.get() + 1))
                    .on_close(move |_, _| od.set(od.get() + 1));
                *outer_slot.borrow_mut() = Some(outer.into());
            }))
            .add(
                crate::widgets::Timer::new(std::time::Duration::ZERO).on_tick(move |_, _, _| {
                    if flag.get()
                        && let Some(h) = outer_handle.borrow().as_ref()
                    {
                        h.close();
                    }
                }),
            );
        let mut host = DialogHost::new(Box::new(content) as Box<dyn Widget>, Dialogs::handle());
        let backend = MockBackend::new(400, 300);
        backend.render(&mut host);

        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        assert_eq!(titles(&host), ["Outer", "Inner"]);

        // Arm the timer so it calls `outer.close()` during an event dispatch
        // (`update(Some(ctx))`), not `update(None)`.
        close_now.set(true);
        backend.dispatch(&mut host, &Event::Tick);
        backend.dispatch(&mut host, &Event::Tick);
        assert!(titles(&host).is_empty());
        assert_eq!(
            (
                outer_cancels.get(),
                outer_dismisses.get(),
                inner_cancels.get(),
                inner_dismisses.get()
            ),
            (0, 0, 0, 0),
            "closing from outside runs neither the dialog's nor its children's handlers"
        );
    }

    #[test]
    fn a_dialog_closing_in_an_event_cancels_the_ones_it_opened() {
        let inner_cancels = Rc::new(Cell::new(0));
        let seen = inner_cancels.clone();
        let (backend, mut host, _) = window(move |cx| {
            let seen = seen.clone();
            // Opens a dialog of its own, then closes itself on the second
            // tick — the way a "Synchronizing…" dialog closes once it's done.
            let done = crate::widgets::Timer::new(std::time::Duration::ZERO)
                .on_tick(|_, cx, _| cx.request_dismiss());
            let more = Button::fit("Details…")
                .with_default(true)
                .on_click(move |_, cx| {
                    let seen = seen.clone();
                    cx.show_modal("Details", body("…"))
                        .on_cancel(move |_| seen.set(seen.get() + 1));
                });
            cx.show_modal(
                "Synchronizing",
                Column::new().with_padding(16).add(more).add(done),
            );
        });
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        assert_eq!(titles(&host), ["Synchronizing", "Details"]);

        backend.dispatch(&mut host, &Event::Tick);
        backend.dispatch(&mut host, &Event::Tick);
        assert!(titles(&host).is_empty());
        assert_eq!(inner_cancels.get(), 1, "the details were cancelled with it");
    }

    #[test]
    fn what_the_root_asks_for_stays_the_roots() {
        let (backend, mut host, _) = window(nested(Rc::new(Cell::new(0)), Rc::new(Cell::new(0))));
        click(&backend, &mut host, center(SHOW));
        press(&backend, &mut host, NamedKey::Enter);
        crate::dialogs::show_info("Synced", "Three new events.");
        host.dialogs.borrow_mut().update(None);
        let shown = host.dialogs.borrow().shown();
        assert_eq!(shown[2].title, "Synced");
        assert_eq!(shown[2].opener, None, "asked for outside any dialog");

        // It is on top, so it takes the keys first.
        backend.dispatch(&mut host, &key(NamedKey::Escape));
        assert_eq!(titles(&host), ["Outer", "Inner"]);
    }

    #[test]
    fn the_mock_keeps_the_dialogs_over_any_tree() {
        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300).add(Button::new(SHOW, "Show").on_click(|_, cx| {
            cx.show_confirm("Quit", "Quit now?", "Quit", |cx| cx.close());
        }));
        backend.render(&mut root);
        click(&backend, &mut root, center(SHOW));
        let shown = backend.dialogs();
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].title, "Quit");
        assert_eq!(shown[0].buttons, ["Quit", "Cancel"]);

        backend.dispatch(&mut root, &key(NamedKey::Escape));
        assert!(backend.dialogs().is_empty(), "keys go to the dialog on top");

        // A dialog asked for by a test opens by the next render.
        crate::dialogs::show_info("Hello", "From the test.");
        backend.render(&mut root);
        assert_eq!(backend.dialogs()[0].title, "Hello");
    }

    /// A test that asks for a dialog before it makes its backend — building
    /// the dialog first — finds it open by the first render.
    #[test]
    fn a_dialog_asked_for_before_the_mock_backend_opens_with_it() {
        let early = crate::dialogs::show_error("Early", "Asked for first.");
        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300);
        backend.render(&mut root);
        assert_eq!(backend.dialogs().len(), 1);
        assert_eq!(backend.dialogs()[0].title, "Early");
        assert!(early.is_open());
    }

    #[test]
    fn any_open_and_top_title_track_dialog_lifecycle_and_handlers() {
        let seen_before = Rc::new(Cell::new(true));
        let seen_after = Rc::new(Cell::new(false));
        let seen_in_tick = Rc::new(Cell::new(false));
        let (sb, sa, st) = (
            seen_before.clone(),
            seen_after.clone(),
            seen_in_tick.clone(),
        );

        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300)
            .add(Button::new(SHOW, "Show").on_click(move |_, cx| {
                sb.set(cx.has_dialog());
                let more = Button::fit("More…").with_default(true).on_click(|_, cx| {
                    cx.show_modal("Inner", body("Child"));
                });
                cx.show_modal("Outer", Column::new().with_padding(16).add(more));
                sa.set(cx.has_dialog());
            }))
            .add(
                crate::widgets::Timer::new(std::time::Duration::ZERO)
                    .on_tick(move |_, cx, _| st.set(cx.has_dialog())),
            );
        backend.render(&mut root);
        assert!(!crate::dialogs::any_open());
        assert_eq!(crate::dialogs::top_title(), None);

        click(&backend, &mut root, center(SHOW));
        assert!(!seen_before.get());
        assert!(seen_after.get());
        assert!(crate::dialogs::any_open());
        assert_eq!(crate::dialogs::top_title().as_deref(), Some("Outer"));

        backend.dispatch(&mut root, &Event::Tick);
        backend.dispatch(&mut root, &Event::Tick);
        assert!(seen_in_tick.get(), "has_dialog works inside tick handler");

        press(&backend, &mut root, NamedKey::Enter);
        assert!(crate::dialogs::any_open());
        assert_eq!(crate::dialogs::top_title().as_deref(), Some("Inner"));

        backend.dispatch(&mut root, &key(NamedKey::Escape));
        assert!(crate::dialogs::any_open());
        assert_eq!(crate::dialogs::top_title().as_deref(), Some("Outer"));

        backend.dispatch(&mut root, &key(NamedKey::Escape));
        assert!(!crate::dialogs::any_open());
        assert_eq!(crate::dialogs::top_title(), None);
    }

    #[test]
    fn mock_backend_can_click_cancel_and_close_dialogs() {
        let chosen = Rc::new(RefCell::new(Vec::new()));
        let cancelled = Rc::new(Cell::new(0));
        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300);

        let (seen, cancel) = (chosen.clone(), cancelled.clone());
        crate::dialogs::show_choice("Close", "Save changes?")
            .with_choice("save", "Save")
            .with_choice("discard", "Discard")
            .on_accept(move |_, choice| seen.borrow_mut().push(choice))
            .on_cancel(move |_| cancel.set(cancel.get() + 1));
        backend.render(&mut root);
        assert!(backend.click_dialog_button(&mut root, "Discard"));
        assert_eq!(*chosen.borrow(), ["discard"]);
        assert!(backend.dialogs().is_empty());

        let cancel2 = cancelled.clone();
        crate::dialogs::show_confirm("Delete", "Delete it?", "Delete", |_| {})
            .on_cancel(move |_| cancel2.set(cancel2.get() + 1));
        backend.render(&mut root);
        backend.cancel_dialog(&mut root);
        assert_eq!(cancelled.get(), 1);
        assert!(backend.dialogs().is_empty());

        let cancel3 = cancelled.clone();
        crate::dialogs::show_info("Note", "Close me.")
            .on_cancel(move |_| cancel3.set(cancel3.get() + 1));
        backend.render(&mut root);
        assert!(backend.close_dialog());
        assert!(backend.dialogs().is_empty());
        assert_eq!(cancelled.get(), 1, "close_dialog runs no handlers");
        assert!(!backend.close_dialog());
    }

    #[test]
    fn unhandled_dialog_key_reaches_root_on_dialog_key_with_top_title() {
        type KeyLog = Rc<RefCell<Vec<(Key, Option<String>)>>>;

        struct HelpRoot {
            inner: Container,
            seen: KeyLog,
        }

        impl crate::decorator::Decorator for HelpRoot {
            type Inner = Container;
            fn inner(&self) -> &Container {
                &self.inner
            }
            fn inner_mut(&mut self) -> &mut Container {
                &mut self.inner
            }
            fn on_dialog_key(
                &mut self,
                key: Key,
                modifiers: Modifiers,
                _ctx: &mut EventCtx,
            ) -> bool {
                if key == Key::Named(NamedKey::F1)
                    && !modifiers.shift
                    && !modifiers.control
                    && !modifiers.alt
                {
                    self.seen
                        .borrow_mut()
                        .push((key, crate::dialogs::top_title()));
                    return true;
                }
                false
            }
        }

        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut root = HelpRoot {
            inner: Container::new(400, 300),
            seen: seen.clone(),
        };
        let backend = MockBackend::new(400, 300);

        crate::dialogs::show_modal("Preferences", Label::fit("Settings"));
        backend.render(&mut root);

        backend.dispatch(&mut root, &key(NamedKey::F1));
        assert_eq!(
            *seen.borrow(),
            [(Key::Named(NamedKey::F1), Some("Preferences".to_string()))]
        );
        assert_eq!(
            backend.dialogs().len(),
            1,
            "dialog remains open after F1 help"
        );

        // Escape is consumed by the modal itself and must not trigger on_dialog_key.
        backend.dispatch(&mut root, &key(NamedKey::Escape));
        assert!(backend.dialogs().is_empty());
        assert_eq!(seen.borrow().len(), 1);
    }

    #[test]
    fn show_prompt_validates_replaces_selected_text_and_handles_cancel() {
        let renamed = Rc::new(RefCell::new(None::<String>));
        let cancelled = Rc::new(Cell::new(0));
        let outcomes = Rc::new(RefCell::new(Vec::new()));
        let (r, c, o) = (renamed.clone(), cancelled.clone(), outcomes.clone());

        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300);
        crate::dialogs::show_prompt("Rename Slide", "&Name:", "Old")
            .on_accept(move |_, text| {
                *r.borrow_mut() = Some(text);
            })
            .with_ok_label("Rename")
            .validate(|s| {
                if s.trim().is_empty() {
                    Err("Name cannot be empty.".into())
                } else {
                    Ok(())
                }
            })
            .on_cancel(move |_| c.set(c.get() + 1))
            .on_close(move |_, outcome| o.borrow_mut().push(outcome));
        backend.render(&mut root);
        assert_eq!(backend.dialogs()[0].title, "Rename Slide");

        // Initial text is selected, so Backspace clears it in one keystroke.
        backend.dispatch(&mut root, &key(NamedKey::Backspace));
        press(&backend, &mut root, NamedKey::Enter);
        assert_eq!(backend.dialogs().len(), 1, "empty name vetoed by validator");
        assert!(renamed.borrow().is_none());

        // Type a new name and press Rename.
        for ch in "Intro".chars() {
            backend.dispatch(
                &mut root,
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
            );
        }
        assert!(backend.click_dialog_button(&mut root, "Rename"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(renamed.borrow().as_deref(), Some("Intro"));
        assert_eq!(cancelled.get(), 0);
        assert_eq!(*outcomes.borrow(), [crate::CloseOutcome::Accepted]);

        // Escape cancels without invoking on_ok.
        let (r2, c2) = (renamed.clone(), cancelled.clone());
        crate::dialogs::show_prompt("Rename Slide", "&Name:", "Intro")
            .on_accept(move |_, text| {
                *r2.borrow_mut() = Some(text);
            })
            .on_cancel(move |_| c2.set(c2.get() + 1));
        backend.render(&mut root);
        backend.cancel_dialog(&mut root);
        assert!(backend.dialogs().is_empty());
        assert_eq!(renamed.borrow().as_deref(), Some("Intro"));
        assert_eq!(cancelled.get(), 1);
    }

    #[test]
    fn show_prompt_non_empty_and_parsed_deliver_trimmed_or_typed_values() {
        let title = Rc::new(RefCell::new(None::<String>));
        let t = title.clone();
        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300);

        crate::dialogs::show_prompt("Page Title", "&Title:", "   ")
            .on_accept(move |_, s| {
                *t.borrow_mut() = Some(s);
            })
            .non_empty("Please give the page a title.");
        backend.render(&mut root);

        // Whitespace-only is rejected by non_empty.
        press(&backend, &mut root, NamedKey::Enter);
        assert_eq!(backend.dialogs().len(), 1);
        assert!(title.borrow().is_none());

        for ch in "  Notes  ".chars() {
            backend.dispatch(
                &mut root,
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
            );
        }
        press(&backend, &mut root, NamedKey::Enter);
        assert!(backend.dialogs().is_empty());
        assert_eq!(title.borrow().as_deref(), Some("Notes"));

        // Single-pass typed parsing with non-Clone payload.
        struct Port(u16);
        let parsed = Rc::new(RefCell::new(None::<u16>));
        let p = parsed.clone();
        crate::dialogs::show_prompt_parsed("Port", "&Port:", "bad", |s| {
            s.parse::<u16>()
                .map(Port)
                .map_err(|_| "Enter a valid port.".into())
        })
        .trimmed()
        .with_ok_label("Connect")
        .on_accept(move |_, port| *p.borrow_mut() = Some(port.0));
        backend.render(&mut root);

        // Invalid text stays open.
        press(&backend, &mut root, NamedKey::Enter);
        assert_eq!(backend.dialogs().len(), 1);
        assert!(parsed.borrow().is_none());

        // Replace selected text with a valid padded number.
        for ch in " 8080 ".chars() {
            backend.dispatch(
                &mut root,
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
            );
        }
        assert!(backend.click_dialog_button(&mut root, "Connect"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*parsed.borrow(), Some(8080));
    }
}
