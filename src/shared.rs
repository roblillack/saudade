//! Values shared between the widget tree and the handlers that change them.

use std::any::type_name;
use std::cell::{self, RefCell};
use std::fmt;
use std::rc::{Rc, Weak};

use crate::event::{EditCommand, EditCommands, Event, EventCtx, Key, Modifiers};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::theme::Theme;
use crate::widget::{Pane, PopupRequest, Widget};

/// A value shared between the widget tree and the handlers that change it: a
/// widget one handler rewrites, or a model several of them read.
///
/// A `Shared` widget is a widget, so one clone goes into the tree and the
/// others into the handlers:
///
/// ```
/// # use saudade::*;
/// let label = Label::new(Rect::new(16, 16, 120, 16), "Not yet").shared();
/// let button = Button::new(Rect::new(16, 40, 80, 24), "Click")
///     .on_click(clone!(label, move |_, _| label.update(|l| l.set_text("Clicked"))));
/// let root = Container::new(160, 80).add(label).add(button);
/// ```
///
/// The value is only ever reached inside a closure — [`with`](Self::with) to
/// read it, [`update`](Self::update) to change it — so no borrow of it
/// outlives the call that made it. A change that finds the value busy (the
/// runtime is dispatching an event to the widget, or a handler further up is
/// reading it) waits, and is made the moment the value is free again.
pub struct Shared<T>(Rc<Slot<T>>);

struct Slot<T> {
    value: RefCell<T>,
    /// Changes made while the value was busy, in the order they were made.
    pending: RefCell<Vec<Change<T>>>,
    /// How often the value has changed: by [`Shared::update`], or by an event
    /// the runtime handed to the widget inside.
    version: cell::Cell<u64>,
}

impl<T> Slot<T> {
    fn changed(&self) {
        self.version.set(self.version.get().wrapping_add(1));
    }
}

type Change<T> = Box<dyn FnOnce(&mut T)>;

impl<T: 'static> Shared<T> {
    /// Share `value`. [`shared`] says the same.
    pub fn new(value: T) -> Self {
        Self(Rc::new(Slot {
            value: RefCell::new(value),
            pending: RefCell::new(Vec::new()),
            version: cell::Cell::new(0),
        }))
    }

    /// Read the value.
    ///
    /// # Panics
    ///
    /// If the value is being changed: a widget read from inside its own
    /// event, or a value read from inside its own [`update`](Self::update). A
    /// handler is handed its own widget as its first argument for that.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        note_read(&self.0);
        let result = {
            let value = self.0.value.try_borrow().unwrap_or_else(|_| {
                panic!(
                    "a Shared<{}> was read while it was being changed; a handler \
                     reaches its own widget through its first argument",
                    type_name::<T>()
                )
            });
            f(&value)
        };
        self.flush();
        result
    }

    /// Change the value: now if it is free, or else as soon as whoever holds
    /// it lets go. Changes are made in the order they were asked for, and
    /// whatever `f` returns is dropped.
    pub fn update<R>(&self, f: impl FnOnce(&mut T) -> R + 'static) {
        self.0.pending.borrow_mut().push(Box::new(move |value| {
            f(value);
        }));
        self.flush();
    }

    /// A copy of the value.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.with(T::clone)
    }

    /// Replace the value, as [`update`](Self::update) would.
    pub fn set(&self, value: T) {
        self.update(move |v| *v = value);
    }

    /// A closure that reads `f` of the value each time it runs, holding a
    /// handle of its own: what [`enabled_when`](crate::WidgetExt::enabled_when),
    /// [`visible_when`](crate::WidgetExt::visible_when),
    /// [`Label::from`](crate::Label) or a menu item's
    /// [`with_enabled`](crate::MenuItem::with_enabled) take, without a
    /// [`clone!`](crate::clone) to move a handle into it.
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Default)]
    /// struct Booking { round_trip: bool, back: String }
    ///
    /// let booking = shared(Booking::default());
    /// let back = TextInput::fit(10)
    ///     .bind(&booking, |b| &mut b.back)
    ///     .enabled_when(booking.map(|b| b.round_trip));
    /// let selected = shared(None::<usize>);
    /// let remove = Button::fit("&Remove").enabled_when(selected.map(Option::is_some));
    /// let count = Label::from(selected.map(|s| format!("{s:?}")));
    /// // One to several widgets:
    /// let some = selected.map(Option::is_some);
    /// let edit = Button::fit("&Edit…").enabled_when(some.clone());
    /// let delete = Button::fit("&Delete").enabled_when(some);
    /// # let _ = (back, remove, count, edit, delete);
    /// ```
    ///
    /// It reads the value as [`with`](Self::with) does, so whatever runs it
    /// runs again once the value changes. It can be cloned, to hand to
    /// several widgets.
    pub fn map<R>(
        &self,
        f: impl Fn(&T) -> R + Clone + 'static,
    ) -> impl Fn() -> R + Clone + 'static {
        let value = self.clone();
        move || value.with(&f)
    }

    /// Whether both handles share one value.
    pub fn ptr_eq(&self, other: &Self) -> bool {
        Rc::ptr_eq(&self.0, &other.0)
    }

    pub(crate) fn version(&self) -> u64 {
        self.0.version.get()
    }

    /// Read through a mutable field projector (`|m| &mut m.field`) without
    /// bumping the model's version, while still recording the read for
    /// dependency tracking.
    pub(crate) fn read_through<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        note_read(&self.0);
        let result = {
            let mut value = self.0.value.try_borrow_mut().unwrap_or_else(|_| {
                panic!(
                    "a Shared<{}> was read while it was being changed; a handler \
                     reaches its own widget through its first argument",
                    type_name::<T>()
                )
            });
            f(&mut value)
        };
        self.flush();
        result
    }

    /// Make the changes that waited, if the value is free. One of them may ask
    /// for more, which are made in turn.
    fn flush(&self) {
        loop {
            if self.0.pending.borrow().is_empty() {
                return;
            }
            let Ok(mut value) = self.0.value.try_borrow_mut() else {
                return;
            };
            let changes = std::mem::take(&mut *self.0.pending.borrow_mut());
            for change in changes {
                change(&mut value);
            }
            self.0.changed();
        }
    }

    /// Hand the value to the runtime, then make the changes that waited for
    /// it. `changes` says whether what the runtime does with it counts as a
    /// change: an event does, a paint doesn't.
    pub(crate) fn with_mut<R>(&self, changes: bool, f: impl FnOnce(&mut T) -> R) -> R {
        if changes {
            self.0.changed();
        }
        let result = {
            let mut value = self.0.value.try_borrow_mut().unwrap_or_else(|_| {
                panic!(
                    "a Shared<{}> was reached by the runtime while a handler was \
                     reading or changing it",
                    type_name::<T>()
                )
            });
            f(&mut value)
        };
        self.flush();
        result
    }

    /// Read the value from the runtime's side.
    fn read<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.0.value.borrow())
    }
}

impl<T> Clone for Shared<T> {
    fn clone(&self) -> Self {
        Self(Rc::clone(&self.0))
    }
}

impl<T: Default + 'static> Default for Shared<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Shared<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.value.try_borrow() {
            Ok(value) => f.debug_tuple("Shared").field(&*value).finish(),
            Err(_) => f.write_str("Shared(<busy>)"),
        }
    }
}

/// A mark that state kept outside a [`Shared`] — in the app's own `RefCell`s,
/// a model with an undo history, a cache — has changed, which
/// [`update_with`](crate::WidgetExt::update_with),
/// [`Label::from`](crate::Label::from),
/// [`enabled_when`](crate::WidgetExt::enabled_when),
/// [`repaint_on_change`](crate::WidgetExt::repaint_on_change) and the other
/// closures that follow a model see like a change to a `Shared` value.
///
/// The model [`track`](Self::track)s it where it is read and
/// [`touch`](Self::touch)es it where it changes, so the closures reading
/// the model through its own methods run again, and the widgets painting
/// from it repaint, after whatever changed it — a handler, a menu item, a
/// [task](crate::spawn) — with no repaint asked for by hand:
///
/// ```
/// # use saudade::*;
/// use std::cell::RefCell;
/// use std::rc::Rc;
///
/// /// The app's own model, kept in a `RefCell`.
/// #[derive(Default)]
/// struct Model {
///     notes: RefCell<Vec<String>>,
///     changed: Revision,
/// }
///
/// impl Model {
///     fn count(&self) -> usize {
///         self.changed.track();
///         self.notes.borrow().len()
///     }
///
///     fn add(&self, note: &str) {
///         self.notes.borrow_mut().push(note.to_string());
///         self.changed.touch();
///     }
/// }
///
/// let model = Rc::new(Model::default());
/// let count = Label::from(clone!(model, move || format!("{} notes", model.count())));
/// let add = Button::fit("&Add").on_click(clone!(model, move |_, _| model.add("Hello")));
/// # let _ = (count, add);
/// ```
///
/// A closure reading state that has no `Revision` doesn't know when it
/// changes. If it reads no `Shared` value either, it runs after every event;
/// but if it reads one, it runs again only when that one changes, and misses
/// the rest — so give such state a `Revision`.
///
/// Tracking and touching by hand, a read that forgets to track goes stale
/// without a word. State kept in one place does both by itself in a
/// [`Tracked`], which a controller's fields can share one revision through.
#[derive(Clone, Default)]
pub struct Revision(Rc<Slot<()>>);

impl Revision {
    /// A new mark, for state that hasn't changed yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Say that the state has changed: every closure that
    /// [tracked](Self::track) this mark runs again after the event — or the
    /// task — that changed it.
    pub fn touch(&self) {
        self.0.changed();
    }

    /// Say that the state is being read: the closure running now (an
    /// [`update_with`](crate::WidgetExt::update_with), a widget's paint
    /// under [`repaint_on_change`](crate::WidgetExt::repaint_on_change), …)
    /// runs again once the mark is [touch](Self::touch)ed. Outside such a
    /// closure it does nothing.
    pub fn track(&self) {
        note_read(&self.0);
    }

    /// How often the mark was [touch](Self::touch)ed: for a model that also
    /// counts its changes itself, to compare with a count it noted before.
    pub fn count(&self) -> u64 {
        self.0.version.get()
    }
}

impl<T> Default for Slot<T>
where
    T: Default,
{
    fn default() -> Self {
        Self {
            value: RefCell::new(T::default()),
            pending: RefCell::new(Vec::new()),
            version: cell::Cell::new(0),
        }
    }
}

impl fmt::Debug for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Revision")
            .field(&self.0.version.get())
            .finish()
    }
}

/// State of the app's own that follows its [`Revision`] by itself: a
/// `RefCell` whose [`borrow`](Self::borrow) [tracks](Revision::track) the
/// revision, and whose [`borrow_mut`](Self::borrow_mut)
/// [touches](Revision::touch) it once the value was changed through it — so
/// nothing that reads or changes it can forget to.
///
/// ```
/// # use saudade::*;
/// use std::rc::Rc;
///
/// #[derive(Default)]
/// struct Notes { list: Vec<String> }
///
/// let notes = Rc::new(Tracked::new(Notes::default()));
/// let count = Label::from(clone!(notes, move || format!("{} notes", notes.borrow().list.len())));
/// let add = Button::fit("&Add").on_click(clone!(notes, move |_, _| {
///     notes.borrow_mut().list.push("Hello".into());
/// }));
/// # let _ = (count, add);
/// ```
///
/// Unlike a [`Shared`] value, it is changed at once, and what a change
/// returns is there to keep: `let last = notes.borrow_mut().list.pop();`.
/// Like a `RefCell`, it panics if it is changed while it is borrowed.
///
/// A controller keeping several of them makes them share one revision with
/// [`with_revision`](Self::with_revision), so whatever follows any of them
/// follows the controller.
pub struct Tracked<T> {
    value: RefCell<T>,
    revision: Revision,
}

impl<T> Tracked<T> {
    /// `value`, with a revision of its own.
    pub fn new(value: T) -> Self {
        Self::with_revision(value, &Revision::new())
    }

    /// `value`, following `revision`, which other state may share.
    pub fn with_revision(value: T, revision: &Revision) -> Self {
        Self {
            value: RefCell::new(value),
            revision: revision.clone(),
        }
    }

    /// Read the value, and note that it was read: the closure running now —
    /// an [`update_with`](crate::WidgetExt::update_with), a binding, a
    /// widget's paint under
    /// [`repaint_on_change`](crate::WidgetExt::repaint_on_change) — runs
    /// again once the value has changed.
    ///
    /// # Panics
    ///
    /// If the value is being changed.
    pub fn borrow(&self) -> cell::Ref<'_, T> {
        self.revision.track();
        self.value.borrow()
    }

    /// Change the value: once the borrow is let go, the revision is
    /// touched — if the value was changed through it (reached mutably),
    /// so a borrow that only reads leaves it be.
    ///
    /// # Panics
    ///
    /// If the value is borrowed.
    pub fn borrow_mut(&self) -> TrackedMut<'_, T> {
        TrackedMut {
            value: self.value.borrow_mut(),
            revision: &self.revision,
            changed: false,
        }
    }

    /// The revision the value follows.
    pub fn revision(&self) -> &Revision {
        &self.revision
    }

    /// The value, taken out.
    pub fn into_inner(self) -> T {
        self.value.into_inner()
    }
}

impl<T: Default> Default for Tracked<T> {
    fn default() -> Self {
        Self::new(T::default())
    }
}

impl<T: fmt::Debug> fmt::Debug for Tracked<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tracked")
            .field("value", &self.value)
            .field("revision", &self.revision)
            .finish()
    }
}

/// A [`Tracked`] value being changed: see [`Tracked::borrow_mut`].
pub struct TrackedMut<'a, T> {
    value: cell::RefMut<'a, T>,
    revision: &'a Revision,
    /// Whether the value was reached mutably, so the revision is touched as
    /// the borrow ends.
    changed: bool,
}

impl<T> TrackedMut<'_, T> {
    /// Change the value without saying so: for bookkeeping that changes
    /// nothing anyone shows, or work that finds out only as it goes whether
    /// it changed anything — and then [`touch`](Self::touch)es:
    ///
    /// ```
    /// # use saudade::*;
    /// # #[derive(Default)] struct Inbox; impl Inbox { fn poll(&mut self) -> bool { false } }
    /// let inbox = Tracked::new(Inbox::default());
    /// // Polled after every event; only mail that came in repaints.
    /// let mut borrowed = inbox.borrow_mut();
    /// if borrowed.untouched().poll() {
    ///     borrowed.touch();
    /// }
    /// ```
    pub fn untouched(&mut self) -> &mut T {
        &mut self.value
    }

    /// Say the value changed, whether or not it was reached mutably.
    pub fn touch(&mut self) {
        self.changed = true;
    }
}

impl<T> std::ops::Deref for TrackedMut<'_, T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.value
    }
}

impl<T> std::ops::DerefMut for TrackedMut<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.changed = true;
        &mut self.value
    }
}

impl<T> Drop for TrackedMut<'_, T> {
    fn drop(&mut self) {
        if self.changed {
            self.revision.touch();
        }
    }
}

/// What a [`Shared`] value says about how often it changed, for [`Reads`].
trait Versioned {
    fn version(&self) -> u64;
}

impl<T> Versioned for Slot<T> {
    fn version(&self) -> u64 {
        self.version.get()
    }
}

thread_local! {
    /// The values [`Shared::with`] read while [`track`] runs, if it does.
    static READS: RefCell<Option<Vec<Weak<dyn Versioned>>>> = const { RefCell::new(None) };
}

fn note_read<T: 'static>(slot: &Rc<Slot<T>>) {
    READS.with_borrow_mut(|reads| {
        let Some(reads) = reads else { return };
        let ptr = Rc::as_ptr(slot).cast::<()>();
        if !reads.iter().any(|r| r.as_ptr().cast::<()>() == ptr) {
            let weak: Weak<Slot<T>> = Rc::downgrade(slot);
            reads.push(weak);
        }
    });
}

/// The [`Shared`] values a closure read, and how often each had changed once
/// it was done: see [`track`].
pub(crate) struct Reads(Vec<(Weak<dyn Versioned>, u64)>);

impl Reads {
    /// Whether running the closure again could come out differently: one of
    /// the values it read has changed since, or is gone, or it read none, so
    /// that what it depends on can't be told.
    pub(crate) fn changed(&self) -> bool {
        self.0.is_empty() || self.any_changed()
    }

    /// Whether one of the values the closure read has changed since, or is
    /// gone: never, if it read none.
    pub(crate) fn any_changed(&self) -> bool {
        self.0
            .iter()
            .any(|(value, seen)| value.upgrade().is_none_or(|value| value.version() != *seen))
    }
}

/// Run `f`, noting the [`Shared`] values it reads.
pub(crate) fn track<R>(f: impl FnOnce() -> R) -> (R, Reads) {
    /// Puts back whatever an outer `track` was noting, even if `f` panics.
    struct Restore(Option<Vec<Weak<dyn Versioned>>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            READS.set(self.0.take());
        }
    }

    let restore = Restore(READS.replace(Some(Vec::new())));
    let result = f();
    let read = READS.replace(None).unwrap_or_default();
    drop(restore);
    // The versions as `f` left them, so that a value it changed itself
    // doesn't count as changed the next time round.
    let reads = read
        .into_iter()
        .filter_map(|weak| {
            let version = weak.upgrade()?.version();
            Some((weak, version))
        })
        .collect();
    (result, Reads(reads))
}

/// Put `value` behind a [`Shared`] handle — a model the handlers share, or a
/// widget (for which [`WidgetExt::shared`](crate::WidgetExt::shared) reads
/// better at the end of a builder chain).
pub fn shared<T: 'static>(value: T) -> Shared<T> {
    Shared::new(value)
}

/// A widget shared with the handlers that change it: the tree holds one clone,
/// a handler another, and either can reach the widget.
///
/// Every hook is passed on to the widget inside, which the runtime also finds
/// through [`for_each_child`](Widget::for_each_child) — so its setters repaint
/// just it, and [`on_update`](Widget::on_update) reaches it there. A change a
/// handler makes to it while the runtime holds it is made right after.
impl<W: Widget + 'static> Widget for Shared<W> {
    fn bounds(&self) -> Rect {
        self.read(|w| w.bounds())
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        self.with_mut(false, |w| w.paint(painter, theme));
    }
    fn paint_overlay(&mut self, painter: &mut Painter, theme: &Theme) {
        self.with_mut(false, |w| w.paint_overlay(painter, theme));
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        // A tick reaches every widget while anything animates; what one changes
        // in a widget (a caret blinking) is no change anyone reads.
        let changes = !matches!(event, Event::Tick);
        self.with_mut(changes, |w| w.event(event, ctx));
    }
    fn for_each_child(&mut self, f: &mut dyn FnMut(&mut dyn Widget)) {
        self.with_mut(false, |w| f(w));
    }
    fn paint_bounds(&self) -> Rect {
        self.read(|w| w.paint_bounds())
    }
    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.with_mut(true, |w| w.on_cancel(ctx));
    }
    fn captures_pointer(&self) -> bool {
        self.read(|w| w.captures_pointer())
    }
    fn is_visible(&self) -> bool {
        self.read(|w| w.is_visible())
    }
    fn focus_rect(&self) -> Option<Rect> {
        self.read(|w| w.focus_rect())
    }
    fn natural_size(&self) -> Option<crate::geometry::Size> {
        self.read(|w| w.natural_size())
    }
    fn focusable(&self) -> bool {
        self.read(|w| w.focusable())
    }
    fn set_focused(&mut self, focused: bool) {
        self.with_mut(true, |w| w.set_focused(focused));
    }
    fn set_enabled(&mut self, enabled: bool) {
        self.update(move |w| w.set_enabled(enabled));
    }
    fn accepts_accelerators(&self) -> bool {
        self.read(|w| w.accepts_accelerators())
    }
    fn takes_key(&self, key: Key, modifiers: Modifiers) -> bool {
        self.read(|w| w.takes_key(key, modifiers))
    }
    fn layout(&mut self, bounds: Rect) {
        self.with_mut(true, |w| w.layout(bounds));
    }
    fn popup_request(&self) -> Option<PopupRequest> {
        self.read(|w| w.popup_request())
    }
    fn collect_popups(&self, out: &mut Vec<PopupRequest>) {
        self.read(|w| w.collect_popups(out));
    }
    fn focus_first(&mut self) -> bool {
        self.with_mut(true, |w| w.focus_first())
    }
    fn focus_last(&mut self) -> bool {
        self.with_mut(true, |w| w.focus_last())
    }
    fn focus_next(&mut self, dir: i32, ctx: &mut EventCtx) -> bool {
        self.with_mut(true, |w| w.focus_next(dir, ctx))
    }
    fn focus_count(&self) -> usize {
        self.read(|w| w.focus_count())
    }
    fn paints_own_background(&self) -> bool {
        self.read(|w| w.paints_own_background())
    }
    fn wants_ticks(&self) -> bool {
        self.read(|w| w.wants_ticks())
    }
    fn on_dialog_key(&mut self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        self.with_mut(true, |w| w.on_dialog_key(key, modifiers, ctx))
    }
    fn edit(&mut self, command: EditCommand, ctx: &mut EventCtx) -> bool {
        self.with_mut(true, |w| w.edit(command, ctx))
    }
    fn edit_commands(&self) -> EditCommands {
        self.read(|w| w.edit_commands())
    }
    fn stretches(&self) -> bool {
        self.read(|w| w.stretches())
    }
    fn collect_panes(&self, out: &mut Vec<Pane>) {
        self.read(|w| w.collect_panes(out));
    }
    fn paint_pane(&mut self, id: u64, painter: &mut Painter, theme: &Theme) {
        self.with_mut(false, |w| w.paint_pane(id, painter, theme));
    }
}

/// Clone each of the named handles, then evaluate the last argument — usually a
/// `move` closure — with the clones in scope under the same names.
///
/// ```
/// # use saudade::*;
/// let count = shared(0);
/// let label = Label::new(Rect::new(16, 16, 64, 16), "0").shared();
/// let button = Button::new(Rect::new(16, 40, 80, 24), "Count").on_click(
///     clone!(count, label, move |_, _| {
///         count.update(|c| *c += 1);
///         let text = count.get().to_string();
///         label.update(move |l| l.set_text(text));
///     }),
/// );
/// ```
///
/// is short for
///
/// ```
/// # use saudade::*;
/// # let count = shared(0);
/// # let label = Label::new(Rect::new(16, 16, 64, 16), "0").shared();
/// let button = Button::new(Rect::new(16, 40, 80, 24), "Count").on_click({
///     let count = count.clone();
///     let label = label.clone();
///     move |_, _| {
///         count.update(|c| *c += 1);
///         let text = count.get().to_string();
///         label.update(move |l| l.set_text(text));
///     }
/// });
/// ```
///
/// Its arguments are plain expressions, so rustfmt formats the closure.
#[macro_export]
macro_rules! clone {
    ($name:ident, $($rest:tt)+) => {{
        let $name = $name.clone();
        $crate::clone!($($rest)+)
    }};
    ($body:expr $(,)?) => {
        $body
    };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockBackend;
    use crate::{Container, Label, Modifiers, MouseButton, Point, TextInput, WidgetExt};

    #[test]
    fn a_shared_widget_is_one_widget_under_every_clone() {
        let label = Label::new(Rect::new(0, 0, 10, 10), "a").shared();
        let set = clone!(label, move |text: &str| {
            let text = text.to_string();
            label.update(move |l| l.set_text(text))
        });
        set("b");
        assert_eq!(label.with(|l| l.text().to_string()), "b");
        assert!(label.ptr_eq(&label.clone()));
    }

    #[test]
    fn a_change_to_a_busy_value_waits_its_turn() {
        let log = shared(Vec::new());
        log.update(clone!(log, move |l| {
            l.push(1);
            // `log` is busy: this lands after the change that asked for it.
            log.update(|l| l.push(3));
            l.push(2);
        }));
        assert_eq!(log.get(), [1, 2, 3]);
    }

    #[test]
    fn a_handler_can_change_the_widget_the_runtime_is_dispatching_to() {
        let field = TextInput::new(Rect::new(0, 0, 100, 24)).shared();
        // Reaching the field through its own handle, rather than the handler's
        // first argument, would have panicked with a plain `RefCell`.
        field.update(clone!(field, move |f| {
            f.set_on_change(move |_, _, text| {
                let upper = text.to_uppercase();
                field.update(move |f| f.set_text(&upper));
            })
        }));
        let mut root = Container::new(100, 24).add(field.clone());
        let mock = MockBackend::new(100, 24);
        mock.render(&mut root);
        mock.dispatch(
            &mut root,
            &Event::PointerDown {
                pos: Point::new(10, 10),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
        mock.dispatch(
            &mut root,
            &Event::Char {
                ch: 'a',
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(field.with(|f| f.text()), "A");
    }

    #[test]
    #[should_panic(expected = "read while it was being changed")]
    fn reading_a_value_inside_its_own_change_panics_and_says_why() {
        let value = shared(0);
        value.update(clone!(value, move |_| {
            value.get();
        }));
    }

    #[test]
    fn a_touched_revision_runs_what_tracked_it_again() {
        use crate::WidgetExt;
        use std::cell::Cell;

        let revision = Revision::new();
        let state = Rc::new(Cell::new(1));
        let unrelated = shared(0);
        let runs = Rc::new(Cell::new(0));
        let label = Label::new(Rect::new(0, 0, 80, 16), "")
            .update_with(clone!(revision, state, unrelated, runs, move |label, _| {
                runs.set(runs.get() + 1);
                unrelated.get();
                revision.track();
                label.set_text(state.get().to_string());
            }))
            .shared();
        let mut root = Container::new(100, 40).add(label.clone());
        let mock = MockBackend::new(100, 40);
        mock.render(&mut root);
        mock.dispatch(&mut root, &Event::Tick);
        let after_first = runs.get();

        // Nothing it tracked changed: it doesn't run.
        state.set(2);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(runs.get(), after_first);
        assert_eq!(label.with(|l| l.widget().text().to_string()), "1");

        // Touched, it runs and shows the state.
        revision.touch();
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(runs.get(), after_first + 1);
        assert_eq!(label.with(|l| l.widget().text().to_string()), "2");
    }

    #[test]
    fn tracked_state_is_followed_where_it_is_read_and_changed() {
        let notes = Rc::new(Tracked::new(vec!["a".to_string()]));
        let label = Label::from(clone!(notes, move || format!(
            "{} notes",
            notes.borrow().len()
        )))
        .shared();
        let mut root = Container::new(100, 40).add(label.clone());
        let mock = MockBackend::new(100, 40);
        mock.render(&mut root);
        assert_eq!(label.with(|l| l.text().to_string()), "1 notes");

        // A change made through the borrow is seen, and what it returns kept.
        notes.borrow_mut().push("b".into());
        let popped = notes.borrow_mut().pop();
        assert_eq!(popped.as_deref(), Some("b"));
        notes.borrow_mut().push("c".into());
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(label.with(|l| l.text().to_string()), "2 notes");
    }

    #[test]
    fn a_mutable_borrow_touches_only_when_it_changes_something() {
        let inbox = Tracked::new(0_u32);
        let count = || inbox.revision().count();
        let before = count();
        let _ = *inbox.borrow_mut();
        assert_eq!(count(), before, "only read");
        *inbox.borrow_mut().untouched() += 1;
        assert_eq!(count(), before, "changed without saying so");
        inbox.borrow_mut().touch();
        assert_eq!(count(), before + 1);
        *inbox.borrow_mut() += 1;
        assert_eq!(count(), before + 2);
        assert_eq!(inbox.into_inner(), 2);
    }

    #[test]
    fn a_widget_repaints_on_a_revision_it_follows() {
        use std::cell::Cell;
        struct Paints(Rc<Cell<u32>>);
        impl Widget for Paints {
            fn bounds(&self) -> Rect {
                Rect::new(0, 0, 40, 20)
            }
            fn paint(&mut self, _: &mut Painter, _: &Theme) {
                self.0.set(self.0.get() + 1);
            }
        }
        let changed = Revision::new();
        let paints = Rc::new(Cell::new(0));
        let mut root = Container::new(100, 40).add(Paints(paints.clone()).repaint_on(&changed));
        let mock = MockBackend::new(100, 40);
        let mut snapshot = mock.render(&mut root);
        let painted = paints.get();
        let outcome = mock.dispatch(&mut root, &Event::Tick);
        mock.repaint(&mut root, &mut snapshot, &outcome.damage);
        assert_eq!(paints.get(), painted, "nothing changed");
        changed.touch();
        let outcome = mock.dispatch(&mut root, &Event::Tick);
        mock.repaint(&mut root, &mut snapshot, &outcome.damage);
        assert_eq!(paints.get(), painted + 1, "touched");
    }
}
