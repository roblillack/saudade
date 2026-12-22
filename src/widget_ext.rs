//! [`WidgetExt`], the methods every widget has on top of [`Widget`]'s hooks.

use crate::decorator::Decorator;
use crate::event::{Event, EventCtx, Key, Modifiers};
use crate::geometry::{Point, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::{Reads, Shared, shared, track};
use crate::theme::Theme;
use crate::widget::{PopupRequest, Widget};
use crate::widgets::{MenuItem, WithContextMenu};

/// Methods every widget has, on top of [`Widget`]'s hooks.
///
/// The ones that keep a widget in step with a model —
/// [`update_with`](Self::update_with), [`enabled_when`](Self::enabled_when),
/// [`visible_when`](Self::visible_when), [`enabled_on`](Self::enabled_on),
/// [`visible_on`](Self::visible_on), [`watch`](Self::watch),
/// [`on_commit`](Self::on_commit), [`repaint_on_change`](Self::repaint_on_change),
/// [`repaint_on`](Self::repaint_on),
/// and the [bindings](crate::ValueWidget::bind) — wrap it in an [`Updating`],
/// and called on an `Updating`, they add to it rather than wrap it again: a
/// field bound, enabled from a model and heard committing is one
/// `Updating<TextInput>`.
pub trait WidgetExt: Widget + Sized + 'static {
    /// Put the widget behind a [`Shared`] handle, for the handlers that change
    /// it: add one clone to the tree and move the others into the handlers.
    fn shared(self) -> Shared<Self> {
        shared(self)
    }

    /// Bring the widget up to date after an event, wherever in the tree the
    /// event went: `update` gets the widget and sets what it shows from state
    /// it can't hear change — a model other widgets share.
    ///
    /// ```
    /// # use saudade::*;
    /// let history = shared(Vec::<String>::new());
    /// let undo = Button::new(Rect::new(8, 8, 80, 24), "Undo")
    ///     .on_click(clone!(history, move |_, _| {
    ///         history.update(|h| h.pop());
    ///     }))
    ///     .update_with(clone!(history, move |undo, _| {
    ///         undo.set_enabled(!history.with(Vec::is_empty));
    ///     }));
    /// ```
    ///
    /// `update` runs again only once something it depends on has changed: a
    /// [`Shared`] value it read last time ([`with`](Shared::with),
    /// [`get`](Shared::get)), or the widget itself, by an event the runtime
    /// handed it. An event elsewhere that changes neither leaves it be. If it
    /// read no `Shared` value, nothing tells what it depends on, and it runs
    /// after every event. State it reads some other way — a `RefCell` of the
    /// app's, a `Cell` of its own — isn't watched: if `update` also reads a
    /// `Shared` value, it misses changes to that state. Keep such state in a
    /// `Shared`, or give it a [`Revision`](crate::Revision) that it
    /// [tracks](crate::Revision::track) where it is read.
    ///
    /// The built-in widgets' setters repaint them only when what they show
    /// changes, so `update` can set the same value each time. See
    /// [`Widget::on_update`].
    fn update_with(self, update: impl FnMut(&mut Self, &mut EventCtx) + 'static) -> Updating<Self> {
        Updating::new(self).update_with(update)
    }

    /// Enable the widget while `predicate` says so, and disable it
    /// otherwise: set from it now, and again whenever a [`Shared`] value it
    /// read has changed. It works for every widget — a control, or a row,
    /// column or form, whose controls all follow (see
    /// [`Widget::set_enabled`]).
    ///
    /// ```
    /// # use saudade::*;
    /// let active = shared(false);
    /// let input = TextInput::fit(16).enabled_when(active.map(|a| *a));
    /// let offsets = Row::new()
    ///     .with_spacing(6)
    ///     .add(NumberInput::fit(5))
    ///     .add(NumberInput::fit(5))
    ///     .enabled_when(active.map(|a| *a));
    /// # let _ = (input, offsets);
    /// ```
    fn enabled_when(self, predicate: impl FnMut() -> bool + 'static) -> Updating<Self> {
        Updating::new(self).enabled_when(predicate)
    }

    /// Give the widget a right-click menu: on a right-press inside it, `items`
    /// gets the widget, the dispatch's context and where the press landed,
    /// and says what the menu holds there — or `None` for no menu.
    ///
    /// ```
    /// # use saudade::*;
    /// # struct Sheet { rect: Rect }
    /// # impl Sheet { fn cell_at(&self, _: Point) -> Option<usize> { Some(0) } }
    /// # impl Widget for Sheet {
    /// #     fn bounds(&self) -> Rect { self.rect }
    /// #     fn paint(&mut self, _: &mut Painter, _: &Theme) {}
    /// # }
    /// # let sheet = Sheet { rect: Rect::new(0, 0, 200, 100) };
    /// let sheet = sheet.with_context_menu(|sheet, _ctx, pos| {
    ///     let cell = sheet.cell_at(pos)?;
    ///     Some(vec![
    ///         MenuItem::action("Cu&t", move |_| { /* cut `cell` */ }),
    ///         MenuItem::action("&Copy", move |_| { /* copy `cell` */ }),
    ///     ])
    /// });
    /// ```
    ///
    /// The menu is a [`ContextMenu`](crate::ContextMenu): it opens at the
    /// press, in a window of its own, and takes the pointer and the keyboard
    /// until it closes, as the widget it was hosted in would have to arrange.
    /// [`on_close`](crate::WithContextMenu::on_close) hears it close. The keys
    /// come through the accelerator routing of the container the widget sits
    /// in, which a container nested in another only gets while it holds the
    /// focus: put the widget in the window's root, or in a container that
    /// takes the focus. It wraps the widget in a
    /// [`WithContextMenu`](crate::WithContextMenu).
    fn with_context_menu(
        self,
        items: impl FnMut(&mut Self, &mut EventCtx, Point) -> Option<Vec<MenuItem>> + 'static,
    ) -> WithContextMenu<Self> {
        WithContextMenu::new(self, items)
    }

    /// Repaint the widget once a [`Shared`] value it read while it painted
    /// has changed — by a handler anywhere in the tree, a menu item, a timer
    /// — for a widget of the app's own that paints a model other widgets
    /// change:
    ///
    /// ```
    /// # use saudade::*;
    /// struct Dots(Shared<Vec<Point>>);
    ///
    /// impl Widget for Dots {
    ///     fn bounds(&self) -> Rect {
    ///         Rect::new(0, 0, 200, 100)
    ///     }
    ///     fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
    ///         for p in self.0.get() {
    ///             painter.fill_rect(Rect::new(p.x - 1, p.y - 1, 3, 3), theme.text);
    ///         }
    ///     }
    /// }
    ///
    /// let dots = shared(Vec::new());
    /// let add = Button::new(Rect::new(0, 104, 80, 24), "Add")
    ///     .on_click(clone!(dots, move |_, _| dots.update(|d| d.push(Point::new(10, 10)))));
    /// let root = Container::new(200, 128)
    ///     .add(Dots(dots).repaint_on_change())
    ///     .add(add);
    /// ```
    ///
    /// The values are noted as [`with`](Shared::with) and [`get`](Shared::get)
    /// read them, as for [`update_with`](Self::update_with); after an event
    /// that changed one, the widget is repainted where it paints — its
    /// [`paint_bounds`](Widget::paint_bounds) — and notes again what it reads.
    /// What it read the last time it painted is all it follows: a repaint of
    /// only part of the window may skip a child of the widget, so read what
    /// the whole widget shows — [track](crate::Revision::track) the model's
    /// `Revision`, say — at the top of its own `paint`, not in a child's.
    /// What it changes itself in its own `event` it still asks to repaint
    /// there.
    fn repaint_on_change(self) -> Updating<Self> {
        Updating::new(self).repaint_on_change()
    }

    /// Repaint the widget whenever `revision` is touched — for a widget of
    /// the app's own that paints a model which counts its changes with a
    /// [`Revision`](crate::Revision), however much of it a paint happens to
    /// read. Called again, it follows another revision too:
    /// `.repaint_on(&deck.changed).repaint_on(&deck.selected)`.
    ///
    /// ```
    /// # use saudade::*;
    /// struct Stage { changed: Revision }
    /// impl Widget for Stage {
    ///     fn bounds(&self) -> Rect { Rect::new(0, 0, 320, 240) }
    ///     fn paint(&mut self, _: &mut Painter, _: &Theme) { /* the slide */ }
    /// }
    /// let changed = Revision::new();
    /// let stage = Stage { changed: changed.clone() }.repaint_on(&changed);
    /// # let _ = stage;
    /// ```
    fn repaint_on(self, revision: &crate::Revision) -> Updating<Self> {
        Updating::new(self).repaint_on(revision)
    }

    /// Run `on_change` whenever `model` is updated after construction — for
    /// live-preview side effects (such as pushing a draft color or shadow to
    /// the main canvas) without repeating the side effect in every bound
    /// control's callback.
    ///
    /// Does not fire initially; runs once per event in which `model` changed,
    /// including changes made from nested dialogs.
    fn watch<M: 'static>(
        self,
        model: &Shared<M>,
        on_change: impl FnMut(&M, &mut EventCtx) + 'static,
    ) -> Updating<Self> {
        Updating::new(self).watch(model, on_change)
    }

    /// Show the widget while `predicate` says so, and hide it otherwise: set
    /// from it now, and again whenever a [`Shared`] value it read has
    /// changed. Hidden, the widget takes no room in its
    /// [`Row`](crate::Row) or [`Column`](crate::Column) — the others close
    /// up — and neither paints nor takes events or the focus.
    ///
    /// ```
    /// # use saudade::*;
    /// let advanced = shared(false);
    /// let form = Column::new()
    ///     .with_spacing(8)
    ///     .add(Checkbox::fit("Show &advanced settings").bind(&advanced, |a| a))
    ///     .add(
    ///         Form::new()
    ///             .row("&Proxy:", TextInput::fit(24))
    ///             .visible_when(advanced.map(|a| *a)),
    ///     );
    /// # let _ = form;
    /// ```
    fn visible_when(self, predicate: impl FnMut() -> bool + 'static) -> Updating<Self> {
        Updating::new(self).visible_when(predicate)
    }

    /// Enable the widget while `predicate` says so of `state` — an `Rc` of
    /// the app's own model, say — as [`enabled_when`](Self::enabled_when)
    /// does, with the predicate handed a clone of `state` it keeps, so it
    /// needs no [`clone!`](crate::clone):
    ///
    /// ```
    /// # use saudade::*;
    /// # use std::rc::Rc;
    /// # #[derive(Default)] struct Doc { changed: Revision }
    /// # impl Doc { fn can_undo(&self) -> bool { self.changed.track(); false } }
    /// let doc = Rc::new(Doc::default());
    /// let undo = Button::fit("&Undo").enabled_on(&doc, |d| d.can_undo());
    /// # let _ = undo;
    /// ```
    ///
    /// For a [`Shared`] model, [`Shared::map`] reads as well:
    /// `.enabled_when(model.map(|m| …))`.
    fn enabled_on<S: Clone + 'static>(
        self,
        state: &S,
        predicate: impl FnMut(&S) -> bool + 'static,
    ) -> Updating<Self> {
        Updating::new(self).enabled_on(state, predicate)
    }

    /// Show the widget while `predicate` says so of `state`, as
    /// [`visible_when`](Self::visible_when) does, with the predicate handed a
    /// clone of `state` it keeps: see [`enabled_on`](Self::enabled_on).
    fn visible_on<S: Clone + 'static>(
        self,
        state: &S,
        predicate: impl FnMut(&S) -> bool + 'static,
    ) -> Updating<Self> {
        Updating::new(self).visible_on(state, predicate)
    }

    /// Say `hint` while the pointer is over the widget: what [`hint`] reads,
    /// for a status bar to show, as a `Label::from(|| hint().unwrap_or_default())`
    /// follows it.
    ///
    /// ```
    /// # use saudade::*;
    /// let toolbar = Row::new()
    ///     .add(Button::fit("&New").with_hint("Start a new presentation"))
    ///     .add(Button::fit("&Open").with_hint("Open a presentation"));
    /// let status = Label::from(|| hint().unwrap_or_default());
    /// # let _ = (toolbar, status);
    /// ```
    fn with_hint(self, hint: impl Into<String>) -> Updating<Self> {
        Updating::new(self).with_hint(hint)
    }

    /// Run `on_commit` each time the user is done editing a bound control in
    /// the widget — a [bound](crate::ValueWidget::bind) field, slider,
    /// checkbox, list or control of the app's own, anywhere inside it: when
    /// the focus leaves the field they typed in or they press Enter there,
    /// they let go of the slider, the dropdown's list closes, or at once for a control that is changed
    /// in one go, like a checkbox.
    ///
    /// A binding writes the model as the user goes — a keystroke at a time,
    /// as the slider moves — so that the rest of the window can follow; a
    /// commit is where an edit ends, to close an undo step there, say, or
    /// save:
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Default)]
    /// struct Shape { x: f64, y: f64 }
    /// # struct History; impl History { fn seal(&self) {} }
    /// # let history = std::rc::Rc::new(History);
    ///
    /// let shape = shared(Shape::default());
    /// let form = Form::new()
    ///     .row("&X:", NumberInput::fit(5).bind(&shape, |s| &mut s.x))
    ///     .row("&Y:", NumberInput::fit(5).bind(&shape, |s| &mut s.y))
    ///     // Each field's edit is one undo step, however many keys it took.
    ///     .on_commit(clone!(history, move |_| history.seal()));
    /// # let _ = form;
    /// ```
    ///
    /// It runs after the event that ended the edit, before the next one.
    fn on_commit(self, on_commit: impl FnMut(&mut EventCtx) + 'static) -> Updating<Self> {
        Updating::new(self).on_commit(on_commit)
    }
}

impl<W: Widget + 'static> WidgetExt for W {}

thread_local! {
    /// What the widget under the pointer says: see [`hint`].
    static HINT: Shared<Option<String>> = shared(None);
}

/// What the widget under the pointer [says](WidgetExt::with_hint), if it
/// says anything: for a status bar. A closure that reads it — a
/// `Label::from` — runs again when it changes.
pub fn hint() -> Option<String> {
    HINT.with(Shared::get)
}

/// Say `text` as the hint, or stop saying it if it is the one said.
fn say_hint(text: &str, say: bool) {
    HINT.with(|hint| {
        let now = hint.with(|h| h.clone());
        if say && now.as_deref() != Some(text) {
            hint.set(Some(text.to_string()));
        } else if !say && now.as_deref() == Some(text) {
            hint.set(None);
        }
    });
}

type UpdateFn<W> = Box<dyn FnMut(&mut W, &mut EventCtx)>;
type CtxFn = Box<dyn FnMut(&mut EventCtx)>;

/// One of an [`Updating`]'s `update_with` closures, and what it read the last
/// time it ran; `None` before it first has.
struct Update<W> {
    update: UpdateFn<W>,
    reads: Option<Reads>,
}

/// Whether an [`Updating`] is shown: see [`WidgetExt::visible_when`].
struct Visibility {
    predicate: Box<dyn FnMut() -> bool>,
    /// What the predicate read the last time it ran.
    reads: Reads,
}

/// A widget kept in step with a model: brought up to date after an event
/// ([`update_with`](WidgetExt::update_with),
/// [`enabled_when`](WidgetExt::enabled_when), a
/// [binding](crate::ValueWidget::bind)), shown while the model says so
/// ([`visible_when`](WidgetExt::visible_when)), running a side effect as it
/// changes ([`watch`](WidgetExt::watch)), hearing edits end
/// ([`on_commit`](WidgetExt::on_commit)), or repainted once what it painted
/// from changed ([`repaint_on_change`](WidgetExt::repaint_on_change)).
///
/// Those methods make one, and called on one, add to it, so a widget has
/// one `Updating` around it however many of them it uses:
///
/// ```
/// # use saudade::*;
/// #[derive(Clone, Default)]
/// struct Account { name: String, active: bool }
///
/// let draft = shared(Account::default());
/// let name: Updating<TextInput> = TextInput::fit(24)
///     .bind(&draft, |a| &mut a.name)
///     .enabled_when(draft.map(|a| a.active))
///     .on_commit(|_| println!("Edited."));
/// // It reads like the field inside:
/// assert_eq!(name.text(), "");
/// ```
pub struct Updating<W> {
    widget: W,
    updates: Vec<Update<W>>,
    /// Whether the runtime has handed the widget something since the
    /// `update_with` closures last ran: an event, the focus, a new place in
    /// the layout.
    touched: bool,
    watches: Vec<CtxFn>,
    visibility: Option<Visibility>,
    visible: bool,
    commits: Vec<CtxFn>,
    /// How many commits the context had seen before the widgets inside
    /// brought themselves up to date.
    seen: u64,
    /// Whether to repaint once what the widget painted from changed.
    repaints: bool,
    /// What the widget read the last time it painted; `None` before it has,
    /// and once a repaint has been asked for.
    paint_reads: Option<Reads>,
    /// The revisions to repaint on, and how often each had been touched.
    revisions: Vec<(crate::Revision, u64)>,
    /// What to say while the pointer is over the widget, and whether it is.
    hint: Option<String>,
    hinting: bool,
    redraw: Redraw,
}

impl<W: Widget + 'static> Updating<W> {
    fn new(widget: W) -> Self {
        Self {
            widget,
            updates: Vec::new(),
            touched: true,
            watches: Vec::new(),
            visibility: None,
            visible: true,
            commits: Vec::new(),
            seen: 0,
            repaints: false,
            paint_reads: None,
            revisions: Vec::new(),
            hint: None,
            hinting: false,
            redraw: Redraw::polling(),
        }
    }

    /// The widget inside.
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// The widget inside, to change.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.widget
    }

    /// See [`WidgetExt::update_with`]; the closures run in the order they
    /// were added.
    pub fn update_with(mut self, update: impl FnMut(&mut W, &mut EventCtx) + 'static) -> Self {
        self.updates.push(Update {
            update: Box::new(update),
            reads: None,
        });
        self.touched = true;
        self
    }

    /// See [`WidgetExt::enabled_when`].
    pub fn enabled_when(mut self, mut predicate: impl FnMut() -> bool + 'static) -> Self {
        self.widget.set_enabled(predicate());
        self.update_with(move |w, _| w.set_enabled(predicate()))
    }

    /// See [`WidgetExt::visible_when`]. A second predicate replaces the
    /// first.
    pub fn visible_when(mut self, mut predicate: impl FnMut() -> bool + 'static) -> Self {
        let (visible, reads) = track(&mut predicate);
        self.visible = visible;
        self.visibility = Some(Visibility {
            predicate: Box::new(predicate),
            reads,
        });
        self
    }

    /// See [`WidgetExt::enabled_on`].
    pub fn enabled_on<S: Clone + 'static>(
        self,
        state: &S,
        mut predicate: impl FnMut(&S) -> bool + 'static,
    ) -> Self {
        let state = state.clone();
        self.enabled_when(move || predicate(&state))
    }

    /// See [`WidgetExt::visible_on`].
    pub fn visible_on<S: Clone + 'static>(
        self,
        state: &S,
        mut predicate: impl FnMut(&S) -> bool + 'static,
    ) -> Self {
        let state = state.clone();
        self.visible_when(move || predicate(&state))
    }

    /// See [`WidgetExt::watch`].
    pub fn watch<M: 'static>(
        mut self,
        model: &Shared<M>,
        mut on_change: impl FnMut(&M, &mut EventCtx) + 'static,
    ) -> Self {
        let model = model.clone();
        let mut last_version = model.version();
        self.watches.push(Box::new(move |ctx| {
            let version = model.version();
            if version != last_version {
                last_version = version;
                model.with(|m| on_change(m, ctx));
            }
        }));
        self
    }

    /// See [`WidgetExt::on_commit`].
    pub fn on_commit(mut self, on_commit: impl FnMut(&mut EventCtx) + 'static) -> Self {
        self.commits.push(Box::new(on_commit));
        self
    }

    /// See [`WidgetExt::with_hint`].
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }

    /// See [`WidgetExt::repaint_on_change`].
    pub fn repaint_on_change(mut self) -> Self {
        self.repaints = true;
        self
    }

    /// See [`WidgetExt::repaint_on`].
    pub fn repaint_on(mut self, revision: &crate::Revision) -> Self {
        self.revisions.push((revision.clone(), revision.count()));
        self
    }
}

impl<W: Widget + 'static> Decorator for Updating<W> {
    type Inner = W;
    fn inner(&self) -> &W {
        &self.widget
    }
    fn inner_mut(&mut self) -> &mut W {
        &mut self.widget
    }
    fn redraw_handle(this: &Self) -> Option<&Redraw> {
        Some(&this.redraw)
    }
    fn on_update(this: &mut Self, ctx: &mut EventCtx) {
        // Before the bindings run, which may end an edit.
        this.seen = ctx.commits;
        let touched = std::mem::take(&mut this.touched);
        for u in &mut this.updates {
            if !touched && u.reads.as_ref().is_some_and(|r| !r.changed()) {
                continue;
            }
            let widget = &mut this.widget;
            let ((), reads) = track(|| (u.update)(widget, ctx));
            u.reads = Some(reads);
        }
        for watch in &mut this.watches {
            watch(ctx);
        }
        if let Some(v) = this.visibility.as_mut()
            && v.reads.changed()
        {
            let (visible, reads) = track(&mut v.predicate);
            v.reads = reads;
            if visible != this.visible {
                this.visible = visible;
                if !visible {
                    this.widget.set_focused(false);
                }
                ctx.request_layout();
            }
        }
        if this.paint_reads.as_ref().is_some_and(Reads::any_changed) {
            this.paint_reads = None;
            this.redraw.request();
        }
        let mut touched = false;
        for (revision, seen) in &mut this.revisions {
            let count = revision.count();
            touched |= count != *seen;
            *seen = count;
        }
        if touched {
            this.redraw.request();
        }
    }
    fn after_update(this: &mut Self, ctx: &mut EventCtx) {
        if ctx.commits != this.seen {
            for on_commit in &mut this.commits {
                on_commit(ctx);
            }
        }
    }
    fn is_visible(this: &Self) -> bool {
        this.visible && this.widget.is_visible()
    }
    fn paint(this: &mut Self, painter: &mut Painter, theme: &Theme) {
        if !this.visible {
            return;
        }
        if this.repaints {
            painter.track(&this.redraw, this.widget.paint_bounds());
            let ((), reads) = track(|| this.widget.paint(painter, theme));
            this.paint_reads = Some(reads);
        } else {
            this.widget.paint(painter, theme);
        }
    }
    fn paint_overlay(this: &mut Self, painter: &mut Painter, theme: &Theme) {
        if this.visible {
            this.widget.paint_overlay(painter, theme);
        }
    }
    fn paint_bounds(this: &Self) -> Rect {
        if this.visible {
            this.widget.paint_bounds()
        } else {
            let b = this.widget.bounds();
            Rect::new(b.x, b.y, 0, 0)
        }
    }
    fn event(this: &mut Self, event: &Event, ctx: &mut EventCtx) {
        if let Some(text) = &this.hint {
            let over = match event {
                Event::PointerMove { pos } => {
                    Some(this.visible && this.widget.bounds().contains(*pos))
                }
                Event::PointerLeave => Some(false),
                _ => None,
            };
            if let Some(over) = over
                && over != this.hinting
            {
                this.hinting = over;
                say_hint(text, over);
            }
        }
        // Every widget gets the ticks while anything animates.
        let tick = matches!(event, Event::Tick);
        this.touched |= !tick;
        if this.visible || tick {
            this.widget.event(event, ctx);
        }
    }
    fn on_cancel(this: &mut Self, ctx: &mut EventCtx) {
        this.touched = true;
        this.widget.on_cancel(ctx);
    }
    fn set_focused(this: &mut Self, focused: bool) {
        this.touched = true;
        this.widget.set_focused(focused);
    }
    fn layout(this: &mut Self, bounds: Rect) {
        this.touched = true;
        this.widget.layout(bounds);
    }
    fn captures_pointer(this: &Self) -> bool {
        this.visible && this.widget.captures_pointer()
    }
    fn focusable(this: &Self) -> bool {
        this.visible && this.widget.focusable()
    }
    fn accepts_accelerators(this: &Self) -> bool {
        this.visible && this.widget.accepts_accelerators()
    }
    fn takes_key(this: &Self, key: Key, modifiers: Modifiers) -> bool {
        this.visible && this.widget.takes_key(key, modifiers)
    }
    fn popup_request(this: &Self) -> Option<PopupRequest> {
        this.visible.then(|| this.widget.popup_request()).flatten()
    }
    fn collect_popups(this: &Self, out: &mut Vec<PopupRequest>) {
        if this.visible {
            this.widget.collect_popups(out);
        }
    }
    fn focus_first(this: &mut Self) -> bool {
        this.visible && this.widget.focus_first()
    }
    fn focus_last(this: &mut Self) -> bool {
        this.visible && this.widget.focus_last()
    }
    fn focus_next(this: &mut Self, dir: i32, ctx: &mut EventCtx) -> bool {
        this.visible && this.widget.focus_next(dir, ctx)
    }
    fn focus_count(this: &Self) -> usize {
        if this.visible {
            this.widget.focus_count()
        } else {
            0
        }
    }
    fn on_dialog_key(this: &mut Self, key: Key, modifiers: Modifiers, ctx: &mut EventCtx) -> bool {
        this.visible && this.widget.on_dialog_key(key, modifiers, ctx)
    }
}

impl<W, T> crate::dialogs::DialogContent<T> for Updating<W>
where
    W: crate::dialogs::DialogContent<T> + Widget + 'static,
{
    fn result_slot(&self) -> std::rc::Rc<std::cell::RefCell<Option<T>>> {
        self.widget.result_slot()
    }

    fn into_widget(self) -> Box<dyn Widget> {
        Box::new(self)
    }
}

/// An [`Updating`] reaches the widget inside as if it were it:
/// `field.text()` on an `Updating<TextInput>` is the text field's.
impl<W> std::ops::Deref for Updating<W> {
    type Target = W;
    fn deref(&self) -> &W {
        &self.widget
    }
}

impl<W> std::ops::DerefMut for Updating<W> {
    fn deref_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

#[cfg(test)]
mod tests {
    use crate::mock::MockBackend;
    use crate::*;

    #[test]
    fn a_hidden_widget_takes_no_room_and_the_others_close_up() {
        let more = shared(false);
        let top = Label::new(Rect::sized(80, 20), "Top").shared();
        let middle = Label::new(Rect::sized(80, 20), "Middle")
            .visible_when(clone!(more, move || more.get()))
            .shared();
        let bottom = Label::new(Rect::sized(80, 20), "Bottom").shared();
        let mut root = Column::new()
            .with_spacing(4)
            .with_align(Align::Start)
            .add(top.clone())
            .add(middle.clone())
            .add(bottom.clone());
        let mock = MockBackend::new(100, 100);
        mock.render(&mut root);
        assert!(!middle.is_visible());
        assert_eq!(bottom.bounds().y, 24);

        more.set(true);
        mock.dispatch(&mut root, &Event::Tick);
        assert!(middle.is_visible());
        assert_eq!(middle.bounds().y, 24);
        assert_eq!(bottom.bounds().y, 48);

        // A form's group hides its rows, captions and all.
        let two = TextInput::fit(5).shared();
        let three = TextInput::fit(5).shared();
        let form = Form::new()
            .row("&One:", TextInput::fit(5))
            .visible_group(clone!(more, move || more.get()), |form| {
                form.row("&Two:", two.clone())
            })
            .row("T&hree:", three.clone());
        let mut root = Column::new().with_align(Align::Start).add(form);
        mock.render(&mut root);
        let two_at = two.bounds().y;
        assert!(three.bounds().y > two_at);
        more.set(false);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(three.bounds().y, two_at, "the rows below close up");
        assert!(!two.with(TextInput::is_focused));
        // Alt+W, the hidden row's mnemonic, doesn't reach its field.
        mock.keystroke(
            &mut root,
            Key::Char('w'),
            Modifiers {
                alt: true,
                ..Modifiers::default()
            },
        );
        assert!(!two.with(TextInput::is_focused));
    }

    #[test]
    fn a_hidden_child_catches_no_clicks_where_it_was() {
        let shown = shared(true);
        let clicks = shared(0);
        let mut root = Row::new()
            .add_fill(
                Button::new(Rect::sized(50, 20), "Wide")
                    .on_click(clone!(clicks, move |_, _| { clicks.update(|c| *c += 1) })),
            )
            .add(
                Label::new(Rect::sized(50, 20), "Side")
                    .visible_when(clone!(shown, move || shown.get())),
            );
        let mock = MockBackend::new(100, 20);
        mock.render(&mut root);
        shown.set(false);
        mock.dispatch(&mut root, &Event::Tick);
        // Where the label was, the button is now.
        let pos = Point::new(75, 10);
        for event in [
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            mock.dispatch(&mut root, &event);
        }
        assert_eq!(clicks.get(), 1);
    }

    #[test]
    fn a_row_tells_a_child_the_pointer_left_it() {
        let left = shared(0);
        struct Hover(Rect, Shared<i32>);
        impl Widget for Hover {
            fn bounds(&self) -> Rect {
                self.0
            }
            fn layout(&mut self, bounds: Rect) {
                self.0 = bounds;
            }
            fn paint(&mut self, _: &mut crate::Painter, _: &Theme) {}
            fn event(&mut self, event: &Event, _: &mut EventCtx) {
                if matches!(event, Event::PointerLeave) {
                    self.1.update(|n| *n += 1);
                }
            }
        }
        let mut root = Row::new()
            .add(Hover(Rect::sized(50, 20), left.clone()))
            .add(Label::new(Rect::sized(50, 20), "Other"));
        let mock = MockBackend::new(100, 20);
        mock.render(&mut root);
        let to = |x| Event::PointerMove {
            pos: Point::new(x, 10),
        };
        mock.dispatch(&mut root, &to(10));
        mock.dispatch(&mut root, &to(20));
        assert_eq!(left.get(), 0);
        mock.dispatch(&mut root, &to(70));
        assert_eq!(left.get(), 1);
    }

    #[test]
    fn a_wrapped_widget_is_reached_as_if_it_were_the_wrapper() {
        let mut field = TextInput::fit(8)
            .with_text("Ada")
            .update_with(|_, _| {})
            .visible_when(|| true);
        assert_eq!(field.text(), "Ada");
        field.set_text("Grace");
        assert_eq!(field.widget().text(), "Grace");
    }

    #[test]
    fn one_wrapper_keeps_a_widget_in_step_however_many_ways() {
        let name = shared(String::new());
        let active = shared(false);
        let shown = shared(true);
        let commits = shared(0);
        // Bound, enabled, shown, heard committing: still one `Updating`.
        let field: Updating<TextInput> = TextInput::fit(8)
            .bind(&name, |n| n)
            .enabled_when(clone!(active, move || active.get()))
            .visible_when(clone!(shown, move || shown.get()))
            .on_commit(clone!(commits, move |_| commits.update(|c| *c += 1)));
        let field = field.shared();
        let mut root = Column::new()
            .with_align(Align::Start)
            .add(field.clone())
            .add(TextInput::fit(8));
        let mock = MockBackend::new(100, 60);
        mock.render(&mut root);
        assert!(!field.with(|f| f.is_enabled()));

        active.set(true);
        mock.dispatch(&mut root, &Event::Tick);
        assert!(field.with(|f| f.is_enabled()));
        root.focus_first();
        mock.type_text(&mut root, "Ada");
        assert_eq!(name.get(), "Ada");
        assert_eq!(commits.get(), 0, "still editing");
        mock.keystroke(&mut root, Key::Named(NamedKey::Tab), Modifiers::default());
        assert_eq!(commits.get(), 1, "the focus left the field");

        name.set("Grace".into());
        shown.set(false);
        mock.dispatch(&mut root, &Event::Tick);
        assert!(!field.is_visible());
        assert_eq!(field.with(|f| f.text()), "Grace");
    }

    #[test]
    fn a_commit_is_heard_once_an_edit_ends() {
        #[derive(Clone, Default)]
        struct Draft {
            name: String,
            tls: bool,
        }
        let draft = shared(Draft::default());
        let commits = shared(Vec::new());
        let mut root = Form::new()
            .row("&Name:", TextInput::fit(12).bind(&draft, |d| &mut d.name))
            .unlabeled(Checkbox::fit("&TLS").bind(&draft, |d| &mut d.tls))
            .on_commit(clone!(draft, commits, move |_| {
                let name = draft.with(|d| d.name.clone());
                commits.update(move |c| c.push(name));
            }));
        let mock = MockBackend::new(300, 100);
        mock.render(&mut root);
        root.focus_first();

        // Typing writes the model a key at a time, but is one edit…
        for ch in "Ada".chars() {
            mock.dispatch(
                &mut root,
                &Event::Char {
                    ch,
                    modifiers: Modifiers::default(),
                },
            );
        }
        assert_eq!(draft.with(|d| d.name.clone()), "Ada");
        assert!(commits.with(Vec::is_empty));

        // …which ends as the focus leaves the field.
        mock.keystroke(&mut root, Key::Named(NamedKey::Tab), Modifiers::default());
        assert_eq!(commits.get(), ["Ada"]);

        // A checkbox is done as soon as it is toggled.
        mock.keystroke(&mut root, Key::Named(NamedKey::Space), Modifiers::default());
        assert!(draft.with(|d| d.tls));
        assert_eq!(commits.with(Vec::len), 2);

        // Moving the focus without editing commits nothing.
        mock.keystroke(&mut root, Key::Named(NamedKey::Tab), Modifiers::default());
        assert_eq!(commits.with(Vec::len), 2);
    }

    /// What the runtime says — what the focused widget can do, whether a
    /// dialog is open — is followed like a `Shared`, beside one.
    #[test]
    fn a_closure_follows_what_the_runtime_says() {
        let selected = shared(true);
        let delete = crate::Button::fit("Delete")
            .enabled_when(clone!(selected, move || {
                selected.get() && !crate::focused_edits().takes_text()
            }))
            .shared();
        let title = Label::from(clone!(selected, move || {
            selected.get();
            assert_eq!(
                crate::dialogs::any_open(),
                crate::dialogs::top_title().is_some()
            );
            crate::dialogs::top_title().unwrap_or("none".into())
        }))
        .shared();
        let mut root = Column::new()
            .add(Checkbox::fit("First"))
            .add(TextInput::fit(8))
            .add(delete.clone())
            .add(title.clone());
        let mock = MockBackend::new(200, 120);
        mock.render(&mut root);
        root.focus_first();
        for _ in 0..3 {
            mock.dispatch(&mut root, &Event::Tick);
        }
        assert!(delete.with(|d| d.is_enabled()));
        let tab = |root: &mut Column| {
            mock.keystroke(root, Key::Named(NamedKey::Tab), Modifiers::default());
        };
        tab(&mut root);
        assert!(!delete.with(|d| d.is_enabled()), "the field takes text");
        root.focus_first();
        mock.dispatch(&mut root, &Event::Tick);
        assert!(delete.with(|d| d.is_enabled()), "the checkbox doesn't");

        assert_eq!(title.with(|t| t.text().to_string()), "none");
        let dialog = crate::dialogs::show_info("Outer", "Hello");
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(title.with(|t| t.text().to_string()), "Outer");
        dialog.close();
        mock.dispatch(&mut root, &Event::Tick);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(title.with(|t| t.text().to_string()), "none");
    }

    #[test]
    fn update_with_runs_after_an_event_elsewhere_in_the_tree() {
        let armed = shared(false);
        let check = Checkbox::new(Rect::new(0, 0, 100, 20), "Armed")
            .on_toggle(clone!(armed, move |_, _, on| armed.set(on)));
        let launch = Button::new(Rect::new(0, 30, 100, 24), "Launch")
            .with_enabled(false)
            .update_with(clone!(armed, move |b, _| b.set_enabled(armed.get())))
            .shared();
        let mut root = Container::new(100, 60).add(check).add(launch.clone());

        let mock = MockBackend::new(100, 60);
        mock.render(&mut root);
        assert!(!launch.with(|l| l.widget().is_enabled()));
        for event in [
            Event::PointerDown {
                pos: Point::new(5, 5),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos: Point::new(5, 5),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            mock.dispatch(&mut root, &event);
        }
        assert!(armed.get());
        assert!(launch.with(|l| l.widget().is_enabled()));
    }

    fn press(mock: &MockBackend, root: &mut impl Widget, pos: Point) {
        for event in [
            Event::PointerDown {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            mock.dispatch(root, &event);
        }
    }

    /// A button that counts how often its `update_with` closure ran, and a
    /// checkbox beside it that sets `armed`.
    fn counted(
        update: impl Fn(&mut Button, &Shared<bool>) + 'static,
    ) -> (Container, Shared<bool>, Shared<u32>) {
        let armed = shared(false);
        let runs = shared(0);
        let check = Checkbox::new(Rect::new(0, 0, 100, 20), "Armed")
            .on_toggle(clone!(armed, move |_, _, on| armed.set(on)));
        let launch = Button::new(Rect::new(0, 30, 100, 24), "Launch").update_with(clone!(
            armed,
            runs,
            move |b, _| {
                runs.update(|r| *r += 1);
                update(b, &armed);
            }
        ));
        let quiet = Label::new(Rect::new(0, 60, 100, 16), "quiet");
        let root = Container::new(100, 80).add(check).add(launch).add(quiet);
        (root, armed, runs)
    }

    #[test]
    fn update_with_skips_an_event_that_changes_nothing_it_read() {
        let (mut root, _armed, runs) = counted(|b, armed| b.set_enabled(armed.get()));
        let mock = MockBackend::new(100, 80);
        mock.render(&mut root);
        mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(5, 5),
            },
        );
        let after_first = runs.get();
        assert!(after_first >= 1);

        // On the label: nothing the closure read changes.
        mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(5, 65),
            },
        );
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(runs.get(), after_first);

        // Ticking the checkbox changes `armed`.
        press(&mock, &mut root, Point::new(5, 5));
        assert!(runs.get() > after_first);
    }

    #[test]
    fn update_with_runs_when_its_own_widget_gets_an_event() {
        let (mut root, _armed, runs) = counted(|b, armed| b.set_enabled(armed.get()));
        let mock = MockBackend::new(100, 80);
        mock.render(&mut root);
        mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(5, 65),
            },
        );
        let before = runs.get();
        mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(5, 40),
            },
        );
        assert_eq!(runs.get(), before + 1);
    }

    #[test]
    fn update_with_that_reads_no_shared_value_runs_after_every_event() {
        let (mut root, _armed, runs) = counted(|b, _| b.set_enabled(true));
        let mock = MockBackend::new(100, 80);
        mock.render(&mut root);
        mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(5, 65),
            },
        );
        let before = runs.get();
        mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(6, 65),
            },
        );
        assert_eq!(runs.get(), before + 1);
    }

    /// Paints `count` filled squares.
    struct Squares {
        count: Shared<u32>,
    }

    impl Widget for Squares {
        fn bounds(&self) -> Rect {
            Rect::new(0, 30, 100, 20)
        }
        fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
            for i in 0..self.count.get() as i32 {
                painter.fill_rect(Rect::new(i * 12, 30, 10, 10), theme.text);
            }
        }
    }

    fn squares() -> (Container, Shared<u32>) {
        let count = shared(0);
        let add = Button::new(Rect::new(0, 0, 100, 24), "Add")
            .on_click(clone!(count, move |_, _| count.update(|c| *c += 1)));
        let squares = Squares {
            count: count.clone(),
        };
        let root = Container::new(100, 60)
            .add(add)
            .add(squares.repaint_on_change());
        (root, count)
    }

    #[test]
    fn repaint_on_change_repaints_the_widget_once_what_it_painted_from_changed() {
        let (mut root, count) = squares();
        let mock = MockBackend::new(100, 60).with_damage_check(true);
        mock.render(&mut root);
        mock.dispatch(
            &mut root,
            &Event::PointerDown {
                pos: Point::new(5, 5),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
        let release = mock.dispatch(
            &mut root,
            &Event::PointerUp {
                pos: Point::new(5, 5),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(count.get(), 1);
        // The button that rose and the squares, not the whole window — and
        // the damage check finds nothing stale.
        assert!(!release.damage.is_full());
        assert!(release.damage.intersects(Rect::new(0, 30, 100, 20)));
    }

    #[test]
    fn repaint_on_change_leaves_the_widget_be_when_nothing_it_read_changed() {
        let (mut root, _) = squares();
        let mock = MockBackend::new(100, 60).with_damage_check(true);
        mock.render(&mut root);
        let moved = mock.dispatch(
            &mut root,
            &Event::PointerMove {
                pos: Point::new(5, 55),
            },
        );
        assert!(!moved.damage.intersects(Rect::new(0, 30, 100, 20)));
    }
}
