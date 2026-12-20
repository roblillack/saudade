//! Message boxes and dialogs, opened from anywhere in the app.
//!
//! A handler opens one through its context — [`EventCtx::show_info`],
//! [`EventCtx::show_modal`] and their siblings. Code with no handler's context
//! — a model method reporting a failed save, the startup before the window
//! opens, a test — calls the functions here, which do the same:
//!
//! ```
//! # use saudade::*;
//! fn save(path: &std::path::Path, text: &str) {
//!     if let Err(e) = std::fs::write(path, text) {
//!         dialogs::show_error("Save", format!("The file couldn't be saved: {e}"));
//!     }
//! }
//! ```
//!
//! Whatever is asked for is opened among the dialogs the
//! [`App`](crate::App) keeps over its root widget — at the end of the event
//! being handled, or, asked for anywhere else, before the app next waits for
//! one — and [`MockBackend`](crate::mock::MockBackend) keeps over the tree it
//! is handed. Each is a window of its own, modal to the windows beneath it:
//!
//! * A dialog asked for while an event is handled in another dialog — by a
//!   button in it, a timer in it — is that dialog's own, as an overlay in its
//!   content would be: it opens over it, centered on it, and closes with it.
//!   Preferences that close take the Add… form they opened along, cancelling
//!   it. What the app's root, or code outside any event, asks for is the
//!   root's, and opens over everything open.
//! * Only the dialog on top takes input. Events that aren't input —
//!   [`Event::Tick`], the window coming to the front — reach the windows
//!   beneath, and the app's root, as well.
//! * A message or confirmation box asked for while another is on top waits
//!   its turn, and opens once that one is closed: boxes asked for one after
//!   another show in that order.
//! * Closing the app's window cancels the dialogs, top to bottom, before the
//!   root hears of it — see [`DialogHandle::on_cancel`].
//!
//! Each `show_*` hands back a [`DialogHandle`]: what to set the dialog's
//! handlers and size on, chained to the call, and what tells later whether it
//! is still open, or closes it.
//!
//! These are dialogs of the UI thread: what is asked for on another thread
//! goes to that thread's dialogs, which no app shows.
//!
//! [`Event::Tick`]: crate::Event::Tick

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::ops::Deref;
use std::path::Path;
use std::rc::Rc;

use crate::event::{CloseOutcome, EventCtx};
use crate::geometry::Size;
use crate::widget::Widget;
use crate::widget_ext::WidgetExt;
use crate::widgets::{
    Column, DialogFrame, DialogIcon, FileDialog, FocusLabel, MessageRequest, ModalRequest,
    TextInput,
};

thread_local! {
    /// What has been asked for and not yet taken by a stack: see
    /// [`take_queued`].
    static QUEUE: RefCell<VecDeque<Queued>> = const { RefCell::new(VecDeque::new()) };
    /// The dialog an event is being handled in, and the dialogs it is open
    /// over, root first: whose a dialog asked for now is — see
    /// [`with_opener`].
    static OPENER: RefCell<Vec<DialogHandle>> = const { RefCell::new(Vec::new()) };
    /// Whether a [`DialogHandle::close`] is waiting for a stack to act on it.
    static CLOSING: Cell<bool> = const { Cell::new(false) };
    /// Number of dialogs currently open in the active stack (mirrored so
    /// [`any_open`] works even while [`DialogHost`] holds a mutable borrow
    /// during event dispatch).
    static OPEN_COUNT: Cell<usize> = const { Cell::new(0) };
    /// Title of the topmost open dialog in the active stack.
    static TOP_TITLE: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// A message box or dialog asked for with one of the `show_*` functions here
/// or on [`EventCtx`]: what sets its handlers and size, and what says whether
/// it is still open.
///
/// The handlers and the size are the dialog's from when it opens — at the end
/// of the event being handled — so they are set chained to the call that
/// asked for it:
///
/// ```
/// # use saudade::*;
/// let quit = Button::fit("Quit").on_click(|_, cx| {
///     cx.show_confirm("Quit", "Quit without saving?", "Quit", |cx| cx.close())
///         .with_button("Save and Quit", |cx| { /* save */ cx.close() })
///         .on_cancel(|_| { /* stay */ });
/// });
/// ```
///
/// Keep a clone to ask later whether it is still open, or to close it from
/// outside — a "Working…" dialog that closes when the work is done.
#[derive(Clone)]
pub struct DialogHandle(Rc<HandleState>);

struct HandleState {
    phase: Cell<Phase>,
    /// What to open, until it opens.
    request: RefCell<Option<Request>>,
    /// [`DialogHandle::close`] was called on it while it was open.
    close_requested: Cell<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Phase {
    /// Asked for, and not yet open: queued, or waiting its turn.
    Waiting,
    Open,
    Closed,
}

/// A dialog asked for, and the dialogs that were handling the event it was
/// asked for in, root first: the one it belongs to is the last of them still
/// open. Empty for one the app's root, or code outside an event, asked for.
pub(crate) struct Queued {
    pub(crate) handle: DialogHandle,
    pub(crate) openers: Vec<DialogHandle>,
}

/// Run `f` as code of the dialog at the end of `path` — the dialogs from the
/// root down to it — so what it asks for is that dialog's own.
pub(crate) fn with_opener<R>(path: Vec<DialogHandle>, f: impl FnOnce() -> R) -> R {
    struct Restore(Vec<DialogHandle>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OPENER.set(std::mem::take(&mut self.0));
        }
    }
    let _restore = Restore(OPENER.replace(path));
    f()
}

type PromptValidator = Box<dyn FnMut(&str) -> Result<(), String>>;
type PromptValueAccept = Box<dyn FnMut(String) -> Result<(), String>>;
type DismissHandler = Box<dyn FnMut(&mut EventCtx)>;
type CloseHandler = Box<dyn FnMut(&mut EventCtx, CloseOutcome)>;

/// Configuration for a single-line text prompt opened with [`show_prompt`] or
/// [`show_prompt_parsed`].
pub(crate) struct PromptRequest {
    title: String,
    label: String,
    initial: String,
    ok_label: String,
    cancel_label: String,
    trim: bool,
    empty_error: Option<String>,
    validate: Option<PromptValidator>,
    accept_value: PromptValueAccept,
    on_accept: Option<DismissHandler>,
    size: Option<Size>,
    on_cancel: Option<DismissHandler>,
    on_close: Option<CloseHandler>,
    on_dismiss: Option<DismissHandler>,
}

impl PromptRequest {
    pub(crate) fn into_modal_request(self) -> ModalRequest {
        let input = TextInput::fit(28)
            .with_text(&self.initial)
            .with_select_all(true)
            .shared();

        let body = Column::new()
            .with_spacing(6)
            .add(FocusLabel::fit(&self.label))
            .add(input.clone());

        let trim = self.trim;
        let empty_error = self.empty_error;
        let mut validate = self.validate;
        let mut accept_value = self.accept_value;
        let input_read = input.clone();
        let frame = DialogFrame::builder(body)
            .with_ok_label(self.ok_label)
            .with_cancel_label(self.cancel_label)
            .on_submit(move |_| {
                let mut text = input_read.with(TextInput::text);
                if trim {
                    text = text.trim().to_string();
                }
                if let Some(msg) = &empty_error
                    && text.is_empty()
                {
                    return Err(msg.clone());
                }
                if let Some(check) = validate.as_mut() {
                    check(&text)?;
                }
                accept_value(text)
            })
            .build();

        ModalRequest {
            title: self.title,
            content: Box::new(frame),
            size: self.size,
            on_accept: self.on_accept,
            on_cancel: self.on_cancel,
            on_close: self.on_close,
            on_dismiss: self.on_dismiss,
        }
    }
}

/// What a [`DialogHandle`] opens.
pub(crate) enum Request {
    /// A message or confirmation box.
    Message(MessageRequest),
    /// A dialog of the app's own, a file dialog included.
    Modal(ModalRequest),
    /// A single-line text prompt, turned into a modal when opened.
    Prompt(PromptRequest),
}

impl Request {
    pub(crate) fn is_message(&self) -> bool {
        matches!(self, Request::Message(_))
    }

    fn title(&self) -> &str {
        match self {
            Request::Message(m) => m.title(),
            Request::Modal(m) => &m.title,
            Request::Prompt(p) => &p.title,
        }
    }
}

impl DialogHandle {
    fn queue(request: Request) -> Self {
        let handle = DialogHandle(Rc::new(HandleState {
            phase: Cell::new(Phase::Waiting),
            request: RefCell::new(Some(request)),
            close_requested: Cell::new(false),
        }));
        let openers = OPENER.with_borrow(Vec::clone);
        QUEUE.with_borrow_mut(|queue| {
            queue.push_back(Queued {
                handle: handle.clone(),
                openers,
            })
        });
        handle
    }

    /// Change the request, as long as it hasn't opened.
    fn configure(self, f: impl FnOnce(&mut Request)) -> Self {
        {
            let mut slot = self.0.request.borrow_mut();
            debug_assert!(
                slot.is_some(),
                "DialogHandle cannot be configured after the dialog has opened or closed (phase: {:?})",
                self.0.phase.get()
            );
            if let Some(request) = slot.as_mut() {
                f(request);
            }
        }
        self
    }

    /// Open the dialog `width × height` logical pixels big, whatever size its
    /// content or message would make it — for a dialog whose content fills
    /// whatever room it gets. Without it a dialog is as big as its content and
    /// a box as big as its message.
    pub fn with_size(self, width: i32, height: i32) -> Self {
        let size = Size::new(width, height);
        self.configure(|request| match request {
            Request::Message(m) => m.set_size(size),
            Request::Modal(m) => m.size = Some(size),
            Request::Prompt(p) => p.size = Some(size),
        })
    }

    /// Run `handler` when the dialog closes, however it closes: a button of a
    /// box, its content's [`request_dismiss`](EventCtx::request_dismiss),
    /// Escape, the window's close button — after
    /// [`on_cancel`](Self::on_cancel), when it was cancelled. Not when it is
    /// [closed](Self::close) from outside.
    pub fn on_dismiss(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.configure(|request| match request {
            Request::Message(m) => m.set_on_dismiss(Box::new(handler)),
            Request::Modal(m) => m.on_dismiss = Some(Box::new(handler)),
            Request::Prompt(p) => p.on_dismiss = Some(Box::new(handler)),
        })
    }

    /// Run `handler` when the dialog closes, telling it whether it was
    /// `Accepted`, `Cancelled`, or `Dismissed`, before
    /// [`on_dismiss`](Self::on_dismiss).
    pub fn on_close(self, handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static) -> Self {
        self.configure(|request| match request {
            Request::Message(m) => m.set_on_close(Box::new(handler)),
            Request::Modal(m) => m.on_close = Some(Box::new(handler)),
            Request::Prompt(p) => p.on_close = Some(Box::new(handler)),
        })
    }

    /// Run `handler` when the dialog is cancelled: closed with Escape or the
    /// window's close button, a confirmation box with its Cancel button (or
    /// Enter, which presses it), and every dialog when the app's window is
    /// closed. A dialog's content hears of it first, through its own
    /// [`on_cancel`](Widget::on_cancel) — where a dialog that previews its
    /// changes live takes them back.
    pub fn on_cancel(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.configure(|request| match request {
            Request::Message(m) => m.set_on_cancel(Box::new(handler)),
            Request::Modal(m) => m.on_cancel = Some(Box::new(handler)),
            Request::Prompt(p) => p.on_cancel = Some(Box::new(handler)),
        })
    }

    /// Whether the dialog is open — or asked for and about to open, or
    /// waiting its turn behind another box. `false` once it has closed.
    pub fn is_open(&self) -> bool {
        self.0.phase.get() != Phase::Closed
    }

    /// Close the dialog from outside, without running its handlers — as
    /// [`Modal::dismiss`](crate::Modal::dismiss) does — and the dialogs it
    /// opened along with it, without theirs. One that hasn't opened yet never
    /// does.
    pub fn close(&self) {
        match self.0.phase.get() {
            Phase::Waiting => {
                self.0.request.borrow_mut().take();
                self.0.phase.set(Phase::Closed);
            }
            Phase::Open => {
                self.0.close_requested.set(true);
                CLOSING.set(true);
            }
            Phase::Closed => {}
        }
    }

    /// The request, for the stack to open — `None` if it was closed first.
    pub(crate) fn take_request(&self) -> Option<Request> {
        self.0.request.borrow_mut().take()
    }

    pub(crate) fn is_message(&self) -> bool {
        self.0
            .request
            .borrow()
            .as_ref()
            .is_some_and(Request::is_message)
    }

    pub(crate) fn set_open(&self) {
        self.0.phase.set(Phase::Open);
    }

    pub(crate) fn set_closed(&self) {
        self.0.phase.set(Phase::Closed);
        self.0.request.borrow_mut().take();
    }

    pub(crate) fn close_requested(&self) -> bool {
        self.0.close_requested.get()
    }
}

/// Two handles are equal when they are handles of the same dialog.
impl PartialEq for DialogHandle {
    fn eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for DialogHandle {}

impl fmt::Debug for DialogHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DialogHandle")
            .field("phase", &self.0.phase.get())
            .finish_non_exhaustive()
    }
}

/// Handle returned by [`show_confirm`] and [`EventCtx::show_confirm`].
///
/// Derefs to [`DialogHandle`] for [`is_open`](DialogHandle::is_open) and
/// [`close`](DialogHandle::close), and adds [`with_button`](Self::with_button)
/// so extra actions can only be attached to confirmation boxes.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ConfirmHandle(DialogHandle);

impl ConfirmHandle {
    /// See [`DialogHandle::with_size`].
    pub fn with_size(self, width: i32, height: i32) -> Self {
        Self(self.0.with_size(width, height))
    }

    /// See [`DialogHandle::on_dismiss`].
    pub fn on_dismiss(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        Self(self.0.on_dismiss(handler))
    }

    /// See [`DialogHandle::on_cancel`].
    pub fn on_cancel(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        Self(self.0.on_cancel(handler))
    }

    /// See [`DialogHandle::on_close`].
    pub fn on_close(self, handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static) -> Self {
        Self(self.0.on_close(handler))
    }

    /// Another button for the confirmation box, `label`ed and running `handler`
    /// before the box closes, placed after the ones before it and before
    /// Cancel: "Save", "Don't Save", "Cancel".
    pub fn with_button(
        self,
        label: impl Into<String>,
        handler: impl FnMut(&mut EventCtx) + 'static,
    ) -> Self {
        let label = label.into();
        Self(self.0.configure(|request| {
            if let Request::Message(m) = request {
                m.add_button(label, Box::new(handler));
            }
        }))
    }

    /// Change the label of the trailing cancel button (default `"Cancel"`),
    /// e.g. `"No"` or `"Keep Editing"`.
    pub fn with_cancel_label(self, label: impl Into<String>) -> Self {
        let label = label.into();
        Self(self.0.configure(|request| {
            if let Request::Message(m) = request {
                m.set_cancel_label(Some(label));
            }
        }))
    }

    /// Omit the trailing cancel button. Escape and the window's close button
    /// still cancel the box.
    pub fn without_cancel(self) -> Self {
        Self(self.0.configure(|request| {
            if let Request::Message(m) = request {
                m.set_cancel_label(None);
            }
        }))
    }

    /// Override the icon shown beside the confirmation message (defaults to
    /// [`DialogIcon::Warning`]). Use [`DialogIcon::Info`] or
    /// [`DialogIcon::None`] for non-destructive action boxes.
    pub fn with_icon(self, icon: DialogIcon) -> Self {
        Self(self.0.configure(|request| {
            if let Request::Message(m) = request {
                m.set_icon(icon);
            }
        }))
    }

    /// Choose which button (0-indexed, left to right) is the default and
    /// starts focused. Defaults to the trailing cancel button.
    pub fn with_default_button(self, index: usize) -> Self {
        Self(self.0.configure(|request| {
            if let Request::Message(m) = request {
                m.set_default_button(index);
            }
        }))
    }
}

impl Deref for ConfirmHandle {
    type Target = DialogHandle;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<ConfirmHandle> for DialogHandle {
    fn from(handle: ConfirmHandle) -> Self {
        handle.0
    }
}

/// Handle returned by [`show_modal`], [`show_dialog`], [`EventCtx::show_modal`],
/// and [`EventCtx::show_dialog`].
///
/// Derefs to [`DialogHandle`] for [`is_open`](DialogHandle::is_open) and
/// [`close`](DialogHandle::close), and adds [`on_accept`](Self::on_accept) so
/// accept handlers (with their typed result `T`, defaulting to `()`) are only
/// offered on modal dialogs.
pub struct ModalHandle<T = ()> {
    handle: DialogHandle,
    result: Rc<RefCell<Option<T>>>,
}

impl<T> Clone for ModalHandle<T> {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            result: self.result.clone(),
        }
    }
}

impl<T> PartialEq for ModalHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

impl<T> Eq for ModalHandle<T> {}

impl<T> fmt::Debug for ModalHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("ModalHandle").field(&self.handle).finish()
    }
}

impl<T: 'static> ModalHandle<T> {
    /// See [`DialogHandle::with_size`].
    pub fn with_size(self, width: i32, height: i32) -> Self {
        Self {
            handle: self.handle.with_size(width, height),
            result: self.result,
        }
    }

    /// Run `handler` with the accepted value `T` when the modal is accepted via
    /// [`EventCtx::request_accept`], before [`on_dismiss`](Self::on_dismiss).
    pub fn on_accept(self, mut handler: impl FnMut(&mut EventCtx, T) + 'static) -> Self {
        let result = self.result.clone();
        let handle = self.handle.configure(|request| {
            if let Request::Modal(m) = request {
                m.on_accept = Some(Box::new(move |ctx| {
                    if let Some(value) = result.borrow_mut().take() {
                        handler(ctx, value);
                    }
                }));
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// See [`DialogHandle::on_cancel`].
    pub fn on_cancel(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        Self {
            handle: self.handle.on_cancel(handler),
            result: self.result,
        }
    }

    /// See [`DialogHandle::on_close`].
    pub fn on_close(self, handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static) -> Self {
        Self {
            handle: self.handle.on_close(handler),
            result: self.result,
        }
    }

    /// See [`DialogHandle::on_dismiss`].
    pub fn on_dismiss(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        Self {
            handle: self.handle.on_dismiss(handler),
            result: self.result,
        }
    }
}

impl<T> Deref for ModalHandle<T> {
    type Target = DialogHandle;

    fn deref(&self) -> &Self::Target {
        &self.handle
    }
}

impl<T> From<ModalHandle<T>> for DialogHandle {
    fn from(handle: ModalHandle<T>) -> Self {
        handle.handle
    }
}

/// Handle returned by [`show_prompt`], [`show_prompt_parsed`],
/// [`EventCtx::show_prompt`], and [`EventCtx::show_prompt_parsed`].
///
/// Derefs to [`DialogHandle`] for [`is_open`](DialogHandle::is_open) and
/// [`close`](DialogHandle::close), and adds inline validation, trimming,
/// typed acceptance, and button-label options for single-line text prompts.
pub struct PromptHandle<T = String> {
    handle: DialogHandle,
    result: Rc<RefCell<Option<T>>>,
}

impl<T> Clone for PromptHandle<T> {
    fn clone(&self) -> Self {
        Self {
            handle: self.handle.clone(),
            result: self.result.clone(),
        }
    }
}

impl<T> PartialEq for PromptHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.handle == other.handle
    }
}

impl<T> Eq for PromptHandle<T> {}

impl<T> fmt::Debug for PromptHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("PromptHandle").field(&self.handle).finish()
    }
}

impl<T: 'static> PromptHandle<T> {
    /// Trim leading and trailing whitespace from the entered text before
    /// validation, parsing, and delivery.
    pub fn trimmed(self) -> Self {
        let handle = self.handle.configure(|request| {
            if let Request::Prompt(p) = request {
                p.trim = true;
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// Trim the entered text and reject empty input with `message` shown inline.
    pub fn non_empty(self, message: impl Into<String>) -> Self {
        let message = message.into();
        let handle = self.handle.configure(|request| {
            if let Request::Prompt(p) = request {
                p.trim = true;
                p.empty_error = Some(message);
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// Validate the entered text when OK is pressed. Returning `Err(msg)` shows
    /// `msg` inline and keeps the prompt open; returning `Ok(())` proceeds to
    /// parsing / acceptance.
    pub fn validate(self, validator: impl FnMut(&str) -> Result<(), String> + 'static) -> Self {
        let handle = self.handle.configure(|request| {
            if let Request::Prompt(p) = request {
                p.validate = Some(Box::new(validator));
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// Run `handler` with the accepted value `T` when OK succeeds — used with
    /// [`show_prompt_parsed`] (or to replace `show_prompt`'s accept handler).
    pub fn on_accept(self, mut handler: impl FnMut(&mut EventCtx, T) + 'static) -> Self {
        let result = self.result.clone();
        let handle = self.handle.configure(|request| {
            if let Request::Prompt(p) = request {
                p.on_accept = Some(Box::new(move |ctx| {
                    if let Some(value) = result.borrow_mut().take() {
                        handler(ctx, value);
                    }
                }));
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// Set the primary button's label (default `"OK"`), e.g. `"Rename"`.
    pub fn with_ok_label(self, label: impl Into<String>) -> Self {
        let label = label.into();
        let handle = self.handle.configure(|request| {
            if let Request::Prompt(p) = request {
                p.ok_label = label;
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// Set the cancel button's label (default `"Cancel"`).
    pub fn with_cancel_label(self, label: impl Into<String>) -> Self {
        let label = label.into();
        let handle = self.handle.configure(|request| {
            if let Request::Prompt(p) = request {
                p.cancel_label = label;
            }
        });
        Self {
            handle,
            result: self.result,
        }
    }

    /// See [`DialogHandle::with_size`].
    pub fn with_size(self, width: i32, height: i32) -> Self {
        Self {
            handle: self.handle.with_size(width, height),
            result: self.result,
        }
    }

    /// See [`DialogHandle::on_cancel`].
    pub fn on_cancel(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        Self {
            handle: self.handle.on_cancel(handler),
            result: self.result,
        }
    }

    /// See [`DialogHandle::on_close`].
    pub fn on_close(self, handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static) -> Self {
        Self {
            handle: self.handle.on_close(handler),
            result: self.result,
        }
    }

    /// See [`DialogHandle::on_dismiss`].
    pub fn on_dismiss(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
        Self {
            handle: self.handle.on_dismiss(handler),
            result: self.result,
        }
    }
}

impl<T> Deref for PromptHandle<T> {
    type Target = DialogHandle;

    fn deref(&self) -> &Self::Target {
        &self.handle
    }
}

impl<T> From<PromptHandle<T>> for DialogHandle {
    fn from(handle: PromptHandle<T>) -> Self {
        handle.handle
    }
}

/// What has been asked for since the last call, in order, and whether a
/// dialog is to be closed from outside: for the stack to act on.
pub(crate) fn take_queued() -> (Vec<Queued>, bool) {
    let queued = QUEUE.with_borrow_mut(|queue| queue.drain(..).collect());
    (queued, CLOSING.replace(false))
}

/// Drop any dialogs queued on this thread and clear pending close flags so
/// leftover state from an earlier test cannot leak into a new
/// [`MockBackend`](crate::mock::MockBackend).
pub(crate) fn clear_queued() {
    let queued: Vec<Queued> = QUEUE.with_borrow_mut(|queue| queue.drain(..).collect());
    for q in queued {
        q.handle.set_closed();
    }
    CLOSING.set(false);
    OPEN_COUNT.set(0);
    TOP_TITLE.set(None);
}

/// Update the mirrored state of the active dialog stack so [`any_open`] and
/// [`top_title`] can be called safely from inside event handlers.
pub(crate) fn set_open_state(count: usize, top_title: Option<String>) {
    OPEN_COUNT.set(count);
    TOP_TITLE.set(top_title);
}

/// Whether any dialog is currently open on this thread — or queued and about
/// to open at the end of the current event.
pub fn any_open() -> bool {
    OPEN_COUNT.get() > 0 || QUEUE.with_borrow(|q| q.iter().any(|entry| entry.handle.is_open()))
}

/// Title of the dialog on top of this thread's stack, if any — falling back to
/// the first queued dialog waiting to open when the stack is currently empty.
pub fn top_title() -> Option<String> {
    if let Some(title) = TOP_TITLE.with_borrow(Clone::clone) {
        return Some(title);
    }
    QUEUE.with_borrow(|q| {
        q.iter().find_map(|entry| {
            entry
                .handle
                .0
                .request
                .borrow()
                .as_ref()
                .map(|req| req.title().to_string())
        })
    })
}

/// Show a message box with an info icon, `message` and an OK button. See
/// [`EventCtx::show_info`].
pub fn show_info(title: impl Into<String>, message: impl Into<String>) -> DialogHandle {
    show_message(title, message, DialogIcon::Info)
}

/// [`show_info`] with a warning icon.
pub fn show_warning(title: impl Into<String>, message: impl Into<String>) -> DialogHandle {
    show_message(title, message, DialogIcon::Warning)
}

/// [`show_info`] with an error icon.
pub fn show_error(title: impl Into<String>, message: impl Into<String>) -> DialogHandle {
    show_message(title, message, DialogIcon::Error)
}

/// [`show_info`] with the icon `icon` — or none, with [`DialogIcon::None`].
pub fn show_message(
    title: impl Into<String>,
    message: impl Into<String>,
    icon: DialogIcon,
) -> DialogHandle {
    DialogHandle::queue(Request::Message(MessageRequest::message(
        title, message, icon,
    )))
}

/// Ask before doing something consequential. See [`EventCtx::show_confirm`].
pub fn show_confirm(
    title: impl Into<String>,
    message: impl Into<String>,
    affirm: impl Into<String>,
    on_confirm: impl FnMut(&mut EventCtx) + 'static,
) -> ConfirmHandle {
    let request = MessageRequest::confirm(title, message, affirm, on_confirm);
    ConfirmHandle(DialogHandle::queue(Request::Message(request)))
}

/// Open a dialog of the app's own: `content` in a window titled `title`. See
/// [`EventCtx::show_modal`].
pub fn show_modal(title: impl Into<String>, content: impl Widget + 'static) -> ModalHandle {
    let request = ModalRequest::new(title.into(), Box::new(content));
    ModalHandle {
        handle: DialogHandle::queue(Request::Modal(request)),
        result: Rc::new(RefCell::new(Some(()))),
    }
}

/// A modal body that produces a typed value `T` when accepted — implemented by
/// [`DialogFrame<T>`], [`Shared<DialogFrame<T>>`](crate::Shared),
/// [`Driven`](crate::Driven) wrapping one, and [`DrivenDialog`](crate::DrivenDialog).
pub trait DialogContent<T>: Widget + Sized + 'static {
    fn result_slot(&self) -> Rc<RefCell<Option<T>>>;
}

impl<T: 'static> DialogContent<T> for DialogFrame<T> {
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        DialogFrame::result_slot(self)
    }
}

impl<T: 'static> DialogContent<T> for crate::Shared<DialogFrame<T>> {
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.with(DialogFrame::result_slot)
    }
}

/// Open a [`DialogFrame`] (or a [`Driven`](crate::Driven) /
/// [`DrivenDialog`](crate::DrivenDialog) wrapping one) in a modal window titled
/// `title`, returning a [`ModalHandle<T>`] whose
/// [`on_accept`](ModalHandle::on_accept) receives the typed value `T`.
/// See [`EventCtx::show_dialog`].
pub fn show_dialog<T: 'static>(
    title: impl Into<String>,
    dialog: impl DialogContent<T>,
) -> ModalHandle<T> {
    let result = dialog.result_slot();
    let request = ModalRequest::new(title.into(), Box::new(dialog));
    ModalHandle {
        handle: DialogHandle::queue(Request::Modal(request)),
        result,
    }
}

/// Open a single-line text prompt titled `title` with a mnemonic-capable
/// `label` (e.g. `"&Name:"`) and pre-selected `initial` text; `on_ok` runs
/// with the entered string when accepted. Chain [`PromptHandle::non_empty`],
/// [`PromptHandle::trimmed`], or [`PromptHandle::validate`] for inline
/// validation. See [`EventCtx::show_prompt`].
pub fn show_prompt(
    title: impl Into<String>,
    label: impl Into<String>,
    initial: impl Into<String>,
    on_ok: impl FnMut(&mut EventCtx, String) + 'static,
) -> PromptHandle {
    show_prompt_parsed(title, label, initial, |s| Ok(s.to_string())).on_accept(on_ok)
}

/// Open a single-line text prompt whose `parse` closure validates and converts
/// the entered text into `T` in one pass, delivering `T` to
/// [`PromptHandle::on_accept`]. Returning `Err(msg)` from `parse` displays
/// `msg` inline and keeps the prompt open. See [`EventCtx::show_prompt_parsed`].
pub fn show_prompt_parsed<T: 'static>(
    title: impl Into<String>,
    label: impl Into<String>,
    initial: impl Into<String>,
    mut parse: impl FnMut(&str) -> Result<T, String> + 'static,
) -> PromptHandle<T> {
    let result: Rc<RefCell<Option<T>>> = Rc::new(RefCell::new(None));
    let slot = result.clone();
    let request = PromptRequest {
        title: title.into(),
        label: label.into(),
        initial: initial.into(),
        ok_label: "OK".to_string(),
        cancel_label: "Cancel".to_string(),
        trim: false,
        empty_error: None,
        validate: None,
        accept_value: Box::new(move |text| {
            let value = parse(&text)?;
            *slot.borrow_mut() = Some(value);
            Ok(())
        }),
        on_accept: None,
        size: None,
        on_cancel: None,
        on_close: None,
        on_dismiss: None,
    };
    PromptHandle {
        handle: DialogHandle::queue(Request::Prompt(request)),
        result,
    }
}

/// Ask for a file to open, in a file dialog with `dialog`'s filters and
/// starting directory. See [`EventCtx::show_open`].
pub fn show_open(
    dialog: FileDialog,
    on_open: impl FnMut(&mut EventCtx, &Path) + 'static,
) -> DialogHandle {
    DialogHandle::queue(Request::Modal(dialog.open_request(Box::new(on_open))))
}

/// Ask where to save a file, in a file dialog with `dialog`'s filters and
/// starting directory, `suggested_name` filled in. See
/// [`EventCtx::show_save`].
pub fn show_save(
    dialog: FileDialog,
    suggested_name: impl Into<String>,
    on_save: impl FnMut(&mut EventCtx, &Path) + 'static,
) -> DialogHandle {
    let request = dialog.save_request(suggested_name.into(), Box::new(on_save));
    DialogHandle::queue(Request::Modal(request))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn with_opener_restores_previous_opener_on_panic() {
        // Clear any leftover queued dialogs before testing this thread.
        let _ = take_queued();
        let outer = show_info("Outer", "Body");
        let _ = take_queued();

        let panicked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            with_opener(vec![outer], || panic!("boom"));
        }));
        assert!(panicked.is_err());

        let _ = show_info("After", "Body");
        let (queued, _) = take_queued();
        assert_eq!(queued.len(), 1);
        assert!(
            queued[0].openers.is_empty(),
            "panic inside with_opener must not leave OPENER set"
        );
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "DialogHandle cannot be configured")]
    fn configuring_handle_after_opening_panics_in_debug() {
        let _ = take_queued();
        let handle = show_info("Info", "Body");
        let _ = handle.take_request();
        handle.set_open();
        let _ = handle.with_size(300, 120);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "DialogHandle cannot be configured")]
    fn configuring_handle_after_closing_panics_in_debug() {
        let _ = take_queued();
        let handle = show_info("Info", "Body");
        handle.close();
        let _ = handle.on_dismiss(|_| {});
    }
}
