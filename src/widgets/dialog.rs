use crate::event::{CloseOutcome, Event, EventCtx};
use crate::font::FontFamily;
use crate::geometry::{Rect, Size};
use crate::include_svg;
use crate::painter::Painter;
use crate::svg::SvgImage;
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::modal::{Modal, ModalRequest};
use crate::widgets::{Button, Container, Label};

const BUTTON_W: i32 = 70;
// Tall enough to give the 13pt label comfortable breathing room above and
// below — matches the push-button height the CRUD example uses.
const BUTTON_H: i32 = 26;
const ICON_SIZE: i32 = 32;
const PADDING: i32 = 16;
/// Vertical breathing room between the message block and the OK button.
const BUTTON_GAP: i32 = 16;
/// Classic message-box width. The message is word-wrapped to fit it, and the
/// height is derived from how many lines that takes (see [`fit`]), so a long
/// message grows the box downwards and never crowds the buttons.
const DEFAULT_WIDTH: i32 = 340;
/// Horizontal padding around a confirm button's label, each side.
const CONFIRM_BTN_PAD: i32 = 14;
/// Gap between the two buttons of a confirm box.
const CONFIRM_BTN_GAP: i32 = 10;
/// The cancel button's fixed label.
const CANCEL_LABEL: &str = "Cancel";

/// Size a box to its content: the classic width — or wider, if that is what it
/// takes to seat a button row `buttons_w` wide — and a height that stacks the
/// icon / wrapped message, a gap, and the buttons, each framed by `PADDING`.
/// Because the message is top-anchored and the buttons bottom-anchored,
/// fitting the content here is what keeps the two from colliding.
fn fit(
    painter: &Painter,
    theme: &Theme,
    message: &Label,
    icon: DialogIcon,
    buttons_w: i32,
) -> Size {
    let width = DEFAULT_WIDTH.max(PADDING + buttons_w + PADDING);
    let text_h = message.text_height(painter, theme, width - message_x(icon) - PADDING);
    let icon_h = if icon == DialogIcon::None {
        0
    } else {
        ICON_SIZE
    };
    let height = PADDING + text_h.max(icon_h) + BUTTON_GAP + BUTTON_H + PADDING;
    Size::new(width, height)
}

/// Width of a confirm button sized to hold `label` in the face buttons are set
/// in, never narrower than the classic [`BUTTON_W`].
fn confirm_button_w(painter: &Painter, theme: &Theme, label: &str) -> i32 {
    let text_w = painter
        .measure_text_styled(label, theme.font_size, FontFamily::Sans, theme.button_style)
        .w;
    (text_w + 2 * CONFIRM_BTN_PAD).max(BUTTON_W)
}

/// How far in from a body's left edge the message starts: past the icon, if
/// there is one.
fn message_x(icon: DialogIcon) -> i32 {
    if icon == DialogIcon::None {
        PADDING
    } else {
        PADDING + ICON_SIZE + PADDING
    }
}

/// Where the message goes in a body laid out at `rect`: right of the icon,
/// from the top padding down to the gap above the buttons. The message is a
/// [`Label`], which clips to its rect, so a message too long for a box pinned
/// with [`Dialog::with_size`] is cut off there rather than running under the
/// buttons.
fn message_rect(rect: Rect, icon: DialogIcon) -> Rect {
    let x = rect.x + message_x(icon);
    let y = rect.y + PADDING;
    let bottom = rect.bottom() - PADDING - BUTTON_H - BUTTON_GAP;
    Rect::new(x, y, rect.right() - PADDING - x, bottom - y)
}

/// What icon — if any — to show on the left of the message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DialogIcon {
    None,
    Info,
    Warning,
    Error,
}

/// A modal message / alert box.
///
/// `Dialog` is the ready-made message box built on the general-purpose
/// [`Modal`]: it hosts a body that draws an icon, the message, and a single OK
/// button — or, as a [confirmation](Self::show_confirm), a row of buttons
/// ending in Cancel. The message is word-wrapped to the box's classic width
/// (see [`Painter::wrap_text`]), and the box grows in height to fit it, so it
/// takes no line breaks of its own — a `\n` is for starting a new paragraph.
/// OK, Enter, Space, Escape, or the window's close button all dismiss it.
///
/// Most apps never own one: [`EventCtx::show_info`] and its siblings — or
/// [`dialogs::show_info`](crate::dialogs::show_info) and its siblings, where
/// there is no handler — show the box in the stack of dialogs the
/// [`App`](crate::App) keeps over the root widget, and hand back a
/// [`DialogHandle`](crate::dialogs::DialogHandle) for its handlers and size.
/// An app can still own one as an overlay (a [`Shared<Dialog>`](crate::Shared)
/// added with [`Column::add_overlay`](crate::Column::add_overlay)) and call
/// `show_warning` / `show_info` / `show_error` to display it; it shouldn't open
/// one that way while a dialog of the stack is up, which would take the events
/// meant for it.
///
/// As with any [`Modal`], the dialog opens in a real top-level window
/// (transient to the main window, with server-side decorations), so no
/// client-side title bar is drawn — the title rides along on the
/// [`PopupRequest`] and becomes the OS window title. How big the window is
/// depends on how the message wraps, which the box works out as it is shown,
/// with the fonts the windows paint with.
///
/// To run code when the dialog closes (the classic "OK closes the window"),
/// install an [`on_dismiss`](Dialog::on_dismiss) handler.
pub struct Dialog {
    modal: Modal,
    /// Explicit size set via [`with_size`]; `None` lets the dialog size itself
    /// to its message each time it's shown.
    size: Option<Size>,
}

type Handler = Box<dyn FnMut(&mut EventCtx)>;
type CloseHandler = Box<dyn FnMut(&mut EventCtx, CloseOutcome)>;

/// A box [`Dialog::show`] or [`Dialog::show_confirm`] asked for, or one asked
/// for with [`show_info`](crate::dialogs::show_info) and its siblings, on its
/// way to the stack an app keeps over its root (see
/// [`DialogHost`](crate::widgets::DialogHost)).
pub(crate) struct MessageRequest {
    title: String,
    icon: DialogIcon,
    message: String,
    /// Whether this is a box to choose in — a confirmation — rather than a
    /// message box, which has just OK.
    choice: bool,
    /// The buttons of a box to choose in but Cancel, which comes last — each
    /// label with what it runs before the box closes as accepted.
    buttons: Vec<(String, Handler)>,
    /// Label for the trailing cancel button on a confirmation box (`None`
    /// omits it). Defaults to `"Cancel"`.
    cancel_label: Option<String>,
    /// Index of the default / initially-focused button on a confirmation box.
    /// `None` means the trailing cancel button (or button 0 if omitted).
    default_button: Option<usize>,
    size: Option<Size>,
    on_accept: Option<Handler>,
    on_cancel: Option<Handler>,
    on_close: Option<CloseHandler>,
}

impl MessageRequest {
    /// A message box with just OK.
    pub(crate) fn message(
        title: impl Into<String>,
        message: impl Into<String>,
        icon: DialogIcon,
    ) -> Self {
        Self {
            title: title.into(),
            icon,
            message: message.into(),
            choice: false,
            buttons: Vec::new(),
            cancel_label: Some(CANCEL_LABEL.to_string()),
            default_button: None,
            size: None,
            on_accept: None,
            on_cancel: None,
            on_close: None,
        }
    }

    /// A box to choose in, with a warning icon: the buttons
    /// [`add_button`](Self::add_button) adds, and Cancel.
    pub(crate) fn choice(title: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            choice: true,
            ..Self::message(title, message, DialogIcon::Warning)
        }
    }

    /// A confirmation box: `affirm`, which runs `on_confirm`, and Cancel.
    fn confirm(
        title: impl Into<String>,
        message: impl Into<String>,
        affirm: impl Into<String>,
        on_confirm: impl FnMut(&mut EventCtx) + 'static,
    ) -> Self {
        let mut request = Self::choice(title, message);
        request.add_button(affirm.into(), Box::new(on_confirm));
        request
    }

    pub(crate) fn title(&self) -> &str {
        &self.title
    }

    pub(crate) fn message_text(&self) -> &str {
        &self.message
    }

    pub(crate) fn icon(&self) -> DialogIcon {
        self.icon
    }

    /// The labels of the buttons the box shows, left to right.
    pub(crate) fn button_labels(&self) -> Vec<String> {
        if !self.choice {
            return vec!["OK".to_string()];
        }
        let mut labels: Vec<String> = self.buttons.iter().map(|(l, _)| l.clone()).collect();
        if let Some(cancel) = &self.cancel_label {
            labels.push(cancel.clone());
        }
        labels
    }

    /// Another button for a box to choose in, before Cancel. A message box
    /// keeps just its OK.
    pub(crate) fn add_button(&mut self, label: String, handler: Handler) {
        if self.choice {
            self.buttons.push((label, handler));
        }
    }

    pub(crate) fn set_on_accept(&mut self, handler: Handler) {
        self.on_accept = Some(handler);
    }

    pub(crate) fn set_icon(&mut self, icon: DialogIcon) {
        self.icon = icon;
    }

    pub(crate) fn set_cancel_label(&mut self, label: Option<String>) {
        self.cancel_label = label;
    }

    pub(crate) fn set_default_button(&mut self, index: usize) {
        self.default_button = Some(index);
    }

    pub(crate) fn set_size(&mut self, size: Size) {
        self.size = Some(size);
    }

    pub(crate) fn set_on_cancel(&mut self, handler: Handler) {
        self.on_cancel = Some(handler);
    }

    pub(crate) fn set_on_close(&mut self, handler: CloseHandler) {
        self.on_close = Some(handler);
    }
}

impl Dialog {
    pub fn new() -> Self {
        Self {
            modal: Modal::new(),
            size: None,
        }
    }

    /// Pin the dialog to a fixed size, opting out of the content-based
    /// auto-sizing that [`show`](Self::show) otherwise applies. The message
    /// still wraps to the width this leaves it, and is cut off above the
    /// buttons if it doesn't fit.
    pub fn with_size(mut self, width: i32, height: i32) -> Self {
        self.size = Some(Size::new(width, height));
        self
    }

    pub fn on_dismiss(mut self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.modal.set_on_dismiss(handler);
        self
    }

    pub fn show(&mut self, title: impl Into<String>, message: impl Into<String>, icon: DialogIcon) {
        self.show_request(MessageRequest::message(title, message, icon));
    }

    pub fn show_warning(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.show(title, message, DialogIcon::Warning);
    }

    pub fn show_info(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.show(title, message, DialogIcon::Info);
    }

    pub fn show_error(&mut self, title: impl Into<String>, message: impl Into<String>) {
        self.show(title, message, DialogIcon::Error);
    }

    /// Show a two-button confirmation box. The affirmative button is labeled
    /// `affirm` and runs `on_confirm` before closing; the Cancel button, the
    /// window's close button, Escape, and Enter all close it *without* running
    /// the handler — so the safe choice is the one a stray keypress lands on. A
    /// warning icon flags that the affirmative action is the consequential one.
    pub fn show_confirm(
        &mut self,
        title: impl Into<String>,
        message: impl Into<String>,
        affirm: impl Into<String>,
        on_confirm: impl FnMut(&mut EventCtx) + 'static,
    ) {
        self.show_request(MessageRequest::confirm(title, message, affirm, on_confirm));
    }

    /// Show the box `request` describes, in place of any shown before. It is
    /// measured, and its window asked for, at once.
    pub(crate) fn show_request(&mut self, request: MessageRequest) {
        crate::widget::with_fit_painter(|painter, theme| self.open(request, painter, theme));
    }

    pub fn dismiss(&mut self) {
        self.modal.dismiss();
    }

    pub fn is_open(&self) -> bool {
        self.modal.is_open()
    }

    /// Where the box's window is, in the root widget's coordinates.
    pub(crate) fn rect(&self) -> Rect {
        self.modal.rect()
    }

    /// Bounds of the button labeled `label` inside the box, if any.
    pub(crate) fn find_button_rect(&mut self, label: &str) -> Option<Rect> {
        self.modal.find_button_rect(label)
    }

    /// Cancel the box as Escape would — see [`Modal`].
    pub(crate) fn cancel(&mut self, ctx: &mut EventCtx) {
        self.modal.cancel(ctx);
    }

    /// See [`Modal::set_outcome_slot`].
    pub(crate) fn set_outcome_slot(
        &mut self,
        slot: std::rc::Rc<std::cell::Cell<Option<crate::CloseOutcome>>>,
    ) {
        self.modal.set_outcome_slot(slot);
    }

    /// Open the box `request` describes, measured with `painter`.
    fn open(&mut self, request: MessageRequest, painter: &Painter, theme: &Theme) {
        let MessageRequest {
            title,
            icon,
            message,
            choice,
            buttons,
            cancel_label,
            default_button,
            size,
            on_accept,
            on_cancel,
            on_close,
        } = request;
        let message = Label::new(Rect::new(0, 0, 0, 0), message);
        let size = size.or(self.size);
        let body: Box<dyn Widget>;
        let size = if !choice {
            let size = size.unwrap_or_else(|| fit(painter, theme, &message, icon, BUTTON_W));
            body = Box::new(MessageBody::new(icon, message));
            size
        } else {
            let mut row: Vec<(String, i32, Option<Handler>)> = buttons
                .into_iter()
                .map(|(label, handler)| {
                    let w = confirm_button_w(painter, theme, &label);
                    (label, w, Some(handler))
                })
                .collect();
            let cancel_idx = cancel_label.as_ref().map(|label| {
                let w = confirm_button_w(painter, theme, label);
                let idx = row.len();
                row.push((label.clone(), w, None));
                idx
            });
            let default_index = default_button
                .filter(|&i| i < row.len())
                .or(cancel_idx)
                .unwrap_or(0);
            let size = size.unwrap_or_else(|| {
                let total: i32 = row.iter().map(|(_, w, _)| w).sum();
                let gaps = CONFIRM_BTN_GAP * (row.len() as i32 - 1);
                fit(painter, theme, &message, icon, total + gaps)
            });
            body = Box::new(ConfirmBody::new(icon, message, row, default_index, size));
            size
        };
        let mut on_cancel = on_cancel;
        self.modal.set_on_cancel(move |ctx| {
            if let Some(handler) = on_cancel.as_mut() {
                handler(ctx);
            }
        });
        let request = ModalRequest {
            on_accept,
            on_close,
            ..ModalRequest::new(title, body)
        };
        self.modal.open_request(ModalRequest {
            size: Some(Size::new(size.w.max(120), size.h.max(60))),
            ..request
        });
    }
}

impl Default for Dialog {
    fn default() -> Self {
        Self::new()
    }
}

// `Dialog` is a `Modal` with a fixed body, so every `Widget` method delegates
// straight through.
impl Widget for Dialog {
    fn bounds(&self) -> Rect {
        self.modal.bounds()
    }
    fn layout(&mut self, bounds: Rect) {
        self.modal.layout(bounds);
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.modal.paint(painter, theme);
    }
    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.modal.paint_overlay(painter, theme);
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.modal.event(event, ctx);
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.modal);
    }
    fn captures_pointer(&self) -> bool {
        self.modal.captures_pointer()
    }
    fn accepts_accelerators(&self) -> bool {
        self.modal.accepts_accelerators()
    }
    fn popup_request(&self) -> Option<PopupRequest> {
        self.modal.popup_request()
    }
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.modal.collect_popups(out);
    }
    fn wants_ticks(&self) -> bool {
        self.modal.wants_ticks()
    }
}

/// The message box's body: the icon, the message, and the OK button. Hosted
/// as a [`Modal`]'s content and laid out into the dialog's client rect, so all
/// positions are taken relative to that rect. The OK button is a real
/// [`Button`] — it owns the press-then-release behaviour for pointer and
/// keyboard, and its `on_click` simply asks the modal to dismiss.
struct MessageBody {
    icon: DialogIcon,
    message: Label,
    ok: Button,
    rect: Rect,
}

impl MessageBody {
    fn new(icon: DialogIcon, message: Label) -> Self {
        // Default-styled (1-px outer black border) so Enter is the obvious
        // confirm key; dismissing the modal is all OK needs to do.
        let ok = Button::new(Rect::new(0, 0, BUTTON_W, BUTTON_H), "OK")
            .with_default(true)
            .on_click(|_, ctx| ctx.request_dismiss());
        Self {
            icon,
            message,
            ok,
            rect: Rect::new(0, 0, 0, 0),
        }
    }

    /// The OK button, centered along the bottom of `rect`.
    fn button_rect(rect: Rect) -> Rect {
        let bx = rect.x + (rect.w - BUTTON_W) / 2;
        let by = rect.bottom() - BUTTON_H - PADDING;
        Rect::new(bx, by, BUTTON_W, BUTTON_H)
    }
}

impl Widget for MessageBody {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = bounds;
        self.message.layout(message_rect(bounds, self.icon));
        self.ok.set_rect(Self::button_rect(bounds));
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        draw_icon(painter, self.rect, self.icon);
        self.message.paint(painter, theme);
        self.ok.paint(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.ok.event(event, ctx);
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.message);
        f(&mut self.ok);
    }

    fn focusable(&self) -> bool {
        true
    }

    fn focus_first(&mut self) -> bool {
        self.ok.set_focused(true);
        true
    }

    fn captures_pointer(&self) -> bool {
        self.ok.captures_pointer()
    }
}

/// The body of a confirmation box: an icon, the message, and a button *row* —
/// the box's actions, then Cancel. Mirrors [`MessageBody`]'s icon/message
/// layout, but seats real [`Button`]s in a [`Container`] (which owns their
/// focus / Tab / press handling) instead of a lone OK. Cancel — the default,
/// and the initially-focused button — runs the cancel handler and dismisses,
/// so Enter or a stray Space backs out without confirming.
struct ConfirmBody {
    icon: DialogIcon,
    message: Label,
    rect: Rect,
    body: Container,
    /// Which of the container's children is the default / initially focused.
    default_index: usize,
}

impl ConfirmBody {
    /// `row` is the buttons left to right, each with the width measured for
    /// its label and what it runs — `None` for Cancel, which requests cancel.
    fn new(
        icon: DialogIcon,
        message: Label,
        row: Vec<(String, i32, Option<Handler>)>,
        default_index: usize,
        size: Size,
    ) -> Self {
        // A centered button row along the bottom.
        let total: i32 =
            row.iter().map(|(_, w, _)| w).sum::<i32>() + CONFIRM_BTN_GAP * (row.len() as i32 - 1);
        let mut x = (size.w - total) / 2;
        let y = size.h - BUTTON_H - PADDING;
        let mut body = Container::new(size.w, size.h);
        for (i, (label, w, handler)) in row.into_iter().enumerate() {
            let rect = Rect::new(x, y, w, BUTTON_H);
            x += w + CONFIRM_BTN_GAP;
            let button = match handler {
                Some(mut handler) => Button::new(rect, label).on_click(move |_, ctx| {
                    handler(ctx);
                    ctx.request_accept();
                }),
                None => Button::new(rect, label).on_click(|_, ctx| {
                    ctx.request_cancel();
                }),
            };
            let button = if i == default_index {
                button.with_default(true)
            } else {
                button
            };
            body.push(button);
        }

        Self {
            icon,
            message,
            rect: Rect::new(0, 0, 0, 0),
            body,
            default_index,
        }
    }
}

impl Widget for ConfirmBody {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = bounds;
        self.message.layout(message_rect(bounds, self.icon));
        self.body.layout(bounds);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        draw_icon(painter, self.rect, self.icon);
        self.message.paint(painter, theme);
        self.body.paint(painter, theme);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        self.body.event(event, ctx);
    }

    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        f(&mut self.message);
        f(&mut self.body);
    }

    fn focusable(&self) -> bool {
        self.body.focusable()
    }

    fn focus_first(&mut self) -> bool {
        // Open with the default button focused (Cancel by default, so Enter
        // and a stray Space back out safely unless the caller chose another).
        self.body.focus_child(self.default_index)
    }

    fn captures_pointer(&self) -> bool {
        self.body.captures_pointer()
    }
}

// The three message-box marks, baked from SVG at compile time. They render the
// same Win 3.1 alert glyphs the dialog used to draw by hand, but as crisp,
// DPI-independent vector art (and with no SVG machinery in the binary). The
// paths resolve relative to the crate root — see `include_svg!`.
const INFO_ICON: SvgImage = include_svg!("assets/dialog/info.svg");
const WARNING_ICON: SvgImage = include_svg!("assets/dialog/warning.svg");
const ERROR_ICON: SvgImage = include_svg!("assets/dialog/error.svg");

/// Draw a Win 3.1-style alert icon in the top-left corner of a body laid out
/// at `body`.
fn draw_icon(painter: &mut Painter, body: Rect, icon: DialogIcon) {
    let svg = match icon {
        DialogIcon::None => return,
        DialogIcon::Info => &INFO_ICON,
        DialogIcon::Warning => &WARNING_ICON,
        DialogIcon::Error => &ERROR_ICON,
    };
    let rect = Rect::new(body.x + PADDING, body.y + PADDING, ICON_SIZE, ICON_SIZE);
    svg.draw(painter, rect);
}
