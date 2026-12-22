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
//! These are dialogs of the UI thread: asking for one on another thread while
//! the app runs is a mistake that debug builds panic on.
//!
//! [`Event::Tick`]: crate::Event::Tick

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::fmt;
use std::ops::Deref;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use crate::Revision;
use crate::event::{CloseOutcome, EventCtx};
use crate::geometry::Size;
use crate::widget::Widget;
use crate::widget_ext::WidgetExt;
use crate::widgets::{
    Column, DialogFrame, DialogFrameBuilder, DialogIcon, FileDialog, FocusLabel, MessageRequest,
    ModalRequest, TextInput,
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
    /// Touched as what [`any_open`] and [`top_title`] say may have changed.
    static OPEN_CHANGED: Revision = Revision::new();
    /// Whether an [`App`](crate::App) runs on this thread.
    static UI_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Whether an [`App`](crate::App) runs on any thread: asking for a dialog on
/// another thread than its own is then a mistake.
static APP_RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Note that the app runs on this thread, the one its dialogs are for.
pub(crate) fn mark_ui_thread() {
    UI_THREAD.set(true);
    APP_RUNNING.store(true, std::sync::atomic::Ordering::Relaxed);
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
///         .with_cancel_label("Keep Editing")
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
    /// How it closed, noted by its window as it closes — `None` until then,
    /// and for one closed from outside, without its handlers.
    outcome: Rc<Cell<Option<CloseOutcome>>>,
    /// The tasks awaiting it, woken as it closes.
    waiting: RefCell<Vec<std::task::Waker>>,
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
        let frame = DialogFrame::submit(body, move |_| {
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
        .with_ok_label(self.ok_label)
        .with_cancel_label(self.cancel_label)
        .build();

        ModalRequest {
            title: self.title,
            content: Box::new(frame),
            size: self.size,
            on_accept: self.on_accept,
            on_cancel: self.on_cancel,
            on_close: self.on_close,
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
    fn set_on_accept(&mut self, handler: Box<dyn FnMut(&mut EventCtx)>) {
        match self {
            Request::Message(m) => m.set_on_accept(handler),
            Request::Modal(m) => m.on_accept = Some(handler),
            Request::Prompt(p) => p.on_accept = Some(handler),
        }
    }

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
        debug_assert!(
            UI_THREAD.get() || !APP_RUNNING.load(std::sync::atomic::Ordering::Relaxed),
            "a dialog was asked for on another thread than the app's: no window \
             would ever show it. Hand the work's result to the UI thread (see \
             `Waker`), and open the dialog there."
        );
        let handle = DialogHandle(Rc::new(HandleState {
            phase: Cell::new(Phase::Waiting),
            request: RefCell::new(Some(request)),
            close_requested: Cell::new(false),
            outcome: Rc::new(Cell::new(None)),
            waiting: RefCell::new(Vec::new()),
        }));
        let openers = OPENER.with_borrow(Vec::clone);
        QUEUE.with_borrow_mut(|queue| {
            queue.push_back(Queued {
                handle: handle.clone(),
                openers,
            })
        });
        OPEN_CHANGED.with(Revision::touch);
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

    /// Show `details` under a message box's message: any widget — a
    /// [`Form`](crate::Form) of labels and values, a list, a link — laid out
    /// across the room right of the icon, the box growing to fit it. Its
    /// controls take the focus with Tab, as the buttons do. For the boxes of
    /// [`show_info`] and its siblings; [`ChoiceHandle::with_details`] for those
    /// of [`show_choice`] and [`show_confirm`].
    ///
    /// ```
    /// # use saudade::*;
    /// let about = Button::fit("&Contact…").on_click(|_, cx| {
    ///     let card = Form::new()
    ///         .row_natural("Phone:", Label::fit("+49 30 1234567"))
    ///         .row_natural("E-mail:", Label::fit("ada@example.com"));
    ///     cx.show_info("Address", "Ada Lovelace").with_details(card);
    /// });
    /// # let _ = about;
    /// ```
    pub fn with_details(self, details: impl Widget + 'static) -> Self {
        self.configure(|request| {
            if let Request::Message(m) = request {
                m.set_details(Box::new(details));
            }
        })
    }

    /// Run `handler` when the dialog closes, however it closes — telling it
    /// whether it was `Accepted`, `Cancelled`, or `Dismissed` (a message box's
    /// OK, a [`DialogFrame::close`]'s Close) — after `on_accept` or
    /// `on_cancel`. Not when it is [closed](Self::close) from outside.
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
            Phase::Waiting => self.set_closed(),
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

    /// Where the dialog's window notes how it closed.
    pub(crate) fn outcome_slot(&self) -> Rc<Cell<Option<CloseOutcome>>> {
        self.0.outcome.clone()
    }

    pub(crate) fn set_closed(&self) {
        self.0.phase.set(Phase::Closed);
        for waker in self.0.waiting.take() {
            waker.wake();
        }
        self.0.request.borrow_mut().take();
    }

    pub(crate) fn close_requested(&self) -> bool {
        self.0.close_requested.get()
    }
}

/// Two handles are equal when they are handles of the same dialog.
/// Await a dialog: how it closed — see [`crate::tasks`]. One closed from
/// outside, with [`DialogHandle::close`], counts as dismissed.
impl std::future::IntoFuture for DialogHandle {
    type Output = CloseOutcome;
    type IntoFuture = DialogFuture<CloseOutcome>;

    fn into_future(self) -> DialogFuture<CloseOutcome> {
        DialogFuture {
            handle: self,
            take: Box::new(|outcome| outcome.unwrap_or(CloseOutcome::Dismissed)),
        }
    }
}

/// What awaiting a dialog handle is: it resolves as the dialog closes. See
/// [`crate::tasks`].
#[must_use = "a future does nothing unless awaited"]
pub struct DialogFuture<O> {
    handle: DialogHandle,
    /// What it resolves to, made of how the dialog closed.
    take: Box<dyn FnMut(Option<CloseOutcome>) -> O>,
}

impl<O> std::future::Future for DialogFuture<O> {
    type Output = O;

    fn poll(self: std::pin::Pin<&mut Self>, cx: &mut std::task::Context<'_>) -> std::task::Poll<O> {
        let this = self.get_mut();
        let state = &this.handle.0;
        if state.phase.get() == Phase::Closed {
            std::task::Poll::Ready((this.take)(state.outcome.get()))
        } else {
            state.waiting.borrow_mut().push(cx.waker().clone());
            std::task::Poll::Pending
        }
    }
}

impl<O> fmt::Debug for DialogFuture<O> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("DialogFuture").field(&self.handle).finish()
    }
}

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

/// A [`DialogHandle`] for a dialog that produces a `T` when it is accepted:
/// the type, and what every one of them has.
macro_rules! typed_handle {
    ($(#[$meta:meta])* $name:ident<$t:ident $(= $default:ty)?>) => {
        $(#[$meta])*
        pub struct $name<$t $(= $default)?> {
            handle: DialogHandle,
            result: Rc<RefCell<Option<$t>>>,
        }

        impl<$t> Clone for $name<$t> {
            fn clone(&self) -> Self {
                Self {
                    handle: self.handle.clone(),
                    result: self.result.clone(),
                }
            }
        }

        impl<$t> PartialEq for $name<$t> {
            fn eq(&self, other: &Self) -> bool {
                self.handle == other.handle
            }
        }

        impl<$t> Eq for $name<$t> {}

        impl<$t> fmt::Debug for $name<$t> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_tuple(stringify!($name)).field(&self.handle).finish()
            }
        }

        impl<$t> Deref for $name<$t> {
            type Target = DialogHandle;

            fn deref(&self) -> &DialogHandle {
                &self.handle
            }
        }

        impl<$t> From<$name<$t>> for DialogHandle {
            fn from(handle: $name<$t>) -> Self {
                handle.handle
            }
        }

        /// Await the dialog: `Some` of what it produced when it was
        /// accepted, `None` when it closed otherwise. See [`crate::tasks`].
        /// An [`on_accept`](Self::on_accept) handler takes the value first.
        impl<$t: 'static> std::future::IntoFuture for $name<$t> {
            type Output = Option<$t>;
            type IntoFuture = DialogFuture<Option<$t>>;

            fn into_future(self) -> DialogFuture<Option<$t>> {
                let result = self.result;
                DialogFuture {
                    handle: self.handle,
                    take: Box::new(move |outcome| match outcome {
                        Some(CloseOutcome::Accepted) => result.borrow_mut().take(),
                        _ => None,
                    }),
                }
            }
        }

        impl<$t: 'static> $name<$t> {
            fn configure(self, f: impl FnOnce(&mut Request)) -> Self {
                Self {
                    handle: self.handle.configure(f),
                    result: self.result,
                }
            }

            /// Run `handler` with what the dialog produced when it is
            /// accepted, before [`on_close`](Self::on_close).
            pub fn on_accept(self, mut handler: impl FnMut(&mut EventCtx, $t) + 'static) -> Self {
                let result = self.result.clone();
                self.configure(move |request| {
                    request.set_on_accept(Box::new(move |ctx| {
                        if let Some(value) = result.borrow_mut().take() {
                            handler(ctx, value);
                        }
                    }))
                })
            }

            /// See [`DialogHandle::on_cancel`].
            pub fn on_cancel(self, handler: impl FnMut(&mut EventCtx) + 'static) -> Self {
                Self {
                    handle: self.handle.on_cancel(handler),
                    result: self.result,
                }
            }

            /// See [`DialogHandle::on_close`].
            pub fn on_close(
                self,
                handler: impl FnMut(&mut EventCtx, CloseOutcome) + 'static,
            ) -> Self {
                Self {
                    handle: self.handle.on_close(handler),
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
        }
    };
}

typed_handle! {
    /// A box asking the user to choose, from [`show_choice`] and
    /// [`EventCtx::show_choice`]: a button for each choice, then Cancel.
    /// [`on_accept`](Self::on_accept) hears which was chosen.
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Copy)]
    /// enum Choice { Save, Discard }
    ///
    /// let quit = Button::fit("&Quit").on_click(|_, cx| {
    ///     cx.show_choice("Quit", "Save the changes before quitting?")
    ///         .with_choice(Choice::Save, "&Save")
    ///         .with_choice(Choice::Discard, "Do&n't Save")
    ///         .with_default_button(0)
    ///         .on_accept(|cx, choice| match choice {
    ///             Choice::Save => { /* save, then */ cx.close() }
    ///             Choice::Discard => cx.close(),
    ///         });
    /// });
    /// ```
    ChoiceHandle<C>
}

/// A confirmation box, from [`show_confirm`] and [`EventCtx::show_confirm`]:
/// a box with one choice, and Cancel.
pub type ConfirmHandle = ChoiceHandle<()>;

typed_handle! {
    /// A dialog of the app's own, from [`show_modal`] and [`show_dialog`] and
    /// their [`EventCtx`] twins: [`on_accept`](Self::on_accept) hears what a
    /// [`DialogFrame<T>`] produced as it was accepted.
    ModalHandle<T = ()>
}

typed_handle! {
    /// A text prompt, from [`show_prompt`] and [`show_prompt_parsed`] and their
    /// [`EventCtx`] twins: how to check the text, and what to do with it.
    PromptHandle<T = String>
}

impl<C: 'static> ChoiceHandle<C> {
    /// A button for `choice`, labeled `label` (`&` marks its mnemonic), after
    /// the ones before it and before Cancel.
    pub fn with_choice(self, choice: C, label: impl Into<String>) -> Self {
        let label = label.into();
        let result = self.result.clone();
        let mut choice = Some(choice);
        self.configure(move |request| {
            if let Request::Message(m) = request {
                m.add_button(
                    label,
                    Box::new(move |_| {
                        if let Some(choice) = choice.take() {
                            *result.borrow_mut() = Some(choice);
                        }
                    }),
                );
            }
        })
    }

    /// The label of the last button, which cancels (`"Cancel"`): `"No"`, or
    /// `"Keep Editing"`.
    pub fn with_cancel_label(self, label: impl Into<String>) -> Self {
        let label = label.into();
        self.configure(|request| {
            if let Request::Message(m) = request {
                m.set_cancel_label(Some(label));
            }
        })
    }

    /// No Cancel button. Escape and the window's close button still cancel.
    pub fn without_cancel(self) -> Self {
        self.configure(|request| {
            if let Request::Message(m) = request {
                m.set_cancel_label(None);
            }
        })
    }

    /// Show `details` under the message — see
    /// [`DialogHandle::with_details`].
    pub fn with_details(self, details: impl Widget + 'static) -> Self {
        self.configure(|request| {
            if let Request::Message(m) = request {
                m.set_details(Box::new(details));
            }
        })
    }

    /// The icon beside the message: [`DialogIcon::Warning`] unless this
    /// changes it.
    pub fn with_icon(self, icon: DialogIcon) -> Self {
        self.configure(|request| {
            if let Request::Message(m) = request {
                m.set_icon(icon);
            }
        })
    }

    /// Which button, counting from 0 at the left, is the default — focused,
    /// and pressed by Enter. Cancel, unless this says otherwise, so a stray
    /// Enter does nothing.
    pub fn with_default_button(self, index: usize) -> Self {
        self.configure(|request| {
            if let Request::Message(m) = request {
                m.set_default_button(index);
            }
        })
    }
}

impl<T: 'static> PromptHandle<T> {
    /// Trim leading and trailing whitespace from the entered text before
    /// validation, parsing, and delivery.
    pub fn trimmed(self) -> Self {
        self.configure(|request| {
            if let Request::Prompt(p) = request {
                p.trim = true;
            }
        })
    }

    /// Trim the entered text and reject empty input with `message` shown inline.
    pub fn non_empty(self, message: impl Into<String>) -> Self {
        let message = message.into();
        self.configure(|request| {
            if let Request::Prompt(p) = request {
                p.trim = true;
                p.empty_error = Some(message);
            }
        })
    }

    /// Validate the entered text when OK is pressed. Returning `Err(msg)` shows
    /// `msg` inline and keeps the prompt open; returning `Ok(())` proceeds to
    /// parsing / acceptance.
    pub fn validate(self, validator: impl FnMut(&str) -> Result<(), String> + 'static) -> Self {
        self.configure(|request| {
            if let Request::Prompt(p) = request {
                p.validate = Some(Box::new(validator));
            }
        })
    }

    /// Set the primary button's label (default `"OK"`), e.g. `"Rename"`.
    pub fn with_ok_label(self, label: impl Into<String>) -> Self {
        let label = label.into();
        self.configure(|request| {
            if let Request::Prompt(p) = request {
                p.ok_label = label;
            }
        })
    }

    /// Set the cancel button's label (default `"Cancel"`).
    pub fn with_cancel_label(self, label: impl Into<String>) -> Self {
        let label = label.into();
        self.configure(|request| {
            if let Request::Prompt(p) = request {
                p.cancel_label = label;
            }
        })
    }
}

/// What has been asked for since the last call, in order, and whether a
/// dialog is to be closed from outside: for the stack to act on.
pub(crate) fn take_queued() -> (Vec<Queued>, bool) {
    let queued: Vec<Queued> = QUEUE.with_borrow_mut(|queue| queue.drain(..).collect());
    if !queued.is_empty() {
        OPEN_CHANGED.with(Revision::touch);
    }
    (queued, CLOSING.replace(false))
}

/// Update the mirrored state of the active dialog stack so [`any_open`] and
/// [`top_title`] can be called safely from inside event handlers.
pub(crate) fn set_open_state(count: usize, top_title: Option<String>) {
    let count_before = OPEN_COUNT.replace(count);
    if TOP_TITLE.with_borrow(|now| *now != top_title) || count_before != count {
        TOP_TITLE.set(top_title);
        OPEN_CHANGED.with(Revision::touch);
    }
}

/// Whether any dialog is currently open on this thread — or queued and about
/// to open at the end of the current event. A closure that reads it — an
/// [`enabled_when`](crate::WidgetExt::enabled_when), a `Label::from` — runs
/// again when it changes.
pub fn any_open() -> bool {
    OPEN_CHANGED.with(Revision::track);
    OPEN_COUNT.get() > 0 || QUEUE.with_borrow(|q| q.iter().any(|entry| entry.handle.is_open()))
}

/// Title of the dialog on top of this thread's stack, if any — falling back to
/// the first queued dialog waiting to open when the stack is currently empty.
/// A closure that reads it runs again when it changes, as for [`any_open`].
pub fn top_title() -> Option<String> {
    OPEN_CHANGED.with(Revision::track);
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
    mut on_confirm: impl FnMut(&mut EventCtx) + 'static,
) -> ConfirmHandle {
    show_choice(title, message)
        .with_choice((), affirm)
        .on_accept(move |ctx, ()| on_confirm(ctx))
}

/// Ask the user to choose. See [`EventCtx::show_choice`].
pub fn show_choice<C: 'static>(
    title: impl Into<String>,
    message: impl Into<String>,
) -> ChoiceHandle<C> {
    ChoiceHandle {
        handle: DialogHandle::queue(Request::Message(MessageRequest::choice(title, message))),
        result: Rc::new(RefCell::new(None)),
    }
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

/// What [`show_dialog`] opens: a dialog body that produces a `T` when it is
/// accepted — a [`DialogFrame<T>`], the [`DialogFrameBuilder<T>`] that makes
/// one, a [`Shared`](crate::Shared) frame, or a frame wrapped by
/// [`WidgetExt::watch`].
pub trait DialogContent<T>: 'static {
    /// Where the dialog puts what it produces as it is accepted.
    fn result_slot(&self) -> Rc<RefCell<Option<T>>>;

    /// The widget the dialog shows.
    fn into_widget(self) -> Box<dyn Widget>;
}

impl<T: 'static> DialogContent<T> for DialogFrame<T> {
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        DialogFrame::result_slot(self)
    }

    fn into_widget(self) -> Box<dyn Widget> {
        Box::new(self)
    }
}

impl<T: 'static> DialogContent<T> for DialogFrameBuilder<T> {
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        DialogFrameBuilder::result_slot(self)
    }

    fn into_widget(self) -> Box<dyn Widget> {
        Box::new(self.build())
    }
}

impl<T: 'static> DialogContent<T> for crate::Shared<DialogFrame<T>> {
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.with(DialogFrame::result_slot)
    }

    fn into_widget(self) -> Box<dyn Widget> {
        Box::new(self)
    }
}

/// Open a [`DialogFrame`] in a dialog window titled `title`, returning a
/// [`ModalHandle<T>`] whose [`on_accept`](ModalHandle::on_accept) receives
/// what the frame produces. See [`EventCtx::show_dialog`].
pub fn show_dialog<T: 'static>(
    title: impl Into<String>,
    dialog: impl DialogContent<T>,
) -> ModalHandle<T> {
    let result = dialog.result_slot();
    let request = ModalRequest::new(title.into(), dialog.into_widget());
    ModalHandle {
        handle: DialogHandle::queue(Request::Modal(request)),
        result,
    }
}

/// Ask for a color, starting out at `initial`, in the [`ColorDialog`]. See
/// [`EventCtx::show_color`].
///
/// [`ColorDialog`]: crate::ColorDialog
pub fn show_color(title: impl Into<String>, initial: crate::Color) -> ModalHandle<crate::Color> {
    show_dialog(title, crate::ColorDialog::new(initial))
}

/// Open a single-line text prompt titled `title` with a mnemonic-capable
/// `label` (e.g. `"&Name:"`) and pre-selected `initial` text;
/// [`on_accept`](PromptHandle::on_accept) hears the text entered. Chain
/// [`PromptHandle::non_empty`], [`PromptHandle::trimmed`], or
/// [`PromptHandle::validate`] for inline validation. See
/// [`EventCtx::show_prompt`].
pub fn show_prompt(
    title: impl Into<String>,
    label: impl Into<String>,
    initial: impl Into<String>,
) -> PromptHandle {
    show_prompt_parsed(title, label, initial, |s| Ok(s.to_string()))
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
    };
    PromptHandle {
        handle: DialogHandle::queue(Request::Prompt(request)),
        result,
    }
}

/// Ask for a file to open, in a file dialog with `dialog`'s filters and
/// starting directory. See [`EventCtx::show_open`].
pub fn show_open(dialog: FileDialog) -> ModalHandle<PathBuf> {
    let (result, on_accept) = path_slot();
    ModalHandle {
        handle: DialogHandle::queue(Request::Modal(dialog.open_request(on_accept))),
        result,
    }
}

/// Ask where to save a file, in a file dialog with `dialog`'s filters and
/// starting directory, `suggested_name` filled in. See
/// [`EventCtx::show_save`].
pub fn show_save(dialog: FileDialog, suggested_name: impl Into<String>) -> ModalHandle<PathBuf> {
    let (result, on_accept) = path_slot();
    let request = dialog.save_request(suggested_name.into(), on_accept);
    ModalHandle {
        handle: DialogHandle::queue(Request::Modal(request)),
        result,
    }
}

/// Where a file dialog puts the path the user accepts, and what puts it there.
#[allow(clippy::type_complexity)]
fn path_slot() -> (
    Rc<RefCell<Option<PathBuf>>>,
    Box<dyn FnMut(&mut EventCtx, &Path)>,
) {
    let result = Rc::new(RefCell::new(None));
    let slot = result.clone();
    let on_accept = Box::new(move |_: &mut EventCtx, path: &Path| {
        *slot.borrow_mut() = Some(path.to_path_buf());
    });
    (result, on_accept)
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
        let _ = handle.on_close(|_, _| {});
    }
}
