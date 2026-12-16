use crate::event::{Event, EventCtx, Key, NamedKey};
use crate::geometry::{Point, Rect, Size};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::{PopupKind, PopupRequest, Widget};

type DismissHandler = Box<dyn FnMut(&mut EventCtx)>;

/// A modal dialog hosted in its own top-level window.
///
/// `Modal` is the general-purpose modal facility: it owns an arbitrary content
/// [`Widget`] and presents it centered over the parent in a real OS window
/// (the runtime opens a [`PopupKind::Dialog`] toplevel for it). While it is up
/// it is *modal* — it captures every pointer and keyboard event in the widget
/// tree, so the widgets behind it can't be interacted with. Escape (and the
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
    title: String,
    size: Size,
    /// Parent bounds last seen in `layout`; used to center at show time.
    parent_bounds: Rect,
    /// Top-left of the dialog in root coordinates, frozen at show time so a
    /// parent resize doesn't yank the dialog around.
    frozen_origin: Option<Point>,
    content: Option<Box<dyn Widget>>,
    on_dismiss: Option<DismissHandler>,
    /// `show` and `dismiss` open or close the dialog outside an event of its
    /// own, and repaint the whole window through it: the dialog comes and goes
    /// over everything, and with the window it may be hosted in.
    redraw: Redraw,
}

impl Modal {
    pub fn new() -> Self {
        Self {
            open: false,
            title: String::new(),
            size: Size::new(320, 160),
            parent_bounds: Rect::new(0, 0, 0, 0),
            frozen_origin: None,
            content: None,
            on_dismiss: None,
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
        self.frozen_origin = self.centered_origin();
        if let Some(rect) = self.frozen_origin.map(|o| self.rect_at(o)) {
            content.layout(rect);
        }
        content.focus_first();
        self.content = Some(content);
        self.redraw.request_full();
    }

    /// Open the dialog `request` describes, with its dismiss handler, if it
    /// has one, in place of this one's.
    pub(crate) fn open_request(&mut self, request: ModalRequest) {
        let ModalRequest {
            title,
            content,
            size,
            on_dismiss,
        } = request;
        if let Some(handler) = on_dismiss {
            self.on_dismiss = Some(handler);
        }
        self.open_with(title, size, content);
    }

    /// The title the dialog was opened with.
    pub(crate) fn title(&self) -> &str {
        &self.title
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
        let px = self.parent_bounds.x + (self.parent_bounds.w - self.size.w) / 2;
        let py = self.parent_bounds.y + (self.parent_bounds.h - self.size.h) / 2;
        Some(Point::new(px.max(0), py.max(0)))
    }

    fn rect_at(&self, origin: Point) -> Rect {
        Rect::new(origin.x, origin.y, self.size.w, self.size.h)
    }

    /// The dialog's rectangle in root coordinates, falling back to a freshly
    /// computed centered position when no origin has been frozen yet.
    fn rect(&self) -> Rect {
        let origin = self.frozen_origin.unwrap_or_else(|| {
            let px = self.parent_bounds.x + (self.parent_bounds.w - self.size.w) / 2;
            let py = self.parent_bounds.y + (self.parent_bounds.h - self.size.h) / 2;
            Point::new(px.max(0), py.max(0))
        });
        self.rect_at(origin)
    }

    /// Run `on_dismiss` then tear the dialog down. Clears the dismiss request
    /// flag so it doesn't leak past this dispatch.
    fn fire_dismiss(&mut self, ctx: &mut EventCtx) {
        ctx.dismiss_requested = false;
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
        let is_our_pass = painter.popup_anchor() == Some(rect);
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
        if ctx.is_dismiss_requested() {
            self.fire_dismiss(ctx);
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
            if let Some(content) = self.content.as_mut() {
                content.on_cancel(ctx);
            }
            self.fire_dismiss(ctx);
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

    fn popup_request(&self) -> Option<PopupRequest> {
        if !self.open {
            return None;
        }
        Some(PopupRequest {
            rect: self.rect(),
            kind: PopupKind::Dialog,
            title: Some(self.title.clone()),
        })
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

/// A dialog a handler asked for with
/// [`EventCtx::show_modal`](crate::EventCtx::show_modal), to be opened once
/// the event is handled: what the call hands back, for setting what the
/// dialog needs beyond its title and content.
///
/// ```
/// # use saudade::*;
/// let open = Button::fit("Shadow…").on_click(|_, cx| {
///     let body = Column::new()
///         .with_padding(16)
///         .add(Label::fit("Blur:"))
///         .add(Slider::fit(0, 20))
///         .add(Button::fit("OK").on_click(|_, cx| cx.request_dismiss()));
///     cx.show_modal("Shadow", body)
///         .on_dismiss(|_| { /* keep what the dialog changed */ });
/// });
/// ```
pub struct ModalRequest {
    title: String,
    content: Box<dyn Widget>,
    size: Option<Size>,
    on_dismiss: Option<DismissHandler>,
}

impl ModalRequest {
    pub(crate) fn new(title: String, content: Box<dyn Widget>) -> Self {
        Self {
            title,
            content,
            size: None,
            on_dismiss: None,
        }
    }

    /// Open the dialog `width × height` logical pixels big, whatever size its
    /// content is — for content that fills whatever room it gets, as
    /// [`Modal::show_sized`] does. Without it the dialog is as big as its
    /// content.
    pub fn with_size(&mut self, width: i32, height: i32) -> &mut Self {
        self.size = Some(Size::new(width, height));
        self
    }

    /// Run `handler` when the dialog closes, however it closes: the content's
    /// [`request_dismiss`](EventCtx::request_dismiss), Escape, or the window's
    /// close button — as [`Modal::on_dismiss`] does. Escape and the close
    /// button first give the content its [`on_cancel`](Widget::on_cancel),
    /// to take back what it changed.
    pub fn on_dismiss(&mut self, handler: impl FnMut(&mut EventCtx) + 'static) -> &mut Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}
