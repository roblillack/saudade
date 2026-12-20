//! Lightweight action queue for driving stateful dialogs and composite widgets
//! without manual `Rc<Cell<Option<Action>>>` plumbing.
//!
//! In a callback-based widget tree, buttons and other controls take `'static`
//! closures that cannot borrow `&mut self` on the enclosing dialog or panel.
//! [`actions`] creates a paired [`ActionBus`] and [`ActionSender`]: controls
//! enqueue typed actions via [`ActionSender::emit`] or [`ActionSender::send`],
//! and [`ActionBus::drive`] wraps the widget tree to drain them against
//! `&mut state` and `&mut EventCtx` right after each event (and on
//! [`Widget::on_update`], so actions sent from nested dialogs or menus are
//! handled too).
//!
//! ```
//! # use saudade::*;
//! #[derive(Clone, Copy)]
//! enum Action {
//!     Increment,
//!     Reset,
//! }
//!
//! let (bus, tx) = actions::<Action>();
//! let label = Label::fit("0").shared();
//! let body = Row::new()
//!     .with_spacing(8)
//!     .add(label.clone())
//!     .add(Button::fit("+1").on_click(tx.emit(Action::Increment)))
//!     .add(Button::fit("Reset").on_click(tx.emit(Action::Reset)));
//!
//! let widget = bus.drive(body, 0_i32, move |count, action, _| {
//!     match action {
//!         Action::Increment => *count += 1,
//!         Action::Reset => *count = 0,
//!     }
//!     let text = count.to_string();
//!     label.update(move |l| l.set_text(text));
//! });
//! # let _ = widget;
//! ```

use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;

use crate::decorator::Decorator;
use crate::dialogs::DialogContent;
use crate::event::{Event, EventCtx, Key, Modifiers};
use crate::redraw::Redraw;
use crate::shared::{Reads, Shared, track};
use crate::widget::Widget;

/// Create a paired [`ActionBus`] and [`ActionSender`] for action type `A`.
pub fn actions<A>() -> (ActionBus<A>, ActionSender<A>) {
    let bus = ActionBus::new();
    let tx = bus.sender();
    (bus, tx)
}

/// Receiver end of an action queue. Pass to [`ActionBus::drive`] to wrap a
/// widget tree and handle queued actions against owned state, or drain it
/// manually with [`ActionBus::drain`].
pub struct ActionBus<A> {
    queue: Rc<RefCell<VecDeque<A>>>,
}

impl<A> ActionBus<A> {
    /// Create a new empty action bus.
    pub fn new() -> Self {
        Self {
            queue: Rc::new(RefCell::new(VecDeque::new())),
        }
    }

    /// Create a cloneable [`ActionSender`] that enqueues actions onto this bus.
    pub fn sender(&self) -> ActionSender<A> {
        ActionSender {
            queue: self.queue.clone(),
        }
    }

    /// Pop the next queued action in FIFO order, if any.
    pub fn pop_front(&self) -> Option<A> {
        self.queue.borrow_mut().pop_front()
    }

    /// Drain all currently queued actions in FIFO order.
    pub fn drain(&self) -> Vec<A> {
        self.queue.borrow_mut().drain(..).collect()
    }

    /// Wrap `widget` together with owned `state`, calling `on_action` for every
    /// action sent through this bus's [`ActionSender`]s.
    pub fn drive<W, S, F>(self, widget: W, state: S, on_action: F) -> Driven<W, S, A, F>
    where
        W: Widget,
        F: FnMut(&mut S, A, &mut EventCtx),
    {
        Driven {
            inner: widget,
            state,
            bus: self,
            on_action,
            on_sync: None,
            sync_reads: None,
            sync_dirty: false,
            on_key: None,
            on_cancel: None,
            redraw: Redraw::polling(),
        }
    }

    /// Wrap `widget` (typically a [`DialogFrame`](crate::DialogFrame)) together
    /// with owned `state` and a typed [`DialogOutput<T>`] handle so `on_action`
    /// can accept the modal with a typed value `T` directly from `&mut state`
    /// and deliver it to [`ModalHandle::on_accept`](crate::ModalHandle::on_accept)
    /// via [`EventCtx::show_dialog`](crate::EventCtx::show_dialog).
    pub fn drive_dialog<W, S, T, F>(
        self,
        widget: W,
        state: S,
        mut on_action: F,
    ) -> DrivenDialog<W, S, A, T>
    where
        W: Widget,
        T: 'static,
        F: FnMut(&mut S, A, &mut EventCtx, &DialogOutput<T>) + 'static,
    {
        let result = Rc::new(RefCell::new(None));
        let output = DialogOutput {
            result: result.clone(),
        };
        let handler: BoxedActionHandler<S, A> =
            Box::new(move |state, action, ctx| on_action(state, action, ctx, &output));
        let inner = self.drive(widget, state, handler);
        DrivenDialog { inner, result }
    }

    /// Like [`drive`](Self::drive), but backed by a [`Shared<S>`] so sibling
    /// widgets (`Label::from`, `Button::from`, `.bind`, `.enabled_when`,
    /// `DialogFrameBuilder::with_ok_enabled`) can read the same state while
    /// `on_action` receives `&mut S`.
    pub fn drive_shared<W, S, F>(
        self,
        widget: W,
        state: Shared<S>,
        mut on_action: F,
    ) -> Driven<W, Shared<S>, A, BoxedActionHandler<Shared<S>, A>>
    where
        W: Widget,
        S: 'static,
        F: FnMut(&mut S, A, &mut EventCtx) + 'static,
    {
        let handler: BoxedActionHandler<Shared<S>, A> =
            Box::new(move |state, action, ctx| state.with_mut_now(|s| on_action(s, action, ctx)));
        self.drive(widget, state, handler)
    }

    /// Like [`drive_dialog`](Self::drive_dialog), but backed by a
    /// [`Shared<S>`] so `DialogFrame` predicates and bound controls share the
    /// same state while `on_action` receives `&mut S` and `&DialogOutput<T>`.
    pub fn drive_shared_dialog<W, S, T, F>(
        self,
        widget: W,
        state: Shared<S>,
        mut on_action: F,
    ) -> DrivenDialog<W, Shared<S>, A, T>
    where
        W: Widget,
        S: 'static,
        T: 'static,
        F: FnMut(&mut S, A, &mut EventCtx, &DialogOutput<T>) + 'static,
    {
        self.drive_dialog(widget, state, move |state, action, ctx, out| {
            state.with_mut_now(|s| on_action(s, action, ctx, out));
        })
    }
}

impl<A> Default for ActionBus<A> {
    fn default() -> Self {
        Self::new()
    }
}

/// Cheaply cloneable sender handle that enqueues actions onto an [`ActionBus`].
pub struct ActionSender<A> {
    queue: Rc<RefCell<VecDeque<A>>>,
}

impl<A> Clone for ActionSender<A> {
    fn clone(&self) -> Self {
        Self {
            queue: self.queue.clone(),
        }
    }
}

impl<A> ActionSender<A> {
    /// Enqueue `action` to be processed after the current event.
    pub fn send(&self, action: A) {
        self.queue.borrow_mut().push_back(action);
    }

    /// Build a widget handler closure (`FnMut(&mut W, &mut EventCtx)`) that
    /// sends a clone of `action` — for [`Button::on_click`](crate::Button::on_click)
    /// and similar widget callbacks.
    pub fn emit<W>(&self, action: A) -> impl FnMut(&mut W, &mut EventCtx) + 'static
    where
        A: Clone + 'static,
    {
        let tx = self.clone();
        move |_, _| tx.send(action.clone())
    }

    /// Build a context-only handler closure (`FnMut(&mut EventCtx)`) that sends
    /// a clone of `action` — for [`MenuItem::action`](crate::MenuItem::action),
    /// [`ConfirmHandle::with_button`](crate::ConfirmHandle::with_button), and
    /// [`DialogFrameBuilder::with_left_button`](crate::DialogFrameBuilder::with_left_button).
    pub fn emit_ctx(&self, action: A) -> impl FnMut(&mut EventCtx) + 'static
    where
        A: Clone + 'static,
    {
        let tx = self.clone();
        move |_| tx.send(action.clone())
    }

    /// Build a value-mapping widget callback (`FnMut(&mut W, &mut EventCtx, V)`)
    /// that transforms `V` into an action and enqueues it — for
    /// [`Slider::on_change`](crate::Slider::on_change),
    /// [`Dropdown::on_change`](crate::Dropdown::on_change),
    /// [`Checkbox::on_toggle`](crate::Checkbox::on_toggle),
    /// [`NumberInput::on_change`](crate::NumberInput::on_change),
    /// [`ButtonGroup::on_change`](crate::ButtonGroup::on_change), and similar
    /// value-emitting controls.
    pub fn map<W, V>(
        &self,
        mut f: impl FnMut(V) -> A + 'static,
    ) -> impl FnMut(&mut W, &mut EventCtx, V) + 'static
    where
        A: 'static,
    {
        let tx = self.clone();
        move |_, _, value| tx.send(f(value))
    }

    /// Build a text-change callback (`FnMut(&mut W, &mut EventCtx, &str)`) that
    /// transforms the current text into an action and enqueues it — for
    /// [`TextInput::on_change`](crate::TextInput::on_change) and
    /// [`TextEditor::on_change`](crate::TextEditor::on_change).
    pub fn map_str<W>(
        &self,
        mut f: impl FnMut(&str) -> A + 'static,
    ) -> impl FnMut(&mut W, &mut EventCtx, &str) + 'static
    where
        A: 'static,
    {
        let tx = self.clone();
        move |_, _, text| tx.send(f(text))
    }
}

/// Typed accept handle passed to [`ActionBus::drive_dialog`]'s action handler.
/// Calling [`accept`](Self::accept) stores `T` and requests modal acceptance so
/// [`ModalHandle::on_accept`](crate::ModalHandle::on_accept) receives it.
pub struct DialogOutput<T> {
    result: Rc<RefCell<Option<T>>>,
}

impl<T> Clone for DialogOutput<T> {
    fn clone(&self) -> Self {
        Self {
            result: self.result.clone(),
        }
    }
}

impl<T> DialogOutput<T> {
    /// Store `value` and close the hosting modal as accepted.
    pub fn accept(&self, value: T, ctx: &mut EventCtx) {
        *self.result.borrow_mut() = Some(value);
        ctx.request_accept();
    }
}

type StateHook<S> = Box<dyn FnMut(&mut S, &mut EventCtx)>;
type KeyHook<S> = Box<dyn FnMut(&mut S, Key, Modifiers, &mut EventCtx) -> bool>;

/// A widget wrapped by [`ActionBus::drive`] that owns dialog/panel state and
/// dispatches queued actions against `&mut S` and `&mut EventCtx`.
pub struct Driven<W, S, A, F> {
    inner: W,
    state: S,
    bus: ActionBus<A>,
    on_action: F,
    on_sync: Option<StateHook<S>>,
    sync_reads: Option<Reads>,
    sync_dirty: bool,
    on_key: Option<KeyHook<S>>,
    on_cancel: Option<StateHook<S>>,
    redraw: Redraw,
}

impl<W, S, A, F> Driven<W, S, A, F>
where
    W: Widget,
    F: FnMut(&mut S, A, &mut EventCtx),
{
    /// Run `sync` immediately for initial population, then whenever actions
    /// drain, `on_key` handles a key, `state_mut` is called, or a
    /// [`Shared`](crate::Shared) value read by `sync` changes — skipping idle
    /// events like pointer movement.
    pub fn on_sync(mut self, mut sync: impl FnMut(&mut S, &mut EventCtx) + 'static) -> Self {
        let mut ctx = EventCtx::new();
        let ((), reads) = track(|| sync(&mut self.state, &mut ctx));
        self.on_sync = Some(Box::new(sync));
        self.sync_reads = Some(reads);
        self.sync_dirty = false;
        self
    }

    /// Intercept [`Event::KeyDown`] before the inner widget handles it. Return
    /// `true` to consume the keystroke (e.g. Up/Down navigating a results list
    /// while a search field holds focus), or `false` to pass it on.
    pub fn on_key(
        mut self,
        handler: impl FnMut(&mut S, Key, Modifiers, &mut EventCtx) -> bool + 'static,
    ) -> Self {
        self.on_key = Some(Box::new(handler));
        self
    }

    /// Run `cancel` when this widget receives [`Widget::on_cancel`] (e.g. when
    /// a hosting modal is cancelled via Escape or the window close button).
    pub fn on_cancel(mut self, cancel: impl FnMut(&mut S, &mut EventCtx) + 'static) -> Self {
        self.on_cancel = Some(Box::new(cancel));
        self
    }

    /// Borrow the owned state.
    pub fn state(&self) -> &S {
        &self.state
    }

    /// Mutably borrow the owned state.
    pub fn state_mut(&mut self) -> &mut S {
        self.sync_dirty = true;
        &mut self.state
    }

    fn drain_actions(&mut self, ctx: &mut EventCtx) -> bool {
        let mut ran = false;
        while let Some(action) = self.bus.pop_front() {
            ran = true;
            (self.on_action)(&mut self.state, action, ctx);
        }
        ran
    }

    fn run_sync(&mut self, ctx: &mut EventCtx) {
        if let Some(sync) = self.on_sync.as_mut() {
            let ((), reads) = track(|| sync(&mut self.state, ctx));
            self.sync_reads = Some(reads);
        }
        self.sync_dirty = false;
    }
}

impl<W, S, A, F> Decorator for Driven<W, S, A, F>
where
    W: Widget,
    F: FnMut(&mut S, A, &mut EventCtx),
{
    type Inner = W;

    fn inner(&self) -> &W {
        &self.inner
    }

    fn inner_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        if let Event::KeyDown { key, modifiers } = *event
            && let Some(on_key) = self.on_key.as_mut()
            && on_key(&mut self.state, key, modifiers, ctx)
        {
            self.drain_actions(ctx);
            self.run_sync(ctx);
            ctx.consume_event();
            return;
        }
        self.inner.event(event, ctx);
        if self.drain_actions(ctx) {
            self.run_sync(ctx);
        }
    }

    fn on_update(&mut self, ctx: &mut EventCtx) {
        let ran = self.drain_actions(ctx);
        if ran || self.sync_dirty || self.sync_reads.as_ref().is_some_and(Reads::any_changed) {
            self.run_sync(ctx);
        }
    }

    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        if let Some(cancel) = self.on_cancel.as_mut() {
            cancel(&mut self.state, ctx);
        }
        self.inner.on_cancel(ctx);
    }
}

impl<W, S, A, F, T> DialogContent<T> for Driven<W, S, A, F>
where
    W: DialogContent<T>,
    S: 'static,
    A: 'static,
    F: FnMut(&mut S, A, &mut EventCtx) + 'static,
{
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.inner.result_slot()
    }
}

type BoxedActionHandler<S, A> = Box<dyn FnMut(&mut S, A, &mut EventCtx)>;

/// A stateful modal wrapped by [`ActionBus::drive_dialog`] that produces a
/// typed result `T` for [`EventCtx::show_dialog`](crate::EventCtx::show_dialog)
/// / [`dialogs::show_dialog`](crate::dialogs::show_dialog).
pub struct DrivenDialog<W, S, A, T> {
    inner: Driven<W, S, A, BoxedActionHandler<S, A>>,
    result: Rc<RefCell<Option<T>>>,
}

impl<W, S, A, T> DrivenDialog<W, S, A, T>
where
    W: Widget,
{
    /// See [`Driven::on_sync`].
    pub fn on_sync(mut self, sync: impl FnMut(&mut S, &mut EventCtx) + 'static) -> Self {
        self.inner = self.inner.on_sync(sync);
        self
    }

    /// See [`Driven::on_key`].
    pub fn on_key(
        mut self,
        handler: impl FnMut(&mut S, Key, Modifiers, &mut EventCtx) -> bool + 'static,
    ) -> Self {
        self.inner = self.inner.on_key(handler);
        self
    }

    /// See [`Driven::on_cancel`].
    pub fn on_cancel(mut self, cancel: impl FnMut(&mut S, &mut EventCtx) + 'static) -> Self {
        self.inner = self.inner.on_cancel(cancel);
        self
    }

    /// Borrow the owned state.
    pub fn state(&self) -> &S {
        self.inner.state()
    }

    /// Mutably borrow the owned state.
    pub fn state_mut(&mut self) -> &mut S {
        self.inner.state_mut()
    }
}

impl<W, S, A, T> Decorator for DrivenDialog<W, S, A, T>
where
    W: Widget,
{
    type Inner = Driven<W, S, A, BoxedActionHandler<S, A>>;

    fn inner(&self) -> &Self::Inner {
        &self.inner
    }

    fn inner_mut(&mut self) -> &mut Self::Inner {
        &mut self.inner
    }
}

impl<W, S, A, T> DialogContent<T> for DrivenDialog<W, S, A, T>
where
    W: Widget + 'static,
    S: 'static,
    A: 'static,
    T: 'static,
{
    fn result_slot(&self) -> Rc<RefCell<Option<T>>> {
        self.result.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockBackend;
    use crate::widget_ext::WidgetExt;
    use crate::widgets::{Button, Column, Container, Label};

    #[test]
    fn driven_handles_button_actions_chained_actions_and_modal_close() {
        #[derive(Clone, Copy)]
        enum Action {
            Step,
            FollowUp,
            Close,
        }

        struct State {
            log: Vec<&'static str>,
            tx: ActionSender<Action>,
            label: crate::Shared<Label>,
            syncs: usize,
        }

        let (bus, tx) = actions::<Action>();
        let label = Label::fit("0").shared();
        let body = Column::new()
            .with_padding(12)
            .with_spacing(6)
            .add(label.clone())
            .add(Button::fit("Step").on_click(tx.emit(Action::Step)))
            .add(Button::fit("Done").on_click(tx.emit(Action::Close)));

        let log_out = Rc::new(RefCell::new(Vec::new()));
        let log_capture = log_out.clone();

        let state = State {
            log: Vec::new(),
            tx: tx.clone(),
            label: label.clone(),
            syncs: 0,
        };
        let dialog = bus
            .drive(body, state, move |state, action, cx| match action {
                Action::Step => {
                    state.log.push("step");
                    state.tx.send(Action::FollowUp);
                }
                Action::FollowUp => {
                    state.log.push("follow_up");
                    *log_capture.borrow_mut() = state.log.clone();
                }
                Action::Close => cx.request_dismiss(),
            })
            .on_sync(|state, _| {
                state.syncs += 1;
                let text = state.log.len().to_string();
                state.label.update(move |l| l.set_text(text));
            });

        let backend = MockBackend::new(320, 200);
        let mut root = Container::new(320, 200);
        crate::dialogs::show_modal("Panel", dialog);
        backend.render(&mut root);

        assert!(backend.click_dialog_button(&mut root, "Step"));
        assert_eq!(*log_out.borrow(), ["step", "follow_up"]);
        assert_eq!(label.with(|l| l.text().to_string()), "2");

        assert!(backend.click_dialog_button(&mut root, "Done"));
        assert!(backend.dialogs().is_empty());
    }

    #[test]
    fn driven_receives_actions_from_nested_confirm_and_runs_on_cancel() {
        #[derive(Clone, Copy)]
        enum Action {
            AskDiscard,
            ConfirmedDiscard,
        }

        let (bus, tx) = actions::<Action>();
        let discarded = crate::shared(false);
        let cancelled = crate::shared(false);

        let body = Column::new()
            .with_padding(12)
            .add(Button::fit("Discard…").on_click(tx.emit(Action::AskDiscard)));

        let tx_nested = tx.clone();
        let d = discarded.clone();
        let c = cancelled.clone();
        let dialog = bus
            .drive(body, (), move |_, action, cx| match action {
                Action::AskDiscard => {
                    cx.show_confirm(
                        "Discard",
                        "Discard changes?",
                        "Discard",
                        tx_nested.emit_ctx(Action::ConfirmedDiscard),
                    );
                }
                Action::ConfirmedDiscard => d.set(true),
            })
            .on_cancel(move |_, _| c.set(true));

        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300);
        crate::dialogs::show_modal("Unsent", dialog);
        backend.render(&mut root);

        // Open nested confirm, then click Discard inside it.
        assert!(backend.click_dialog_button(&mut root, "Discard…"));
        assert_eq!(backend.dialogs().len(), 2);
        assert!(backend.click_dialog_button(&mut root, "Discard"));
        assert_eq!(backend.dialogs().len(), 1);
        assert!(
            discarded.get(),
            "parent Driven drained nested confirm action"
        );

        // Escape on the parent triggers Driven::on_cancel.
        backend.cancel_dialog(&mut root);
        assert!(backend.dialogs().is_empty());
        assert!(cancelled.get());
    }

    #[test]
    fn action_sender_supports_non_clone_payloads() {
        struct NonClone(String);

        let (bus, tx) = actions::<NonClone>();
        tx.send(NonClone("hello".into()));
        let mut w = bus.drive(Container::new(10, 10), String::new(), |s, msg, _| {
            *s = msg.0;
        });
        let mut ctx = EventCtx::new();
        Widget::on_update(&mut w, &mut ctx);
        assert_eq!(w.state(), "hello");
    }

    #[test]
    fn driven_dialog_maps_inputs_runs_initial_sync_handles_keys_and_delivers_typed_result() {
        use crate::event::NamedKey;
        use crate::geometry::Rect;
        use crate::widgets::{Checkbox, DialogFrame, TextInput};

        #[derive(Clone)]
        enum Action {
            Query(String),
            CaseSensitive(bool),
            Submit,
        }

        struct State {
            query: String,
            case_sensitive: bool,
            selected: usize,
            items: Vec<&'static str>,
            status: crate::Shared<Label>,
            frame: crate::Shared<DialogFrame<()>>,
        }

        let (bus, tx) = actions::<Action>();
        let input = TextInput::new(Rect::sized(200, 22))
            .on_change(tx.map_str(|s| Action::Query(s.to_owned())))
            .shared();
        let check = Checkbox::new(Rect::sized(140, 18), "Case sensitive")
            .on_toggle(tx.map(Action::CaseSensitive))
            .shared();
        let status = Label::new(Rect::sized(140, 18), "").shared();

        let body = Column::new()
            .with_spacing(6)
            .add(input.clone())
            .add(check.clone());
        let frame = DialogFrame::builder(body)
            .with_ok_label("Go To")
            .with_left_widget(status.clone())
            .on_ok_click(tx.emit_ctx(Action::Submit))
            .build()
            .shared();

        let state = State {
            query: String::new(),
            case_sensitive: false,
            selected: 0,
            items: vec!["Alpha", "Beta", "Gamma"],
            status: status.clone(),
            frame: frame.clone(),
        };

        let dialog = bus
            .drive_dialog(frame, state, |state, action, cx, out| match action {
                Action::Query(q) => state.query = q,
                Action::CaseSensitive(on) => state.case_sensitive = on,
                Action::Submit => {
                    if state.query.is_empty() {
                        state.frame.update(|f| f.set_error("Enter a query first."));
                    } else {
                        out.accept((state.items[state.selected], state.case_sensitive), cx);
                    }
                }
            })
            .on_key(|state, key, _, _| match key {
                Key::Named(NamedKey::Down) => {
                    state.selected = (state.selected + 1).min(state.items.len() - 1);
                    true
                }
                _ => false,
            })
            .on_sync(|state, _| {
                let text = format!("{} (#{})", state.items[state.selected], state.selected);
                state.status.update(move |l| l.set_text(text));
            });

        // Initial sync ran immediately before any event.
        assert_eq!(status.with(|l| l.text().to_string()), "Alpha (#0)");

        let picked = Rc::new(RefCell::new(None::<(&'static str, bool)>));
        let slot = picked.clone();
        let backend = MockBackend::new(400, 300);
        let mut root = Container::new(400, 300);
        crate::dialogs::show_dialog("Find", dialog)
            .with_size(340, 180)
            .on_accept(move |_, val| *slot.borrow_mut() = Some(val));
        backend.render(&mut root);

        // Empty query stays open (Enter triggers the default Go To button while
        // keeping focus in the input) and shows an inline error via Shared<DialogFrame>.
        for event in [
            Event::KeyDown {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
            },
            Event::KeyUp {
                key: Key::Named(NamedKey::Enter),
                modifiers: Modifiers::default(),
            },
        ] {
            backend.dispatch(&mut root, &event);
        }
        assert_eq!(backend.dialogs().len(), 1);
        assert!(picked.borrow().is_none());

        // Down arrow intercepted by on_key advances selection.
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Down),
                modifiers: Modifiers::default(),
            },
        );
        // Type query via map_str while input still has focus.
        backend.dispatch(
            &mut root,
            &Event::Char {
                ch: 'b',
                modifiers: Modifiers::default(),
            },
        );
        // Toggle checkbox via tx.map.
        let cb = check.bounds();
        let cb_pos = crate::Point::new(cb.x + 6, cb.y + cb.h / 2);
        for event in [
            Event::PointerDown {
                pos: cb_pos,
                button: crate::MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos: cb_pos,
                button: crate::MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            backend.dispatch(&mut root, &event);
        }
        assert_eq!(status.with(|l| l.text().to_string()), "Beta (#1)");

        assert!(backend.click_dialog_button(&mut root, "Go To"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*picked.borrow(), Some(("Beta", true)));
    }

    #[test]
    fn driven_wrapping_typed_dialog_frame_works_with_show_dialog() {
        use crate::widgets::DialogFrame;

        let (bus, tx) = actions::<()>();
        let count = crate::shared(0_i32);
        let count_submit = count.clone();
        let frame = DialogFrame::builder(Button::fit("+1").on_click(tx.emit(())))
            .on_submit(move |_| Ok(count_submit.get()))
            .build();
        let dialog = bus.drive(frame, count, |count, (), _| count.update(|n| *n += 1));

        let result = Rc::new(RefCell::new(None));
        let slot = result.clone();
        let backend = MockBackend::new(360, 200);
        let mut root = Container::new(360, 200);
        crate::dialogs::show_dialog("Count", dialog)
            .on_accept(move |_, n| *slot.borrow_mut() = Some(n));
        backend.render(&mut root);

        assert!(backend.click_dialog_button(&mut root, "+1"));
        assert!(backend.click_dialog_button(&mut root, "+1"));
        assert!(backend.click_dialog_button(&mut root, "OK"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*result.borrow(), Some(2));
    }

    #[test]
    fn driven_on_sync_skips_idle_events_runs_once_per_action_and_tracks_shared_reads() {
        let (bus, tx) = actions::<()>();
        let syncs = Rc::new(std::cell::Cell::new(0_usize));
        let external = crate::shared(10_i32);

        let syncs_count = syncs.clone();
        let ext_read = external.clone();
        let body = Column::new()
            .with_padding(8)
            .add(Button::fit("Bump").on_click(tx.emit(())));
        let dialog = bus
            .drive(body, 0_i32, |count, (), _| *count += 1)
            .on_sync(move |count, _| {
                let _ = ext_read.get();
                let _ = *count;
                syncs_count.set(syncs_count.get() + 1);
            });

        assert_eq!(syncs.get(), 1, "initial sync ran once");

        let backend = MockBackend::new(320, 180);
        let mut root = Container::new(320, 180);
        crate::dialogs::show_modal("Sync", dialog);
        backend.render(&mut root);

        // Idle pointer moves and ticks do not re-run on_sync.
        for x in [10, 20, 30] {
            backend.dispatch(
                &mut root,
                &Event::PointerMove {
                    pos: crate::Point::new(x, 10),
                },
            );
        }
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(syncs.get(), 1, "idle events did not trigger on_sync");

        // Clicking Bump triggers one action and runs on_sync exactly once (not twice).
        assert!(backend.click_dialog_button(&mut root, "Bump"));
        assert_eq!(syncs.get(), 2, "action ran on_sync exactly once");

        // Updating the tracked Shared value triggers on_sync once on the next tick.
        external.set(11);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(syncs.get(), 3, "tracked Shared update triggered on_sync");

        // Subsequent idle tick does not re-run on_sync.
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(syncs.get(), 3);
    }

    #[test]
    fn drive_shared_dialog_shares_state_with_dialog_frame_predicates() {
        use crate::widgets::DialogFrame;

        #[derive(Clone, Copy)]
        enum Action {
            Select(usize),
            Go,
        }

        struct State {
            selected: Option<usize>,
        }

        let (bus, tx) = actions::<Action>();
        let state = crate::shared(State { selected: None });
        let body = Column::new()
            .with_spacing(6)
            .add(Button::fit("Pick").on_click(tx.emit(Action::Select(2))));
        let frame = DialogFrame::builder(body)
            .with_ok_label("Go To")
            .with_ok_enabled(crate::clone!(state, move || state.with(|s| s.selected.is_some())))
            .on_ok_click(tx.emit_ctx(Action::Go))
            .build();
        let dialog = bus.drive_shared_dialog(frame, state, |s, action, cx, out| match action {
            Action::Select(i) => s.selected = Some(i),
            Action::Go => {
                if let Some(i) = s.selected {
                    out.accept(i, cx);
                }
            }
        });

        let picked = Rc::new(RefCell::new(None));
        let slot = picked.clone();
        let backend = MockBackend::new(360, 200);
        let mut root = Container::new(360, 200);
        crate::dialogs::show_dialog("Find", dialog)
            .on_accept(move |_, idx| *slot.borrow_mut() = Some(idx));
        backend.render(&mut root);

        // Initially Go To is disabled.
        assert!(backend.click_dialog_button(&mut root, "Go To"));
        assert_eq!(backend.dialogs().len(), 1);
        assert!(picked.borrow().is_none());

        // Picking updates Shared<State>, which reactively enables Go To.
        assert!(backend.click_dialog_button(&mut root, "Pick"));
        assert!(backend.click_dialog_button(&mut root, "Go To"));
        assert!(backend.dialogs().is_empty());
        assert_eq!(*picked.borrow(), Some(2));
    }
}
