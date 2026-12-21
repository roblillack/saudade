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

/// Gap between the message and the details under it.
const DETAILS_GAP: i32 = 10;

/// How big a box's message and details are, for a box `width` wide: the
/// height the message wraps to (0 for none), and the details' natural size.
struct Content {
    text_h: i32,
    details: Option<Size>,
}

impl Content {
    /// Their height together, the gap between them included.
    fn height(&self) -> i32 {
        match self.details {
            None => self.text_h,
            Some(d) if self.text_h == 0 => d.h,
            Some(d) => self.text_h + DETAILS_GAP + d.h,
        }
    }
}

/// The text's height when it is wrapped to the room a box `width` wide
/// leaves it — none, for an empty message.
fn text_height(
    painter: &Painter,
    theme: &Theme,
    message: &Label,
    icon: DialogIcon,
    width: i32,
) -> i32 {
    if message.text().is_empty() {
        0
    } else {
        message.text_height(painter, theme, width - message_x(icon) - PADDING)
    }
}

/// Size a box to its content: the classic width — or wider, if that is what it
/// takes to seat a button row `buttons_w` wide, or the details — and a height
/// that stacks the icon / wrapped message and details, a gap, and the buttons,
/// each framed by `PADDING`. Because the message is top-anchored and the
/// buttons bottom-anchored, fitting the content here is what keeps the two
/// from colliding.
fn fit(
    painter: &Painter,
    theme: &Theme,
    message: &Label,
    icon: DialogIcon,
    details: Option<Size>,
    buttons_w: i32,
) -> (Size, Content) {
    let details_w = details.map_or(0, |d| message_x(icon) + d.w + PADDING);
    let width = DEFAULT_WIDTH
        .max(PADDING + buttons_w + PADDING)
        .max(details_w);
    let content = Content {
        text_h: text_height(painter, theme, message, icon, width),
        details,
    };
    let icon_h = if icon == DialogIcon::None {
        0
    } else {
        ICON_SIZE
    };
    let height = PADDING + content.height().max(icon_h) + BUTTON_GAP + BUTTON_H + PADDING;
    (Size::new(width, height), content)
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
    /// A widget under the message, laid out across the room right of the
    /// icon.
    details: Option<Box<dyn Widget>>,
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
            details: None,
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

    pub(crate) fn set_details(&mut self, details: Box<dyn Widget>) {
        self.details = Some(details);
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
            mut details,
            size,
            on_accept,
            on_cancel,
            on_close,
        } = request;
        let message = Label::new(Rect::new(0, 0, 0, 0), message);
        // A message box has OK, which dismisses it; a box to choose in its
        // choices, then Cancel — the default unless the app picked another.
        let row: Vec<(String, i32, Action)> = if choice {
            let mut row: Vec<_> = buttons
                .into_iter()
                .map(|(label, handler)| {
                    let w = confirm_button_w(painter, theme, &label);
                    (label, w, Action::Accept(handler))
                })
                .collect();
            if let Some(label) = cancel_label {
                let w = confirm_button_w(painter, theme, &label);
                row.push((label, w, Action::Cancel));
            }
            row
        } else {
            vec![("OK".to_string(), BUTTON_W, Action::Dismiss)]
        };
        let default_index = default_button
            .filter(|&i| i < row.len())
            .or_else(|| row.iter().position(|(_, _, a)| matches!(a, Action::Cancel)))
            .unwrap_or(0);
        let buttons_w: i32 =
            row.iter().map(|(_, w, _)| w).sum::<i32>() + CONFIRM_BTN_GAP * (row.len() as i32 - 1);
        let details_size = details.as_mut().map(|d| {
            crate::widget::fit_tree(d.as_mut(), painter, theme);
            let b = d.bounds();
            Size::new(b.w, b.h)
        });
        let (size, content) = match size.or(self.size) {
            Some(size) => {
                let content = Content {
                    text_h: text_height(painter, theme, &message, icon, size.w),
                    details: details_size,
                };
                (size, content)
            }
            None => fit(painter, theme, &message, icon, details_size, buttons_w),
        };
        let body = MessageBody::new(icon, message, details, &content, row, default_index, size);
        let mut on_cancel = on_cancel;
        self.modal.set_on_cancel(move |ctx| {
            if let Some(handler) = on_cancel.as_mut() {
                handler(ctx);
            }
        });
        let request = ModalRequest {
            on_accept,
            on_close,
            ..ModalRequest::new(title, Box::new(body))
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
    fn takes_key(&self, key: crate::event::Key, modifiers: crate::event::Modifiers) -> bool {
        self.modal.takes_key(key, modifiers)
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

/// What a button of a box does as it is pressed.
enum Action {
    /// A message box's OK: it closes the box, dismissed.
    Dismiss,
    /// A choice: it runs its handler, and the box closes accepted.
    Accept(Handler),
    /// Cancel.
    Cancel,
}

/// The body of a box: the icon, the message, the details under it if there
/// are any, and a centered row of buttons — a message box's OK, or a box's
/// choices then Cancel. Hosted as a [`Modal`]'s content and laid out into the
/// dialog's client rect. The details and the buttons are real widgets in a
/// [`Container`], which owns their focus, Tab and presses; the box opens with
/// the default button focused (Cancel, on a box to choose in, so that Enter
/// or a stray Space backs out unless the app chose another).
struct MessageBody {
    icon: DialogIcon,
    message: Label,
    /// How tall the message is, when details sit under it; `None` gives the
    /// message all the room down to the buttons.
    message_h: Option<i32>,
    rect: Rect,
    body: Container,
    /// Which of the container's children is the default / initially focused.
    default_index: usize,
}

impl MessageBody {
    /// `row` is the buttons left to right, each with the width measured for
    /// its label and what it does; `content` how much room the message and
    /// details take in a box `size` big.
    fn new(
        icon: DialogIcon,
        message: Label,
        details: Option<Box<dyn Widget>>,
        content: &Content,
        row: Vec<(String, i32, Action)>,
        default_index: usize,
        size: Size,
    ) -> Self {
        let mut body = Container::new(size.w, size.h);
        let has_details = details.is_some();
        if let Some(mut details) = details {
            // Across the room right of the icon, under the message, down to
            // the gap above the buttons at most.
            let x = message_x(icon);
            let y = PADDING
                + if content.text_h == 0 {
                    0
                } else {
                    content.text_h + DETAILS_GAP
                };
            let bottom = size.h - PADDING - BUTTON_H - BUTTON_GAP;
            let h = content.details.map_or(0, |d| d.h).min(bottom - y).max(0);
            details.layout(Rect::new(x, y, size.w - PADDING - x, h));
            body.push_boxed(details);
        }
        let offset = usize::from(has_details);
        let total: i32 =
            row.iter().map(|(_, w, _)| w).sum::<i32>() + CONFIRM_BTN_GAP * (row.len() as i32 - 1);
        let mut x = (size.w - total) / 2;
        let y = size.h - BUTTON_H - PADDING;
        for (i, (label, w, action)) in row.into_iter().enumerate() {
            let rect = Rect::new(x, y, w, BUTTON_H);
            x += w + CONFIRM_BTN_GAP;
            let button = Button::new(rect, label).with_default(i == default_index);
            body.push(match action {
                Action::Dismiss => button.on_click(|_, ctx| ctx.request_dismiss()),
                Action::Accept(mut handler) => button.on_click(move |_, ctx| {
                    handler(ctx);
                    ctx.request_accept();
                }),
                Action::Cancel => button.on_click(|_, ctx| ctx.request_cancel()),
            });
        }
        Self {
            icon,
            message,
            message_h: has_details.then_some(content.text_h),
            rect: Rect::new(0, 0, 0, 0),
            body,
            default_index: default_index + offset,
        }
    }
}

impl Widget for MessageBody {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn layout(&mut self, bounds: Rect) {
        self.rect = bounds;
        let mut text = message_rect(bounds, self.icon);
        if let Some(h) = self.message_h {
            text.h = h;
        }
        self.message.layout(text);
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

    fn redraw_handle(&self) -> Option<&crate::redraw::Redraw> {
        self.body.redraw_handle()
    }

    fn focusable(&self) -> bool {
        self.body.focusable()
    }

    fn focus_first(&mut self) -> bool {
        self.body.focus_child(self.default_index)
    }

    fn focus_last(&mut self) -> bool {
        self.body.focus_last()
    }

    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        self.body.focus_next(dir, ctx)
    }

    fn focus_count(&self) -> usize {
        self.body.focus_count()
    }

    fn captures_pointer(&self) -> bool {
        self.body.captures_pointer()
    }

    fn accepts_accelerators(&self) -> bool {
        self.body.accepts_accelerators()
    }

    fn takes_key(&self, key: crate::event::Key, modifiers: crate::event::Modifiers) -> bool {
        self.body.takes_key(key, modifiers)
    }

    fn popup_request(&self) -> Option<PopupRequest> {
        self.body.popup_request()
    }

    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.body.collect_popups(out);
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
