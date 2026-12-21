//! Tasks: `async` code on the UI thread, for flows of several steps.
//!
//! A flow that asks one thing and then another — *save the changes? → where
//! to? → that failed* — is a chain of handlers, each opening the next dialog
//! in its own callback. [`spawn`] runs it as one `async` block instead, which
//! awaits each dialog's answer where it needs it:
//!
//! ```
//! # use saudade::*;
//! #[derive(Clone, Copy)]
//! enum Close { Save, Discard }
//!
//! async fn save_as(text: &str) -> bool {
//!     let Some(path) = dialogs::show_save(FileDialog::new(), "Untitled.txt").await else {
//!         return false; // cancelled
//!     };
//!     match std::fs::write(&path, text) {
//!         Ok(()) => true,
//!         Err(e) => {
//!             dialogs::show_error("Save", format!("The file couldn't be saved: {e}")).await;
//!             false
//!         }
//!     }
//! }
//!
//! let quit = Button::fit("&Quit").on_click(|_, _| {
//!     spawn(async {
//!         let choice = dialogs::show_choice("Quit", "Save the changes before quitting?")
//!             .with_choice(Close::Save, "&Save")
//!             .with_choice(Close::Discard, "Do&n't Save")
//!             .with_default_button(0)
//!             .await;
//!         match choice {
//!             Some(Close::Save) if save_as("…").await => close_window(),
//!             Some(Close::Discard) => close_window(),
//!             _ => {} // cancelled, or the save didn't happen: stay
//!         }
//!     });
//! });
//! ```
//!
//! Every dialog handle is a future: a [`DialogHandle`] resolves to how the
//! dialog closed, and the handles of dialogs that produce something — a
//! choice, a [`DialogFrame`]'s value, a prompt's text, a file's path — to
//! `Some` of it when it was accepted and `None` otherwise.
//!
//! A task is not a handler: it has no [`EventCtx`] across an `.await`, and
//! does what it does through what needs none — the [`dialogs`] functions,
//! [`Shared`] values, which repaint the widgets that show them, and
//! [`close_window`]. It runs on the UI thread, in between events, and
//! needs nothing to be `Send`. What it awaits from another thread wakes the
//! app's event loop (see [`Waker`](crate::Waker)).
//!
//! [`DialogHandle`]: crate::DialogHandle
//! [`DialogFrame`]: crate::DialogFrame
//! [`EventCtx`]: crate::EventCtx
//! [`dialogs`]: crate::dialogs
//! [`Shared`]: crate::Shared

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Wake};
use std::time::{Duration, Instant};

type Task = Pin<Box<dyn Future<Output = ()>>>;

thread_local! {
    /// The tasks running on this thread, each with what wakes it.
    static TASKS: RefCell<Vec<(Task, Arc<TaskWaker>)>> = const { RefCell::new(Vec::new()) };
    /// Whether [`run_ready`] is polling: a task spawned meanwhile waits for
    /// the loop to come round.
    static RUNNING: Cell<bool> = const { Cell::new(false) };
    /// Frames painted so far, and the tasks waiting for the next one.
    static FRAMES: Cell<u64> = const { Cell::new(0) };
    static FRAME_WAITERS: RefCell<Vec<std::task::Waker>> = const { RefCell::new(Vec::new()) };
    /// Whether [`close_window`] was called.
    static CLOSE: Cell<bool> = const { Cell::new(false) };
    /// The tasks [sleeping](sleep), each with when it wakes.
    static TIMERS: RefCell<Vec<(Instant, std::task::Waker)>> = const { RefCell::new(Vec::new()) };
    /// How far a test moved the clock on: see [`advance_clock`].
    static CLOCK: Cell<Duration> = const { Cell::new(Duration::ZERO) };
}

/// The running app's waker, which a task woken from another thread wakes the
/// event loop with. `None` before an [`App`](crate::App) runs, and in tests.
static APP_WAKER: Mutex<Option<crate::Waker>> = Mutex::new(None);

/// Wakes one task: marks it ready, and wakes the event loop to run it.
struct TaskWaker {
    ready: AtomicBool,
}

impl Wake for TaskWaker {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.ready.store(true, Ordering::SeqCst);
        if let Ok(waker) = APP_WAKER.lock()
            && let Some(waker) = waker.as_ref()
        {
            waker.wake();
        }
    }
}

/// Run `future` on the UI thread: from now, in between events, until it is
/// done. See [the module](self) for what that is good for.
///
/// Spawned from a handler, it starts once the event is handled; spawned
/// before the app runs, once it does.
pub fn spawn(future: impl Future<Output = ()> + 'static) {
    let waker = Arc::new(TaskWaker {
        ready: AtomicBool::new(true),
    });
    TASKS.with_borrow_mut(|tasks| tasks.push((Box::pin(future), waker)));
}

/// Spawn the task `flow` makes of a clone of `state`: for a handler that
/// starts a flow, without cloning `state` once for the closure and again for
/// the task.
///
/// ```
/// # use saudade::*;
/// #[derive(Clone)]
/// struct Doc { name: Shared<String> }
///
/// impl Doc {
///     async fn rename(&self) {
///         let name = self.name.get();
///         if let Some(name) = dialogs::show_prompt("Rename", "&Name:", name).await {
///             self.name.set(name);
///         }
///     }
/// }
///
/// let doc = Doc { name: shared("Untitled".to_string()) };
/// let rename = Button::fit("&Rename…")
///     .on_click(clone!(doc, move |_, _| spawn_with(&doc, |doc| async move { doc.rename().await })));
/// # let _ = rename;
/// ```
///
/// [`task`] is the handler itself, for the handlers that take just the
/// context, like a menu item's.
pub fn spawn_with<S: Clone + 'static, F: Future<Output = ()> + 'static>(
    state: &S,
    flow: impl FnOnce(S) -> F,
) {
    spawn(flow(state.clone()));
}

/// A handler — of a [menu item](crate::MenuItem::action), say — that spawns
/// the task `flow` makes of a clone of `state` each time it runs: a flow
/// several dialogs long started from a menu, in one line.
///
/// ```
/// # use saudade::*;
/// #[derive(Clone)]
/// struct Doc { modified: Shared<bool> }
///
/// impl Doc {
///     /// Whether the changes may go: saved, or let go.
///     async fn may_discard(&self) -> bool {
///         !self.modified.get()
///             || dialogs::show_confirm("Notepad", "Discard the changes?", "&Discard", |_| {})
///                 .await
///                 .is_some()
///     }
/// }
///
/// let doc = Doc { modified: shared(false) };
/// let exit = MenuItem::action(
///     "E&xit",
///     task(&doc, |doc| async move {
///         if doc.may_discard().await {
///             close_window();
///         }
///     }),
/// );
/// # let _ = exit;
/// ```
pub fn task<S: Clone + 'static, F: Future<Output = ()> + 'static>(
    state: &S,
    mut flow: impl FnMut(S) -> F + 'static,
) -> impl FnMut(&mut crate::EventCtx) + 'static {
    let state = state.clone();
    move |_| spawn(flow(state.clone()))
}

/// Poll every task that was woken, until none is: what the runtime does after
/// each event, before it opens the dialogs asked for. Whether any ran.
pub(crate) fn run_ready() -> bool {
    if RUNNING.replace(true) {
        return false;
    }
    let mut ran = false;
    loop {
        // Take the ready tasks out, so that one can spawn another as it runs.
        let ready: Vec<(Task, Arc<TaskWaker>)> = TASKS.with_borrow_mut(|tasks| {
            let (ready, waiting) = std::mem::take(tasks)
                .into_iter()
                .partition(|(_, waker)| waker.ready.swap(false, Ordering::SeqCst));
            *tasks = waiting;
            ready
        });
        if ready.is_empty() {
            break;
        }
        ran = true;
        for (mut task, waker) in ready {
            let std_waker = std::task::Waker::from(waker.clone());
            let mut cx = Context::from_waker(&std_waker);
            if task.as_mut().poll(&mut cx).is_pending() {
                TASKS.with_borrow_mut(|tasks| tasks.push((task, waker)));
            }
        }
    }
    RUNNING.set(false);
    ran
}

/// Close the app's window, as [`EventCtx::close`](crate::EventCtx::close)
/// does from a handler: for a [task](spawn), or other code with no handler's
/// context. The window closes once the code that asked has run.
pub fn close_window() {
    CLOSE.set(true);
}

/// Whether [`close_window`] was called since the last time this asked.
pub(crate) fn take_close_request() -> bool {
    CLOSE.replace(false)
}

/// Note the app's waker, for tasks woken from other threads.
pub(crate) fn set_app_waker(waker: crate::Waker) {
    if let Ok(mut slot) = APP_WAKER.lock() {
        *slot = Some(waker);
    }
}

/// A frame of the main window was painted: wake the tasks waiting for one.
pub(crate) fn frame_painted() {
    FRAMES.set(FRAMES.get() + 1);
    for waker in FRAME_WAITERS.take() {
        waker.wake();
    }
}

/// Resolves once the window has been painted again — for a task that closed
/// a dialog to see it gone before it does something that takes a while:
///
/// ```
/// # use saudade::*;
/// spawn(async {
///     if dialogs::show_confirm("Sync", "Sync all calendars now?", "&Sync", |_| {}).await.is_some() {
///         next_frame().await; // the box is gone from the screen
///         // … the slow work …
///     }
/// });
/// ```
pub fn next_frame() -> NextFrame {
    NextFrame {
        after: FRAMES.get(),
    }
}

/// The future [`next_frame`] returns.
#[derive(Debug)]
#[must_use = "a future does nothing unless awaited"]
pub struct NextFrame {
    after: u64,
}

impl Future for NextFrame {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if FRAMES.get() > self.after {
            Poll::Ready(())
        } else {
            FRAME_WAITERS.with_borrow_mut(|w| w.push(cx.waker().clone()));
            Poll::Pending
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shared;

    #[test]
    fn a_task_handler_spawns_a_flow_over_a_clone_of_its_state_each_time() {
        let count = shared(0);
        let mut handler = task(&count, |count| async move {
            count.update(|n| *n += 1);
        });
        handler(&mut crate::EventCtx::new());
        handler(&mut crate::EventCtx::new());
        run_ready();
        assert_eq!(count.get(), 2);

        spawn_with(&count, |count| async move { count.set(10) });
        run_ready();
        assert_eq!(count.get(), 10);
    }
}

/// Now, as far as the tasks [sleeping](sleep) are concerned: a test moves
/// it on with `MockBackend::advance`.
fn now() -> Instant {
    Instant::now() + CLOCK.get()
}

/// Move the tasks' clock on by `by`, for a test.
pub(crate) fn advance_clock(by: Duration) {
    CLOCK.set(CLOCK.get() + by);
}

/// Wake the tasks whose sleep is over, and say when the next one is due, in
/// real time: what the runtime does before it waits again.
pub(crate) fn fire_timers() -> Option<Instant> {
    let now = now();
    let due: Vec<std::task::Waker> = TIMERS.with_borrow_mut(|timers| {
        let (due, waiting) = std::mem::take(timers)
            .into_iter()
            .partition(|(at, _)| *at <= now);
        *timers = waiting;
        due.into_iter().map(|(_, waker)| waker).collect()
    });
    for waker in due {
        waker.wake();
    }
    let offset = CLOCK.get();
    TIMERS
        .with_borrow(|timers| timers.iter().map(|(at, _)| *at).min())
        .map(|at| at.checked_sub(offset).unwrap_or(at))
}

/// Wait `duration` in a [task](spawn), letting the app go on meanwhile: a
/// hint that shows after half a second, a status that clears itself, an
/// autosave a while after the last change.
///
/// ```
/// # use saudade::*;
/// # use std::time::Duration;
/// let status = shared(String::new());
/// let save = Button::fit("&Save").on_click(clone!(status, move |_, _| {
///     status.set("Saved.".into());
///     spawn(clone!(status, async move {
///         sleep(Duration::from_secs(3)).await;
///         status.set(String::new());
///     }));
/// }));
/// # let _ = save;
/// ```
pub fn sleep(duration: Duration) -> Sleep {
    Sleep {
        until: now() + duration,
    }
}

/// A task's wait: see [`sleep`].
#[must_use = "a sleep waits only when awaited"]
pub struct Sleep {
    until: Instant,
}

impl Future for Sleep {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        if now() >= self.until {
            return Poll::Ready(());
        }
        let until = self.until;
        TIMERS.with_borrow_mut(|timers| timers.push((until, cx.waker().clone())));
        Poll::Pending
    }
}

/// A channel from any thread to a [task](spawn) on the UI thread: what a
/// background thread hands its results over with. [`Sender::send`] wakes
/// the app, and the task waiting in [`Receiver::recv`] takes the value.
///
/// ```
/// # use saudade::*;
/// let (tx, mut rx) = channel::<String>();
/// let status = shared(String::new());
/// std::thread::spawn(move || {
///     // … the slow work …
///     let _ = tx.send("Synchronized.".to_string());
/// });
/// spawn(clone!(status, async move {
///     while let Some(message) = rx.recv().await {
///         status.set(message);
///     }
/// }));
/// ```
pub fn channel<T: Send>() -> (Sender<T>, Receiver<T>) {
    let inner = Arc::new(Mutex::new(Channel {
        queue: std::collections::VecDeque::new(),
        waker: None,
        senders: 1,
        receiving: true,
    }));
    (Sender(inner.clone()), Receiver(inner))
}

struct Channel<T> {
    queue: std::collections::VecDeque<T>,
    /// The task waiting for the next value.
    waker: Option<std::task::Waker>,
    senders: usize,
    receiving: bool,
}

/// The end of a [`channel`] that sends, from any thread. Cloned, it sends
/// into the same channel; once every clone is gone,
/// [`Receiver::recv`] gives `None`.
pub struct Sender<T>(Arc<Mutex<Channel<T>>>);

impl<T> Sender<T> {
    /// Send `value` to the task receiving, and wake it. Hands `value` back if
    /// the receiver is gone.
    pub fn send(&self, value: T) -> Result<(), T> {
        let waker = {
            let mut channel = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if !channel.receiving {
                return Err(value);
            }
            channel.queue.push_back(value);
            channel.waker.take()
        };
        if let Some(waker) = waker {
            waker.wake();
        }
        Ok(())
    }
}

impl<T> Clone for Sender<T> {
    fn clone(&self) -> Self {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).senders += 1;
        Sender(self.0.clone())
    }
}

impl<T> Drop for Sender<T> {
    fn drop(&mut self) {
        let waker = {
            let mut channel = self.0.lock().unwrap_or_else(|e| e.into_inner());
            channel.senders -= 1;
            if channel.senders == 0 {
                channel.waker.take()
            } else {
                None
            }
        };
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

/// The end of a [`channel`] a task receives from, on the UI thread.
pub struct Receiver<T>(Arc<Mutex<Channel<T>>>);

impl<T> Receiver<T> {
    /// The next value sent, once there is one; `None` once every sender is
    /// gone and nothing is left.
    pub async fn recv(&mut self) -> Option<T> {
        std::future::poll_fn(|cx| {
            let mut channel = self.0.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(value) = channel.queue.pop_front() {
                Poll::Ready(Some(value))
            } else if channel.senders == 0 {
                Poll::Ready(None)
            } else {
                channel.waker = Some(cx.waker().clone());
                Poll::Pending
            }
        })
        .await
    }

    /// The next value sent, if there is one now.
    pub fn try_recv(&mut self) -> Option<T> {
        self.0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .queue
            .pop_front()
    }
}

impl<T> Drop for Receiver<T> {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).receiving = false;
    }
}
