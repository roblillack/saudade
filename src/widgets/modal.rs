use std::cell::Cell;
use std::rc::Rc;

use crate::event::{CloseOutcome, CloseRequest, Event, EventCtx, Key, NamedKey};
use crate::geometry::{Point, Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupId, PopupRequest, Widget};

pub(crate) type DismissHandler = Box<dyn FnMut(&mut EventCtx)>;
pub(crate) type CloseHandler = Box<dyn FnMut(&mut EventCtx, CloseOutcome)>;

/// A modal dialog hosted in its own top-level window.
///
/// `Modal` is the general-purpose modal facility: it owns an arbitrary content
/// [`Widget`] and presents it centered over the parent in a real OS window
/// (the runtime opens a [`PopupKind::Dialog`](crate::PopupKind::Dialog)
/// toplevel for it). While it is up it is *modal* — it captures every pointer
/// and keyboard event in the widget tree, so the widgets behind it can't be
/// interacted with. Escape (and the
/// window's close button, which the runtime maps to Escape) dismisses it.
///
/// Content closes the dialog by calling
/// [`EventCtx::request_dismiss`](crate::EventCtx::request_dismiss) — typically
/// from an OK / Close button's `on_click`. When the modal dismisses (via
/// Escape, the close button, content's request, or [`Modal::dismiss`]) it runs
/// its optional [`on_dismiss`](Modal::on_dismiss) handler, which is where the
/// caller commits whatever the dialog was editing.
///
/// The message-box [`Dialog`](crate::Dialog) is built on top of `Modal`: it
/// supplies a small body that draws the icon, message, and OK button. Custom
/// dialogs supply their own content — for example the 7GUIs circle-drawer hosts
/// a diameter [`Slider`](crate::Slider) here.
///
/// Like the message box, `Modal` lives in the widget tree as a normally-empty
/// overlay (`Column::add_overlay`). It paints nothing in the main pass; its
/// body is drawn during the popup pass into the toplevel the runtime opens.
///
/// # Hosting content
///
/// [`show`](Modal::show) opens the dialog as big as its content: a
/// [`Column`](crate::Column) or [`Row`](crate::Row) as big as its children
/// need, a [`Container`](crate::Container) as big as it was built. Content
/// with no size of its own — a custom widget that fills whatever room it gets
/// — is shown with [`show_sized`](Modal::show_sized) instead. Widgets in it
/// that [fit](Widget::fit) what they show, such as a
/// [`Label::fit`](crate::Label::fit), are fit as it is shown.
///
/// ```
/// # use saudade::*;
/// let mut modal = Modal::new();
/// modal.show(
///     "Adjust diameter",
///     Column::new()
///         .with_padding(16)
///         .with_spacing(8)
///         .add(Label::fit("Diameter:"))
///         .add(Slider::fit(4, 160))
///         .add(Button::fit("OK")),
/// );
/// ```
///
/// The content is laid out into the dialog's client rectangle (in the root
/// widget's coordinate space), so it must be a layout-aware widget that honors
/// the bounds passed to [`Widget::layout`] — a `Column`/`Row`, a custom widget
/// that positions itself relative to that rect, or a
/// [`Container`](crate::Container) built at `(0, 0)`, which shifts its children
/// to the origin it is laid out at. Children that ignore `layout` themselves
/// ([`Bevel`](crate::Bevel), [`Image`](crate::Image)) stay where they were
/// put, so they don't belong in one.
pub struct Modal {
    open: bool,
    /// Which popup the dialog is: a fresh one each time it opens, so each
    /// dialog it shows gets a window, and a title, of its own.
    popup_id: PopupId,
    title: String,
    size: Size,
    /// Parent bounds last seen in `layout`; used to center at show time.
    parent_bounds: Rect,
    /// Top-left of the dialog in root coordinates, frozen at show time so a
    /// parent resize doesn't yank the dialog around.
    frozen_origin: Option<Point>,
    content: Option<Box<dyn Widget>>,
    on_dismiss: Option<DismissHandler>,
    on_accept: Option<DismissHandler>,
    on_cancel: Option<DismissHandler>,
    on_close: Option<CloseHandler>,
    /// Where to note how the dialog closed, for the handle of a dialog an app
    /// keeps (see [`crate::dialogs`]).
    outcome: Option<Rc<Cell<Option<CloseOutcome>>>>,
    /// `show` and `dismiss` open or close the dialog outside an event of its
    /// own, and repaint the whole window through it: the dialog comes and goes
    /// over everything, and with the window it may be hosted in.
    redraw: Redraw,
}

impl Modal {
    pub fn new() -> Self {
        Self {
            open: false,
            popup_id: PopupId::new(),
            title: String::new(),
            size: Size::new(320, 160),
            parent_bounds: Rect::new(0, 0, 0, 0),
            frozen_origin: None,
            content: None,
            on_dismiss: None,
            on_accept: None,
            on_cancel: None,
            on_close: None,
            outcome: None,
            redraw: Redraw::new(),
        }
    }

    /// Install a handler run whenever the dialog is dismissed (by any route).
    /// This is where the caller commits the result of the dialog.
    pub fn on_dismiss(mut self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }

    /// Install (or replace) the dismiss handler after construction.
    pub fn set_on_dismiss(&mut self, handler: impl FnMut(&mut EventCtx) + 'static) {
        self.on_dismiss = Some(Box::new(handler));
    }

    /// Install a handler run when the dialog is accepted — closed via
    /// [`EventCtx::request_accept`] — before [`on_dismiss`](Self::on_dismiss).
    pub fn on_accept(mut self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.on_accept = Some(Box::new(handler));
        self
    }

    /// Install (or replace) the accept handler after construction.
    pub fn set_on_accept(&mut self, handler: impl FnMut(&mut EventCtx) + 'static) {
        self.on_accept = Some(Box::new(handler));
    }

    /// Install a handler run when the dialog is cancelled — closed with
    /// Escape or the window's close button rather than by its content's
    /// [`request_dismiss`](EventCtx::request_dismiss) — after the content's
    /// own [`on_cancel`](Widget::on_cancel) and before
    /// [`on_dismiss`](Self::on_dismiss).
    pub fn on_cancel(mut self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.on_cancel = Some(Box::new(handler));
        self
    }

    /// Install (or replace) the cancel handler after construction.
    pub fn set_on_cancel(&mut self, handler: impl FnMut(&mut EventCtx) + 'static) {
        self.on_cancel = Some(Box::new(handler));
    }

    /// Install a handler told how the dialog closed (`Accepted`, `Cancelled`,
    /// or `Dismissed`), run before [`on_dismiss`](Self::on_dismiss).
    pub fn on_close(mut self, handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static) -> Self {
        self.on_close = Some(Box::new(handler));
        self
    }

    /// Install (or replace) the close-outcome handler after construction.
    pub fn set_on_close(&mut self, handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static) {
        self.on_close = Some(Box::new(handler));
    }

    /// Open the dialog, centered over the parent, as big as `content` — see
    /// [`Modal`]. `content` is laid out into the dialog's client area and given
    /// initial focus.
    pub fn show(&mut self, title: impl Into<String>, content: impl Widget + 'static) {
        self.open_with(title, None, Box::new(content));
    }

    /// Open the dialog, centered over the parent, hosting `content` at the
    /// given logical size, whatever size `content` is: for content that fills
    /// whatever room it gets.
    pub fn show_sized(
        &mut self,
        title: impl Into<String>,
        size: Size,
        content: impl Widget + 'static,
    ) {
        self.open_with(title, Some(size), Box::new(content));
    }

    /// Open the dialog at `size`, or as big as `content` for `None`.
    pub(crate) fn open_with(
        &mut self,
        title: impl Into<String>,
        size: Option<Size>,
        mut content: Box<dyn Widget>,
    ) {
        // Shown after the window opened, the content wasn't fit with the rest
        // of the tree: a `Label::fit` in it is fit here.
        crate::widget::fit_with_system_fonts(content.as_mut());
        let size = size.unwrap_or_else(|| {
            let b = content.bounds();
            Size::new(b.w, b.h)
        });
        self.title = title.into();
        self.size = Size::new(size.w.max(80), size.h.max(48));
        self.open = true;
        self.popup_id = PopupId::new();
        self.frozen_origin = self.centered_origin();
        if let Some(rect) = self.frozen_origin.map(|o| self.rect_at(o)) {
            content.layout(rect);
        }
        content.focus_first();
        self.content = Some(content);
        self.redraw.request_full();
    }

    /// Open the dialog `request` describes, with its handlers, where it has
    /// them, in place of this one's.
    pub(crate) fn open_request(&mut self, request: ModalRequest) {
        let ModalRequest {
            title,
            content,
            size,
            on_accept,
            on_cancel,
            on_close,
        } = request;
        if let Some(handler) = on_accept {
            self.on_accept = Some(handler);
        }
        if let Some(handler) = on_cancel {
            self.on_cancel = Some(handler);
        }
        if let Some(handler) = on_close {
            self.on_close = Some(handler);
        }
        self.open_with(title, size, content);
    }

    /// Find the bounds of the button labeled `label` inside this modal's
    /// content, if any.
    pub(crate) fn find_button_rect(&mut self, label: &str) -> Option<Rect> {
        // A label matches with or without its `&` mnemonic marker.
        let wanted = crate::widgets::mnemonic::parse_label(label).display;
        fn search(widget: &mut dyn Widget, label: &str) -> Option<Rect> {
            if widget
                .button_label()
                .is_some_and(|l| crate::widgets::mnemonic::parse_label(l).display == label)
            {
                return Some(widget.bounds());
            }
            let mut found = None;
            widget.for_each_child(&mut |child| {
                if found.is_none() {
                    found = search(child, label);
                }
            });
            found
        }
        search(self.content.as_mut()?.as_mut(), &wanted)
    }

    /// Cancel the dialog as Escape would: the content's
    /// [`on_cancel`](Widget::on_cancel), then the dialog's own, then
    /// [`on_dismiss`](Self::on_dismiss), and it is closed. Nothing happens if
    /// it isn't open.
    pub(crate) fn cancel(&mut self, ctx: &mut EventCtx) {
        if !self.open {
            return;
        }
        if let Some(content) = self.content.as_mut() {
            content.on_cancel(ctx);
        }
        if let Some(handler) = self.on_cancel.as_mut() {
            handler(ctx);
        }
        self.fire_dismiss_with(ctx, CloseOutcome::Cancelled);
    }

    /// Close the dialog without running `on_dismiss`. Use this for a
    /// programmatic close; the usual route is content calling
    /// [`EventCtx::request_dismiss`] (which *does* fire `on_dismiss`).
    pub fn dismiss(&mut self) {
        if self.open {
            self.redraw.request_full();
        }
        self.open = false;
        self.frozen_origin = None;
        self.content = None;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    fn centered_origin(&self) -> Option<Point> {
        if self.parent_bounds.w <= 0 || self.parent_bounds.h <= 0 {
            return None;
        }
        Some(self.centered())
    }

    fn rect_at(&self, origin: Point) -> Rect {
        Rect::new(origin.x, origin.y, self.size.w, self.size.h)
    }

    /// The dialog's rectangle in root coordinates, falling back to a freshly
    /// computed centered position when no origin has been frozen yet.
    pub(crate) fn rect(&self) -> Rect {
        let origin = self.frozen_origin.unwrap_or_else(|| self.centered());
        self.rect_at(origin)
    }

    /// The origin that centers the dialog over the parent — or puts it at the
    /// parent's top-left corner, if the dialog is the bigger. The window
    /// manager places a dialog's window, so this is less about where it shows
    /// than about which rectangle it is: dialogs over parents laid out apart
    /// stay apart, the dialogs an app keeps stacked included.
    fn centered(&self) -> Point {
        let b = self.parent_bounds;
        let px = b.x + (b.w - self.size.w) / 2;
        let py = b.y + (b.h - self.size.h) / 2;
        Point::new(px.max(b.x), py.max(b.y))
    }

    /// Note how the dialog closes in `slot`, as it closes.
    pub(crate) fn set_outcome_slot(&mut self, slot: Rc<Cell<Option<CloseOutcome>>>) {
        self.outcome = Some(slot);
    }

    /// Run `on_accept` (if accepted), `on_close(outcome)`, and `on_dismiss`,
    /// then tear the dialog down.
    fn fire_dismiss_with(&mut self, ctx: &mut EventCtx, outcome: CloseOutcome) {
        ctx.dismiss_requested = false;
        ctx.close_request = None;
        if let Some(slot) = &self.outcome {
            slot.set(Some(outcome));
        }
        if outcome == CloseOutcome::Accepted
            && let Some(handler) = self.on_accept.as_mut()
        {
            handler(ctx);
        }
        if let Some(handler) = self.on_close.as_mut() {
            handler(ctx, outcome);
        }
        if let Some(handler) = self.on_dismiss.as_mut() {
            handler(ctx);
        }
        self.dismiss();
        ctx.request_paint();
    }
}

impl Default for Modal {
    fn default() -> Self {
        Self::new()
    }
}

impl Widget for Modal {
    fn bounds(&self) -> Rect {
        if self.open {
            self.rect()
        } else {
            Rect::new(0, 0, 0, 0)
        }
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        if let Some(content) = self.content.as_mut() {
            f(content.as_mut());
        }
    }

    fn layout(&mut self, bounds: Rect) {
        self.parent_bounds = bounds;
        if self.open {
            if self.frozen_origin.is_none() {
                self.frozen_origin = self.centered_origin();
            }
            let rect = self.rect();
            if let Some(content) = self.content.as_mut() {
                content.layout(rect);
            }
        }
    }

    fn paint(&mut self, _painter: &mut Painter, _theme: &Theme) {

        // The dialog body lives in its own top-level window; nothing is drawn
        // in the main window's normal pass.
    }

    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        // Skip the main pass entirely — the dialog lives in its own top-level
        // window opened by the runtime.
        if !self.open || !painter.is_popup_pass() {
            return;
        }
        let rect = self.rect();
        // Each popup window in a nested stack (e.g. our dialog and a Dropdown
        // opened inside it) runs the same paint pass against the root, so
        // every paint_overlay sees every popup pass. Only stamp the dialog
        // body when this pass is *ours*; for nested-popup passes we just
        // forward to the content so the nested widget can find its own pass.
        let is_our_pass = painter.popup_id() == Some(self.popup_id);
        if is_our_pass {
            // Plain background fill across the client area; the WM /
            // compositor draws the surrounding chrome (title bar, close
            // button).
            painter.fill_rect(rect, theme.background);
        }
        if let Some(content) = self.content.as_mut() {
            if is_our_pass {
                content.paint(painter, theme);
            }
            content.paint_overlay(painter, theme);
        }
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if !self.open {
            return;
        }
        // Forward to content *first*, including Escape — so a widget inside
        // (e.g. a button mid keyboard-press) can intercept Esc to cancel its
        // own in-flight activation and consume the event. We only treat
        // Escape as a dismiss when nothing inside handled it.
        if let Some(content) = self.content.as_mut() {
            content.event(event, ctx);
        }
        if let Some(req) = ctx.take_close_request() {
            match req {
                CloseRequest::Accept => self.fire_dismiss_with(ctx, CloseOutcome::Accepted),
                CloseRequest::Cancel => self.cancel(ctx),
                CloseRequest::Dismiss => self.fire_dismiss_with(ctx, CloseOutcome::Dismissed),
            }
            return;
        }
        if matches!(
            event,
            Event::KeyDown {
                key: Key::Named(NamedKey::Escape),
                ..
            }
        ) && !ctx.is_consumed()
        {
            // Escape (or a WM close, which the runtime maps to Escape) that no
            // child handled cancels the dialog. Let the content react — e.g.
            // revert a live preview — before it is torn down, so closing this
            // way is as clean as pressing the content's own Cancel button.
            self.cancel(ctx);
            // Handled: a modal this one is the content of — the dialog it was
            // opened over — must not take the same Escape as its own.
            ctx.consume_event();
        }
    }

    fn captures_pointer(&self) -> bool {
        // Modal: swallow every event in the tree while open.
        self.open
    }

    fn accepts_accelerators(&self) -> bool {
        self.open
    }

    fn takes_key(&self, key: crate::event::Key, modifiers: crate::event::Modifiers) -> bool {
        self.content
            .as_ref()
            .is_some_and(|c| c.takes_key(key, modifiers))
    }

    /// The dialog's default button is its own, not the window's it is over.
    fn has_default_button(&mut self) -> bool {
        false
    }

    /// The dialog shows its own default button, whatever the window it is
    /// over does.
    fn show_default(&mut self, _shown: crate::widget::DefaultShown) {
        if let Some(content) = self.content.as_mut() {
            crate::widget::show_default_button(content.as_mut());
        }
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        if !self.open {
            return None;
        }
        Some(PopupRequest::dialog(
            self.popup_id,
            self.rect(),
            self.title.clone(),
        ))
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        // The dialog's own window first, then any popup the hosted content
        // wants (e.g. a `Dropdown` list opened inside the dialog) — that nested
        // request would otherwise be lost, since the dialog is the only popup
        // the tree surfaced before.
        if let Some(req) = self.popup_request() {
            out.push(req);
            if let Some(content) = self.content.as_ref() {
                content.collect_popups(out);
            }
        }
    }

    fn wants_ticks(&self) -> bool {
        self.open && self.content.as_ref().is_some_and(|c| c.wants_ticks())
    }
}

/// A dialog asked for with [`show_modal`](crate::dialogs::show_modal), to be
/// opened in the stack an app keeps over its root.
pub(crate) struct ModalRequest {
    pub(crate) title: String,
    pub(crate) content: Box<dyn Widget>,
    pub(crate) size: Option<Size>,
    pub(crate) on_accept: Option<DismissHandler>,
    pub(crate) on_cancel: Option<DismissHandler>,
    pub(crate) on_close: Option<CloseHandler>,
}

impl ModalRequest {
    pub(crate) fn new(title: String, content: Box<dyn Widget>) -> Self {
        Self {
            title,
            content,
            size: None,
            on_accept: None,
            on_cancel: None,
            on_close: None,
        }
    }
}
