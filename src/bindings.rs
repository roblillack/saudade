//! Two-way bindings between controls and a [`Shared`] model.
//!
//! A control that edits one value — a text field its text, a checkbox whether
//! it is checked — is a [`ValueWidget`], and every `ValueWidget` binds to a
//! field of a model the same way:
//!
//! ```
//! # use saudade::*;
//! #[derive(Clone, Default)]
//! struct Account {
//!     server: String,
//!     port: u16,
//!     tls: bool,
//! }
//!
//! let draft = shared(Account::default());
//! let form = Form::new()
//!     // A field of the value's own type: a projection to it.
//!     .row("&Server:", TextInput::fit(24).bind(&draft, |a| &mut a.server))
//!     // A number of another type than the field's own `f64`:
//!     .row("&Port:", NumberInput::fit(5).typed::<u16>().bind(&draft, |a| &mut a.port))
//!     .unlabeled(Checkbox::fit("Use &TLS").bind(&draft, |a| &mut a.tls));
//! # let _ = form;
//! ```
//!
//! A bound control starts out showing the model, writes what the user changes
//! back into it, and shows the model anew whenever something else changes it
//! — another control bound to the same field, a handler, a dialog. It leaves
//! a control alone while the user is busy with it (typing in a focused field,
//! dragging a slider, choosing from an open list), so editing is never
//! clobbered. Enter ends the edit of a one-line field as the focus leaving it
//! does: a field a default button empties as Enter presses it shows empty.
//!
//! The built-in controls are `ValueWidget`s — [`TextInput`] and
//! [`TextEditor`] (`String`), [`Checkbox`] (`bool`), [`Slider`] (`i32`),
//! [`NumberInput`] (`f64`), [`Dropdown`] and [`ButtonGroup`] (the index of
//! the choice, `usize`) — and an app's own control becomes one by saying how
//! to read, write and watch its value: it then binds like the others.

use std::cell::RefCell;
use std::marker::PhantomData;
use std::ops::RangeInclusive;
use std::rc::Rc;

use crate::event::EventCtx;
use crate::redraw::Redraw;
use crate::shared::{Shared, track};
use crate::widget::Widget;
use crate::widget_ext::{Updating, WidgetExt};
use crate::widgets::{
    ButtonGroup, Checkbox, Dropdown, NumberFormat, NumberInput, Slider, TextEditor, TextInput,
};

/// A control that edits one value, which can be [bound](Self::bind) to a
/// field of a [`Shared`] model.
///
/// An app's own control implements the four methods and gets
/// [`bind`](Self::bind) and [`bind_with`](Self::bind_with) with them:
///
/// ```
/// # use saudade::*;
/// /// A control picking one of a few colors, of the app's own.
/// struct Swatch {
///     color: usize,
///     on_pick: Handlers<usize>,
///     rect: Rect,
/// }
///
/// impl Widget for Swatch {
///     fn bounds(&self) -> Rect { self.rect }
///     fn paint(&mut self, _: &mut Painter, _: &Theme) {}
///     // …tells `on_pick` when the user picks a color: `on_pick.emit(ctx, &i)`.
/// }
///
/// impl ValueWidget for Swatch {
///     type Value = usize;
///     fn value(&self) -> usize { self.color }
///     fn set_value(&mut self, color: usize) { self.color = color; }
///     fn on_edit(mut self, handler: impl FnMut(&mut EventCtx, &usize) + 'static) -> Self {
///         self.on_pick.push(handler);
///         self
///     }
/// }
///
/// #[derive(Clone, Default)]
/// struct Style { color: usize }
/// let style = shared(Style::default());
/// let swatch = Swatch { color: 0, on_pick: Handlers::new(), rect: Rect::sized(40, 20) }
///     .bind(&style, |s| &mut s.color);
/// # let _ = swatch;
/// ```
pub trait ValueWidget: Widget + Sized + 'static {
    /// What the control edits.
    type Value: Clone + PartialEq + 'static;

    /// The value the control shows.
    fn value(&self) -> Self::Value;

    /// Show `value`, as a change made by the program rather than the user:
    /// no [`on_edit`](Self::on_edit) handler runs for it.
    fn set_value(&mut self, value: Self::Value);

    /// Run `handler` with the new value whenever the user changes it, after
    /// any handler the control had for that already.
    ///
    /// Unlike the controls' own `on_change` handlers, which are handed the
    /// control first to change it with, an `on_edit` handler is handed just
    /// the value — by reference, as a value may be a `String` or an app's own
    /// type — since what hears it is a model, not the control: a
    /// [binding](Self::bind), or [`Handlers`] of the control's own.
    fn on_edit(self, handler: impl FnMut(&mut EventCtx, &Self::Value) + 'static) -> Self;

    /// Whether the user is in the middle of changing the value — typing in
    /// the focused field, dragging the slider, choosing from an open list —
    /// which a change to the model doesn't interrupt. `false` by default.
    ///
    /// A control made of a [`TextInput`] or a [`NumberInput`] asks that one,
    /// for which Enter ends the edit: `ValueWidget::is_editing(&self.field)`.
    fn is_editing(&self) -> bool {
        false
    }

    /// Bind the control to the field of `model` that `field` projects to:
    /// it shows the field, writes the user's changes into it, and shows it
    /// anew when something else changes it.
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Default)]
    /// struct Contact { name: String, favorite: bool }
    ///
    /// let draft = shared(Contact::default());
    /// let name = TextInput::fit(24).bind(&draft, |c| &mut c.name);
    /// let favorite = Checkbox::fit("&Favorite").bind(&draft, |c| &mut c.favorite);
    ///
    /// // A model that is the value itself:
    /// let volume = shared(50);
    /// let slider = Slider::fit(0, 100).bind(&volume, |v| v);
    /// # let _ = (name, favorite, slider);
    /// ```
    ///
    /// The field is of the control's own type: an `f64` for a [`NumberInput`],
    /// an `i32` for a [`Slider`]. For a number of another type — the compiler
    /// says "expected `&mut f64`, found `&mut u16`" — call
    /// [`typed`](Self::typed) first:
    ///
    /// ```
    /// # use saudade::*;
    /// let port = shared(993u16);
    /// let field = NumberInput::fit(5).typed().bind(&port, |p| p);
    /// # let _ = field;
    /// ```
    fn bind<M: 'static>(
        self,
        model: &Shared<M>,
        field: impl Fn(&mut M) -> &mut Self::Value + 'static,
    ) -> Updating<Self> {
        let field = Rc::new(field);
        let read = field.clone();
        let (read_model, write_model) = (model.clone(), model.clone());
        self.bind_fn(
            move || read_model.read_through(|m| read(m).clone()),
            move |value| {
                let field = field.clone();
                write_model.update(move |m| *field(m) = value);
            },
        )
    }

    /// Bind the control to `model` through `get`, which reads the value off
    /// the model, and `set`, which writes the user's changes back — for a
    /// value worked out from several fields, or text that has to parse
    /// before it is kept (`set` just leaves the model alone when it
    /// doesn't). A number of another type than the control's binds with
    /// [`typed`](Self::typed), and an enum with `with_choices` (see
    /// [`Choice`]), each with plain [`bind`](Self::bind).
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone)]
    /// struct Shadow { color: u32, opacity: f32 }
    ///
    /// let shadow = shared(Shadow { color: 0x808080, opacity: 0.5 });
    /// let hex = TextInput::fit(7).bind_with(
    ///     &shadow,
    ///     |s| format!("#{:06x}", s.color),
    ///     |s, text| {
    ///         if let Ok(c) = u32::from_str_radix(text.trim_start_matches('#'), 16) {
    ///             s.color = c;
    ///         }
    ///     },
    /// );
    /// // Visible while it isn't fully transparent.
    /// let visible = Checkbox::fit("&Visible").bind_with(
    ///     &shadow,
    ///     |s| s.opacity > 0.0,
    ///     |s, on| s.opacity = if on { 1.0 } else { 0.0 },
    /// );
    /// # let _ = (hex, visible);
    /// ```
    fn bind_with<M: 'static>(
        self,
        model: &Shared<M>,
        mut get: impl FnMut(&M) -> Self::Value + 'static,
        set: impl FnMut(&mut M, Self::Value) + 'static,
    ) -> Updating<Self> {
        let set = Rc::new(RefCell::new(set));
        let (read_model, write_model) = (model.clone(), model.clone());
        self.bind_fn(
            move || read_model.with(|m| get(m)),
            move |value| {
                let set = set.clone();
                write_model.update(move |m| (set.borrow_mut())(m, value));
            },
        )
    }

    /// Bind the control to a value that `get` reads and `set` writes, kept
    /// wherever the app keeps it — in its own `RefCell`s, behind methods of
    /// its model — rather than in a [`Shared`]: the control shows what `get`
    /// reads, hands what the user changes to `set`, and shows `get` anew when
    /// what it read has changed. [`bind`](Self::bind) and
    /// [`bind_with`](Self::bind_with) are this for a `Shared` model.
    ///
    /// "What it read" is the [`Shared`] values and the
    /// [`Revision`](crate::Revision)s `get` reads: a model of the app's own
    /// tracks a `Revision` where it is read and touches it where it changes,
    /// so the control follows it.
    ///
    /// ```
    /// # use saudade::*;
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    ///
    /// #[derive(Default)]
    /// struct Page {
    ///     title: RefCell<String>,
    ///     changed: Revision,
    /// }
    ///
    /// impl Page {
    ///     fn title(&self) -> String {
    ///         self.changed.track();
    ///         self.title.borrow().clone()
    ///     }
    ///     fn set_title(&self, title: String) {
    ///         *self.title.borrow_mut() = title;
    ///         self.changed.touch();
    ///     }
    /// }
    ///
    /// let page = Rc::new(Page::default());
    /// let title = TextInput::fit(24).bind_fn(
    ///     clone!(page, move || page.title()),
    ///     clone!(page, move |title| page.set_title(title)),
    /// );
    /// # let _ = title;
    /// ```
    fn bind_fn(
        self,
        get: impl FnMut() -> Self::Value + 'static,
        set: impl FnMut(Self::Value) + 'static,
    ) -> Updating<Self> {
        bind_to(self, get, set)
    }

    /// Bind the control to a value of `state` — an `Rc` of the app's own
    /// model, a tuple of the model and an id — that `get` reads off it and
    /// `set` writes the user's changes into: [`bind_fn`](Self::bind_fn)
    /// with both closures handed `state`, so one clone of it serves both
    /// directions, without a [`clone!`](crate::clone) for each.
    ///
    /// ```
    /// # use saudade::*;
    /// use std::cell::RefCell;
    /// use std::rc::Rc;
    ///
    /// #[derive(Default)]
    /// struct Slide {
    ///     titles: RefCell<Vec<String>>,
    ///     changed: Revision,
    /// }
    ///
    /// impl Slide {
    ///     fn title(&self, i: usize) -> String {
    ///         self.changed.track();
    ///         self.titles.borrow()[i].clone()
    ///     }
    ///     fn set_title(&self, i: usize, title: String) {
    ///         self.titles.borrow_mut()[i] = title;
    ///         self.changed.touch();
    ///     }
    /// }
    ///
    /// let slide = Rc::new(Slide::default());
    /// slide.titles.borrow_mut().push("Hello".into());
    /// let title = TextInput::fit(24).bind_on(
    ///     &(slide.clone(), 0),
    ///     |(slide, i)| slide.title(*i),
    ///     |(slide, i), title| slide.set_title(*i, title),
    /// );
    /// # let _ = title;
    /// ```
    fn bind_on<S: Clone + 'static>(
        self,
        state: &S,
        mut get: impl FnMut(&S) -> Self::Value + 'static,
        mut set: impl FnMut(&S, Self::Value) + 'static,
    ) -> Updating<Self> {
        let (read, write) = (state.clone(), state.clone());
        self.bind_fn(move || get(&read), move |value| set(&write, value))
    }

    /// The control, editing a number of type `N` — an `f32`, a `u8`, a
    /// `u16` port — rather than its own: a [`NumberInput`] edits an `f64`,
    /// a [`Slider`] an `i32`. The value is converted to the control's type
    /// to be shown, and the user's changes back to `N`, rounded to a whole
    /// number for an integer type and kept to its range. Bound, it binds to
    /// a field of type `N` with any of the `bind` methods. The controls'
    /// builder methods can come before it or after it, where they take their
    /// numbers as an `N`:
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, Default)]
    /// struct Account { port: u16, timeout: f32 }
    ///
    /// let draft = shared(Account { port: 993, timeout: 2.5 });
    /// let port = NumberInput::fit(5).typed::<u16>().with_range(1..=65535).bind(&draft, |a| &mut a.port);
    /// let timeout = NumberInput::fit(4).with_precision(1).typed().bind(&draft, |a| &mut a.timeout);
    /// # let _ = (port, timeout);
    /// ```
    fn typed<N: Number>(self) -> Typed<Self, N>
    where
        Self::Value: Number,
    {
        Typed {
            widget: self,
            number: PhantomData,
        }
    }
}

/// One of [`Handlers`].
type Handler<V> = Box<dyn FnMut(&mut EventCtx, &V)>;

/// The handlers a control runs when the user changes its value: what its
/// [`on_edit`](ValueWidget::on_edit) adds to, and what it
/// [emits](Self::emit) the new value to.
///
/// ```
/// # use saudade::*;
/// /// A control of the app's own, picking one of a few sizes.
/// struct SizePicker {
///     size: u32,
///     on_pick: Handlers<u32>,
///     rect: Rect,
/// }
///
/// impl SizePicker {
///     /// The user picked `size`: show it, and tell the handlers.
///     fn pick(&mut self, size: u32, ctx: &mut EventCtx) {
///         self.size = size;
///         self.on_pick.emit(ctx, &size);
///     }
/// }
///
/// impl ValueWidget for SizePicker {
///     type Value = u32;
///     fn value(&self) -> u32 { self.size }
///     fn set_value(&mut self, size: u32) { self.size = size; }
///     fn on_edit(mut self, handler: impl FnMut(&mut EventCtx, &u32) + 'static) -> Self {
///         self.on_pick.push(handler);
///         self
///     }
/// }
/// # impl Widget for SizePicker {
/// #     fn bounds(&self) -> Rect { self.rect }
/// #     fn paint(&mut self, _: &mut Painter, _: &Theme) {}
/// # }
/// ```
pub struct Handlers<V> {
    handlers: Vec<Handler<V>>,
}

impl<V> Handlers<V> {
    /// No handlers yet.
    pub fn new() -> Self {
        Self {
            handlers: Vec::new(),
        }
    }

    /// Run `handler` with each value [emitted](Self::emit), after the
    /// handlers there are already.
    pub fn push(&mut self, handler: impl FnMut(&mut EventCtx, &V) + 'static) {
        self.handlers.push(Box::new(handler));
    }

    /// Tell every handler of `value`, the one the user changed the control
    /// to, in the order they were added — and the runtime that the app's
    /// handlers ran (see [`EventCtx::note_handler_ran`]).
    pub fn emit(&mut self, ctx: &mut EventCtx, value: &V) {
        for handler in &mut self.handlers {
            handler(ctx, value);
        }
        if !self.handlers.is_empty() {
            ctx.note_handler_ran();
        }
    }

    /// Forget every handler: for a setter that puts a handler in place of
    /// the ones before, as `clear` and then [`push`](Self::push).
    pub fn clear(&mut self) {
        self.handlers.clear();
    }

    /// Whether there are no handlers.
    pub fn is_empty(&self) -> bool {
        self.handlers.is_empty()
    }
}

impl<V> Default for Handlers<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> std::fmt::Debug for Handlers<V> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Handlers")
            .field("len", &self.handlers.len())
            .finish()
    }
}

/// A primitive number a numeric control can edit as [`Typed`]: every
/// integer and float type.
pub trait Number: Copy + PartialEq + 'static {
    /// The number as an `f64`.
    fn to_f64(self) -> f64;

    /// `value` as this type: rounded to the nearest whole number for an
    /// integer type, and kept to the type's range (a NaN is 0).
    fn from_f64(value: f64) -> Self;
}

macro_rules! impl_number {
    (int: $($t:ty),*) => {$(
        impl Number for $t {
            fn to_f64(self) -> f64 {
                self as f64
            }
            fn from_f64(value: f64) -> Self {
                // `as` saturates at the type's ends, and makes a NaN 0.
                value.round() as $t
            }
        }
    )*};
    (float: $($t:ty),*) => {$(
        impl Number for $t {
            fn to_f64(self) -> f64 {
                self as f64
            }
            fn from_f64(value: f64) -> Self {
                value as $t
            }
        }
    )*};
}

impl_number!(int: i8, i16, i32, i64, isize, u8, u16, u32, u64, usize);
impl_number!(float: f32, f64);

/// A numeric control editing a number of another type than its own: see
/// [`ValueWidget::typed`].
pub struct Typed<W, N> {
    widget: W,
    number: PhantomData<fn() -> N>,
}

impl<W, N> Typed<W, N> {
    /// The control inside.
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// The control inside, to change.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<N: Number> Typed<NumberInput, N> {
    /// Keep the value within `range`, given in the field's type:
    /// `NumberInput::fit(5).typed::<u16>().with_range(1..=65535)`. See
    /// [`NumberInput::set_range`].
    pub fn with_range(mut self, range: RangeInclusive<N>) -> Self {
        let (min, max) = range.into_inner();
        self.widget.set_range(min.to_f64()..=max.to_f64());
        self
    }

    /// Step by `step`, given in the field's type. See
    /// [`NumberInput::set_step`].
    pub fn with_step(mut self, step: N) -> Self {
        self.widget.set_step(step.to_f64());
        self
    }

    /// Start out at `value`. See [`NumberInput::set_value`].
    pub fn with_value(mut self, value: N) -> Self {
        self.widget.set_value(value.to_f64());
        self
    }

    /// See [`NumberInput::set_unit`].
    pub fn with_unit(mut self, unit: impl Into<String>) -> Self {
        self.widget.set_unit(unit);
        self
    }

    /// See [`NumberInput::set_precision`].
    pub fn with_precision(mut self, decimals: usize) -> Self {
        self.widget.set_precision(decimals);
        self
    }

    /// See [`NumberInput::set_scale`].
    pub fn with_scale(mut self, scale: f64) -> Self {
        self.widget.set_scale(scale);
        self
    }

    /// See [`NumberInput::set_format`].
    pub fn with_format(mut self, format: NumberFormat) -> Self {
        self.widget.set_format(format);
        self
    }

    /// See [`NumberInput::set_enabled`].
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.widget.set_enabled(enabled);
        self
    }
}

impl<N: Number> Typed<Slider, N> {
    /// Step by `step` with the arrow keys, given in the slider's type. See
    /// [`Slider::with_step`].
    pub fn with_step(mut self, step: N) -> Self {
        self.widget = self.widget.with_step(i32::from_f64(step.to_f64()));
        self
    }

    /// Start out at `value`. See [`Slider::set_value`].
    pub fn with_value(mut self, value: N) -> Self {
        self.widget.set_value(i32::from_f64(value.to_f64()));
        self
    }

    /// See [`Slider::set_enabled`].
    pub fn with_enabled(mut self, enabled: bool) -> Self {
        self.widget.set_enabled(enabled);
        self
    }
}

impl<W, N> std::ops::Deref for Typed<W, N> {
    type Target = W;
    fn deref(&self) -> &W {
        &self.widget
    }
}

impl<W, N> std::ops::DerefMut for Typed<W, N> {
    fn deref_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<W: Widget, N> crate::decorator::Decorator for Typed<W, N> {
    type Inner = W;
    fn inner(&self) -> &W {
        &self.widget
    }
    fn inner_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<W, N> ValueWidget for Typed<W, N>
where
    W: ValueWidget,
    W::Value: Number,
    N: Number,
{
    type Value = N;

    fn value(&self) -> N {
        N::from_f64(self.widget.value().to_f64())
    }

    fn set_value(&mut self, value: N) {
        self.widget.set_value(W::Value::from_f64(value.to_f64()));
    }

    fn on_edit(self, mut handler: impl FnMut(&mut EventCtx, &N) + 'static) -> Self {
        Self {
            widget: self
                .widget
                .on_edit(move |cx, value| handler(cx, &N::from_f64(value.to_f64()))),
            number: PhantomData,
        }
    }

    fn is_editing(&self) -> bool {
        self.widget.is_editing()
    }
}

/// A control choosing one of a few values of the app's own type — an enum,
/// say — out of a [`Dropdown`] or a [`ButtonGroup`], which choose by index:
/// made by their `with_choices`, it [binds](ValueWidget::bind) to a field of
/// that type.
///
/// ```
/// # use saudade::*;
/// #[derive(Clone, Copy, PartialEq)]
/// enum Every { Minute, Quarter, Hour }
/// #[derive(Clone)]
/// struct Prefs { every: Every }
///
/// let prefs = shared(Prefs { every: Every::Quarter });
/// let every = Dropdown::fit()
///     .with_choices([
///         (Every::Minute, "minute"),
///         (Every::Quarter, "15 minutes"),
///         (Every::Hour, "hour"),
///     ])
///     .bind(&prefs, |p| &mut p.every);
/// # let _ = every;
/// ```
///
/// A value that isn't among the choices — a custom one, set elsewhere —
/// shows no choice: no button of the group pressed, nothing in the
/// dropdown. (A control of the app's own says how with
/// [`with_none`](Choice::with_none); without it, the control goes on
/// showing what it did.)
///
/// Choices that come and go are listed from a model with
/// [`Dropdown::with_choices_from`].
pub struct Choice<W, T> {
    widget: W,
    values: Rc<[T]>,
    /// The same, for the handlers of the control's edits.
    current: Rc<RefCell<Rc<[T]>>>,
    /// Shows no choice, for a value that isn't among them.
    none: Option<fn(&mut W)>,
    /// The value it was last given, if that isn't among them.
    missing: Option<T>,
    source: Option<ChoiceSource<W, T>>,
}

/// Lists the choices of a [`Choice`] anew if its model has changed.
type Refresh<W, T> = Box<dyn FnMut(&mut Choice<W, T>)>;

/// Lists the choices of a [`Choice`] from a model.
struct ChoiceSource<W, T> {
    refresh: Refresh<W, T>,
    redraw: Redraw,
}

impl<W: ValueWidget<Value = usize>, T: Clone + PartialEq + 'static> Choice<W, T> {
    /// `widget`, choosing by index, choosing `values` instead: the first
    /// value for its first item, and so on.
    ///
    /// # Panics
    ///
    /// If `values` is empty.
    pub fn new(widget: W, values: impl IntoIterator<Item = T>) -> Self {
        let values: Rc<[T]> = values.into_iter().collect();
        assert!(!values.is_empty(), "a Choice needs a value to choose");
        Self::with_values(widget, values)
    }

    fn with_values(widget: W, values: Rc<[T]>) -> Self {
        Self {
            widget,
            current: Rc::new(RefCell::new(values.clone())),
            values,
            none: None,
            missing: None,
            source: None,
        }
    }

    /// Show no choice with `none` for a value that isn't among the choices:
    /// for a control of the app's own, as a [`Dropdown`] and a
    /// [`ButtonGroup`] do by themselves.
    pub fn with_none(mut self, none: fn(&mut W)) -> Self {
        self.none = Some(none);
        self
    }

    /// The control inside, choosing by index.
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// The control inside, to change.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.widget
    }

    /// The values to choose from, in the order of the control's items.
    pub fn values(&self) -> &[T] {
        &self.values
    }
}

impl<W, T> std::ops::Deref for Choice<W, T> {
    type Target = W;
    fn deref(&self) -> &W {
        &self.widget
    }
}

impl<W, T> std::ops::DerefMut for Choice<W, T> {
    fn deref_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<W: Widget, T> crate::decorator::Decorator for Choice<W, T> {
    type Inner = W;
    fn inner(&self) -> &W {
        &self.widget
    }
    fn inner_mut(&mut self) -> &mut W {
        &mut self.widget
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        self.source.as_ref().map(|s| &s.redraw)
    }
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        if let Some(mut source) = self.source.take() {
            (source.refresh)(self);
            self.source = Some(source);
        }
    }
}

impl<W: ValueWidget<Value = usize>, T: Clone + PartialEq + 'static> ValueWidget for Choice<W, T> {
    type Value = T;

    fn value(&self) -> T {
        let index = self.widget.value();
        let value = self.values.get(index).or(self.values.last());
        value
            .or(self.missing.as_ref())
            .expect("a Choice without choices has the value it was given")
            .clone()
    }

    fn set_value(&mut self, value: T) {
        match self.values.iter().position(|v| *v == value) {
            Some(index) => {
                self.missing = None;
                self.widget.set_value(index);
            }
            None => {
                self.missing = Some(value);
                if let Some(none) = self.none {
                    none(&mut self.widget);
                }
            }
        }
    }

    fn on_edit(self, mut handler: impl FnMut(&mut EventCtx, &T) + 'static) -> Self {
        let current = self.current.clone();
        Self {
            widget: self.widget.on_edit(move |cx, index| {
                let values = current.borrow().clone();
                if let Some(value) = values.get(*index) {
                    handler(cx, value);
                }
            }),
            values: self.values,
            current: self.current,
            none: self.none,
            missing: self.missing,
            source: self.source,
        }
    }

    fn is_editing(&self) -> bool {
        self.widget.is_editing()
    }
}

impl Dropdown {
    /// List `choices` — each a value of the app's own and the label it shows
    /// as — to choose a value from rather than an index: see [`Choice`].
    ///
    /// # Panics
    ///
    /// If there are no choices.
    pub fn with_choices<T: Clone + PartialEq + 'static, S: Into<String>>(
        self,
        choices: impl IntoIterator<Item = (T, S)>,
    ) -> Choice<Dropdown, T> {
        let (values, labels): (Vec<T>, Vec<String>) =
            choices.into_iter().map(|(v, l)| (v, l.into())).unzip();
        Choice::new(self.with_items(labels), values).with_none(|d| d.set_selected(None))
    }

    /// List the choices `choices` makes from a model, as
    /// [`with_choices`](Self::with_choices) takes them, and list them anew
    /// once a [`Shared`] value (or a [`Revision`](crate::Revision)) `choices`
    /// read has changed. The value chosen stays chosen wherever it is in the
    /// list then; one that isn't among the choices shows no choice until it
    /// is.
    ///
    /// ```
    /// # use saudade::*;
    /// #[derive(Clone, PartialEq)]
    /// struct Id(u32);
    /// struct Calendar { id: Id, name: String }
    ///
    /// let calendars = shared(vec![Calendar { id: Id(7), name: "Home".into() }]);
    /// let chosen = shared(Id(7));
    /// let calendar = Dropdown::fit()
    ///     .with_choices_from(calendars.map(|all| {
    ///         all.iter().map(|c| (c.id.clone(), c.name.clone())).collect::<Vec<_>>()
    ///     }))
    ///     .bind(&chosen, |id| id);
    /// # let _ = calendar;
    /// ```
    ///
    /// There may be no choices for a time. The control then keeps the value
    /// it has; asking for its [`value`](ValueWidget::value) panics if it never
    /// had one, which a bound control always does.
    pub fn with_choices_from<T, S, I>(
        self,
        mut choices: impl FnMut() -> I + 'static,
    ) -> Choice<Dropdown, T>
    where
        T: Clone + PartialEq + 'static,
        S: Into<String>,
        I: IntoIterator<Item = (T, S)>,
    {
        let mut list = move || -> (Vec<T>, Vec<String>) {
            choices().into_iter().map(|(v, l)| (v, l.into())).unzip()
        };
        let ((values, labels), mut reads) = track(&mut list);
        let mut choice = Choice::with_values(self.with_items(labels), values.into())
            .with_none(|d| d.set_selected(None));
        choice.source = Some(ChoiceSource {
            refresh: Box::new(move |choice| {
                if !reads.changed() {
                    return;
                }
                let ((values, labels), read) = track(&mut list);
                reads = read;
                if values[..] != choice.values[..] || labels != choice.widget.items() {
                    choice.relist(values.into(), labels);
                }
            }),
            // Brought up to date after every event: see `on_update`.
            redraw: Redraw::polling(),
        });
        choice
    }
}

impl<T: Clone + PartialEq + 'static> Choice<Dropdown, T> {
    /// List `values` as `labels` instead, with the same value chosen.
    fn relist(&mut self, values: Rc<[T]>, labels: Vec<String>) {
        let chosen = self.widget.selected_index();
        let value = chosen
            .and_then(|i| self.values.get(i).cloned())
            .or(self.missing.take());
        self.current.replace(values.clone());
        self.values = values;
        self.widget.set_items(labels);
        match value {
            Some(value) => self.set_value(value),
            None => self.widget.set_selected(None),
        }
    }
}

impl ButtonGroup {
    /// A button for each of `choices` — each a value of the app's own and the
    /// button: its label, or a [`GroupButton`](crate::GroupButton) with an
    /// icon — to choose a value from rather than an index: see [`Choice`].
    ///
    /// # Panics
    ///
    /// If there are no choices.
    pub fn with_choices<T: Clone + PartialEq + 'static, B: Into<crate::GroupButton>>(
        self,
        choices: impl IntoIterator<Item = (T, B)>,
    ) -> Choice<ButtonGroup, T> {
        let (values, buttons): (Vec<T>, Vec<crate::GroupButton>) =
            choices.into_iter().map(|(v, b)| (v, b.into())).unzip();
        Choice::new(self.with_buttons(buttons), values).with_none(|g| g.set_selected(None))
    }
}

/// Show what `read` reads, now and whenever what it read changes while the
/// user isn't busy with the widget, and `write` what the user changes; note
/// a commit once the user is done changing it.
fn bind_to<W: ValueWidget>(
    mut widget: W,
    mut read: impl FnMut() -> W::Value + 'static,
    mut write: impl FnMut(W::Value) + 'static,
) -> Updating<W> {
    let target = read();
    // What the control was last told to show, until the user changes it: it
    // may not be what its `value` says, as a `Choice` shows a value that is
    // none of its choices as no choice, but still has a value.
    let told = Rc::new(RefCell::new(Some(target.clone())));
    widget.set_value(target);
    // Whether the user changed the value since their last edit ended: once
    // they are done with the control, the edit is committed.
    let edited = Rc::new(std::cell::Cell::new(false));
    let (edits, chosen) = (edited.clone(), told.clone());
    widget
        .on_edit(move |_, value| {
            edits.set(true);
            chosen.replace(None);
            write(value.clone());
        })
        .update_with(move |widget, ctx| {
            let editing = widget.is_editing();
            let target = read();
            let told_other = |told: &Option<W::Value>| told.as_ref().is_some_and(|t| *t != target);
            if !editing && (widget.value() != target || told_other(&told.borrow())) {
                told.replace(Some(target.clone()));
                widget.set_value(target);
            }
            if !editing && edited.replace(false) {
                ctx.note_commit();
            }
        })
}

impl ValueWidget for TextInput {
    type Value = String;

    fn value(&self) -> String {
        self.text()
    }

    fn set_value(&mut self, value: String) {
        self.set_text(&value);
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &String) + 'static) -> Self {
        let mut before = self.take_on_change();
        self.on_change(move |w, cx, text| {
            if let Some(before) = before.as_mut() {
                before(w, cx, text);
            }
            handler(cx, &text.to_owned());
        })
    }

    fn is_editing(&self) -> bool {
        TextInput::is_editing(self)
    }
}

impl ValueWidget for TextEditor {
    type Value = String;

    fn value(&self) -> String {
        self.text()
    }

    fn set_value(&mut self, value: String) {
        self.set_text(&value);
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &String) + 'static) -> Self {
        let mut before = self.take_on_change();
        self.on_change(move |w, cx| {
            if let Some(before) = before.as_mut() {
                before(w, cx);
            }
            handler(cx, &w.text());
        })
    }

    fn is_editing(&self) -> bool {
        self.is_focused()
    }
}

impl ValueWidget for Checkbox {
    type Value = bool;

    fn value(&self) -> bool {
        self.is_checked()
    }

    fn set_value(&mut self, value: bool) {
        self.set_checked(value);
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &bool) + 'static) -> Self {
        let mut before = self.take_on_toggle();
        self.on_toggle(move |w, cx, checked| {
            if let Some(before) = before.as_mut() {
                before(w, cx, checked);
            }
            handler(cx, &checked);
        })
    }
}

impl ValueWidget for Slider {
    type Value = i32;

    fn value(&self) -> i32 {
        Slider::value(self)
    }

    fn set_value(&mut self, value: i32) {
        Slider::set_value(self, value);
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &i32) + 'static) -> Self {
        let mut before = self.take_on_change();
        self.on_change(move |w, cx, value| {
            if let Some(before) = before.as_mut() {
                before(w, cx, value);
            }
            handler(cx, &value);
        })
    }

    fn is_editing(&self) -> bool {
        self.captures_pointer()
    }
}

impl ValueWidget for NumberInput {
    type Value = f64;

    fn value(&self) -> f64 {
        NumberInput::value(self)
    }

    fn set_value(&mut self, value: f64) {
        NumberInput::set_value(self, value);
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &f64) + 'static) -> Self {
        let mut before = self.take_on_change();
        self.on_change(move |w, cx, value| {
            if let Some(before) = before.as_mut() {
                before(w, cx, value);
            }
            handler(cx, &value);
        })
    }

    fn is_editing(&self) -> bool {
        NumberInput::is_editing(self)
    }
}

impl ValueWidget for Dropdown {
    /// The index of the choice; the first if none is chosen.
    type Value = usize;

    fn value(&self) -> usize {
        self.selected_index().unwrap_or(0)
    }

    fn set_value(&mut self, value: usize) {
        self.set_selected(Some(value));
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &usize) + 'static) -> Self {
        let mut before = self.take_on_change();
        self.on_change(move |w, cx, index| {
            if let Some(before) = before.as_mut() {
                before(w, cx, index);
            }
            handler(cx, &index);
        })
    }

    fn is_editing(&self) -> bool {
        self.is_open()
    }
}

impl ValueWidget for ButtonGroup {
    /// The index of the chosen button; the first if none is.
    type Value = usize;

    fn value(&self) -> usize {
        self.selected().unwrap_or(0)
    }

    fn set_value(&mut self, value: usize) {
        self.set_selected(Some(value));
    }

    fn on_edit(mut self, mut handler: impl FnMut(&mut EventCtx, &usize) + 'static) -> Self {
        let mut before = self.take_on_change();
        self.on_change(move |w, cx, index| {
            if let Some(before) = before.as_mut() {
                before(w, cx, index);
            }
            handler(cx, &index);
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{Event, Key, Modifiers, NamedKey};
    use crate::mock::MockBackend;
    use crate::shared::shared;
    use crate::widgets::{Column, Form};
    use crate::{ButtonGroup, Dropdown};

    #[derive(Clone, Debug, Default, PartialEq)]
    struct Draft {
        name: String,
        port: u16,
        tls: bool,
        notes: String,
    }

    fn type_char(backend: &MockBackend, root: &mut dyn Widget, ch: char) {
        backend.dispatch(
            root,
            &Event::Char {
                ch,
                modifiers: Modifiers::default(),
            },
        );
    }

    /// The value stays chosen wherever its choice is, and a value new to
    /// the model along with its choice is shown at once.
    #[test]
    fn choices_from_a_model_follow_it() {
        let all = shared(vec![(10, "ten"), (20, "twenty")]);
        let chosen = shared(20);
        let dropdown = Dropdown::fit()
            .with_choices_from(all.map(Vec::clone))
            .bind(&chosen, |c| c)
            .shared();
        let mut root = Column::new().add(dropdown.clone());
        let mock = MockBackend::new(200, 160);
        mock.render(&mut root);
        let shown = || {
            dropdown.with(|d| {
                let index = d.selected_index()?;
                Some(d.items()[index].clone())
            })
        };
        assert_eq!(shown().as_deref(), Some("twenty"));

        all.update(|a| a.insert(0, (5, "five")));
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(shown().as_deref(), Some("twenty"), "moved down");

        all.update(|a| a.push((30, "thirty")));
        chosen.set(30);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(shown().as_deref(), Some("thirty"), "new with its choice");

        all.update(|a| a.retain(|(v, _)| *v != 30));
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!((shown(), chosen.get()), (None, 30), "gone, but kept");
        all.set(Vec::new());
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!((shown(), chosen.get()), (None, 30));
        all.set(vec![(1, "one"), (30, "THIRTY"), (40, "forty")]);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(shown().as_deref(), Some("THIRTY"), "back, by another name");

        // The user chooses among what is listed now.
        root.focus_first();
        for key in [NamedKey::Down, NamedKey::Down, NamedKey::Enter] {
            let modifiers = Modifiers::default();
            let key = Key::Named(key);
            mock.dispatch(&mut root, &Event::KeyDown { key, modifiers });
        }
        assert_eq!(chosen.get(), 40);
        assert_eq!(shown().as_deref(), Some("forty"));
    }

    #[test]
    fn a_bound_field_shows_the_model_and_writes_edits_back() {
        let draft = shared(Draft {
            name: "Ada".into(),
            port: 443,
            ..Draft::default()
        });
        let name = TextInput::fit(12).bind(&draft, |d| &mut d.name).shared();
        let port = NumberInput::fit(5)
            .bind_with(&draft, |d| d.port.into(), |d, v| d.port = v as u16)
            .shared();
        let tls = Checkbox::fit("&TLS").bind(&draft, |d| &mut d.tls).shared();
        let mut root = Column::new()
            .add(name.clone())
            .add(port.clone())
            .add(tls.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);

        assert_eq!(name.with(|n| n.widget().text()), "Ada");
        assert_eq!(port.with(|p| p.widget().value()), 443.0);
        assert!(!tls.with(|t| t.widget().is_checked()));

        root.focus_first();
        type_char(&backend, &mut root, '!');
        assert_eq!(
            draft.with(|d| d.name.clone()),
            "Ada!",
            "typing writes the field"
        );

        // A change from elsewhere shows in the controls the user isn't busy with.
        draft.update(|d| {
            d.port = 8080;
            d.tls = true;
            d.name = "Grace".into();
        });
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(port.with(|p| p.widget().value()), 8080.0);
        assert!(tls.with(|t| t.widget().is_checked()));
        assert_eq!(
            name.with(|n| n.widget().text()),
            "Ada!",
            "the focused field keeps what the user is typing"
        );
    }

    /// A quick-entry row: the default button takes the draft and empties it,
    /// and the field, which keeps the focus, shows that.
    #[test]
    fn a_field_emptied_as_enter_is_pressed_shows_empty() {
        let draft = shared(String::new());
        let items = shared(Vec::<String>::new());
        let field = TextInput::fit(12).bind(&draft, |d| d).shared();
        let mut root = Column::new().add(field.clone()).add(
            crate::Button::fit("&Add")
                .with_default(true)
                .on_click(crate::clone!(draft, items, move |_, _| {
                    let text = draft.get();
                    items.update(move |i| i.push(text));
                    draft.set(String::new());
                })),
        );
        let backend = MockBackend::new(300, 100);
        backend.render(&mut root);
        root.focus_first();
        backend.type_text(&mut root, "one\ntwo\n");
        assert_eq!(items.get(), ["one", "two"]);
        assert_eq!(field.with(|f| f.text()), "");

        // Typing again is a new edit, which nothing interrupts.
        backend.type_text(&mut root, "th");
        draft.set("elsewhere".into());
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(field.with(|f| f.text()), "th");
    }

    /// Enter commits, whether the field gets the key or a default button
    /// takes it first; the button's handler then finds the edit committed.
    #[test]
    fn enter_commits_an_edit() {
        let (name, count) = (shared(String::new()), shared(0.0));
        let log = shared(Vec::<&str>::new());
        let edits = |with_button: bool| {
            let fields = Column::new()
                .add(TextInput::fit(12).bind(&name, |n| n))
                .add(NumberInput::fit(5).bind(&count, |c| c))
                .on_commit(crate::clone!(log, move |_| log.update(|l| l.push("commit"))));
            let root = Column::new().add(fields);
            if with_button {
                root.add(
                    crate::Button::fit("OK")
                        .with_default(true)
                        .on_click(crate::clone!(log, move |_, _| log.update(|l| l.push("click")))),
                )
            } else {
                root
            }
        };
        let backend = MockBackend::new(300, 120);

        let mut root = edits(false);
        backend.render(&mut root);
        root.focus_first();
        backend.type_text(&mut root, "Ada");
        assert!(log.with(Vec::is_empty));
        backend.type_text(&mut root, "\n\n");
        assert_eq!(log.get(), ["commit"], "a second Enter ends no edit");
        // Stepping a number is one edit, however many steps it takes.
        backend.type_text(&mut root, "\t");
        for _ in 0..3 {
            backend.keystroke(&mut root, Key::Named(NamedKey::Up), Modifiers::default());
        }
        assert_eq!((count.get(), log.with(Vec::len)), (3.0, 1));
        backend.type_text(&mut root, "\n");
        assert_eq!(log.with(Vec::len), 2);
        for _ in 0..3 {
            backend.keystroke(&mut root, Key::Named(NamedKey::Up), Modifiers::default());
        }
        assert_eq!(log.with(Vec::len), 2, "stepping on is a new edit");

        log.set(Vec::new());
        let mut root = edits(true);
        backend.render(&mut root);
        root.focus_first();
        backend.type_text(&mut root, "!\n");
        assert_eq!(log.get(), ["commit", "click"]);
    }

    /// From a value that is none of the choices to any that is, the first
    /// one too, and back.
    #[test]
    fn a_choice_shows_the_first_value_after_none() {
        let size = shared(7);
        let sizes = [(1, "Small"), (2, "Large")];
        let list = Dropdown::fit()
            .with_choices(sizes)
            .bind(&size, |s| s)
            .shared();
        let group = ButtonGroup::fit_horizontal()
            .with_choices(sizes)
            .bind(&size, |s| s)
            .shared();
        let mut root = Column::new().add(list.clone()).add(group.clone());
        let backend = MockBackend::new(300, 100);
        backend.render(&mut root);
        for (value, index) in [
            (7, None),
            (1, Some(0)),
            (8, None),
            (2, Some(1)),
            (7, None),
            (1, Some(0)),
        ] {
            size.set(value);
            backend.dispatch(&mut root, &Event::Tick);
            assert_eq!(list.with(|l| l.selected_index()), index, "{value}");
            assert_eq!(group.with(|g| g.selected()), index, "{value}");
        }
        // Chosen by the user while it shows none, and unset again.
        size.set(7);
        backend.dispatch(&mut root, &Event::Tick);
        let first = group.bounds();
        backend.click_at(&mut root, crate::Point::new(first.x + 4, first.y + 8));
        assert_eq!((size.get(), group.with(|g| g.selected())), (1, Some(0)));
        size.set(7);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(group.with(|g| g.selected()), None);
    }

    #[test]
    fn a_control_binds_to_state_kept_outside_a_shared() {
        use crate::shared::Revision;
        use std::cell::RefCell;
        use std::rc::Rc;

        #[derive(Default)]
        struct Model {
            name: RefCell<String>,
            changed: Revision,
        }
        impl Model {
            fn name(&self) -> String {
                self.changed.track();
                self.name.borrow().clone()
            }
            fn set_name(&self, name: String) {
                *self.name.borrow_mut() = name;
                self.changed.touch();
            }
        }

        let model = Rc::new(Model::default());
        model.set_name("Ada".into());
        // Something else in the window reads a `Shared` value, so the
        // field's closure isn't simply run after every event: only the
        // `Revision` tells it the model changed.
        let other = shared(0);
        let name = TextInput::fit(12)
            .bind_fn(
                crate::clone!(model, other, move || {
                    other.get();
                    model.name()
                }),
                crate::clone!(model, move |name| model.set_name(name)),
            )
            .shared();
        let field = TextInput::fit(12);
        let mut root = Column::new().add(field).add(name.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        assert_eq!(name.with(|n| n.widget().text()), "Ada");

        // Typing in the bound field hands the text to `set`.
        root.focus_child(1);
        type_char(&backend, &mut root, '!');
        assert_eq!(*model.name.borrow(), "Ada!");

        // A change the model makes itself shows once the field is let go.
        root.focus_child(0);
        model.set_name("Grace".into());
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(name.with(|n| n.widget().text()), "Grace");
    }

    #[test]
    fn a_control_binds_to_and_is_enabled_by_state_it_is_handed() {
        use crate::shared::Revision;
        use std::cell::RefCell;
        use std::rc::Rc;

        #[derive(Default)]
        struct Deck {
            titles: RefCell<Vec<String>>,
            locked: RefCell<bool>,
            changed: Revision,
        }
        impl Deck {
            fn title(&self, i: usize) -> String {
                self.changed.track();
                self.titles.borrow()[i].clone()
            }
            fn set_title(&self, i: usize, title: String) {
                self.titles.borrow_mut()[i] = title;
                self.changed.touch();
            }
            fn locked(&self) -> bool {
                self.changed.track();
                *self.locked.borrow()
            }
            fn lock(&self) {
                *self.locked.borrow_mut() = true;
                self.changed.touch();
            }
        }

        let deck = Rc::new(Deck::default());
        *deck.titles.borrow_mut() = vec!["One".into(), "Two".into()];
        let second = TextInput::fit(12)
            .bind_on(
                &(deck.clone(), 1),
                |(deck, i)| deck.title(*i),
                |(deck, i), title| deck.set_title(*i, title),
            )
            .enabled_on(&deck, |deck| !deck.locked())
            .visible_on(&deck, |deck| deck.titles.borrow().len() > 1)
            .shared();
        let mut root = Column::new().add(TextInput::fit(12)).add(second.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        assert_eq!(second.with(|s| s.text()), "Two");
        assert!(second.is_visible());

        root.focus_child(1);
        type_char(&backend, &mut root, '!');
        assert_eq!(deck.titles.borrow()[1], "Two!");

        deck.lock();
        backend.dispatch(&mut root, &Event::Tick);
        assert!(!second.with(|s| s.is_enabled()));
    }

    #[test]
    fn numeric_controls_edit_numbers_of_any_type() {
        #[derive(Clone, Default)]
        struct Shadow {
            port: u16,
            blur: f32,
            alpha: u8,
            opacity: f32,
        }
        let shadow = shared(Shadow {
            port: 443,
            blur: 2.5,
            alpha: 128,
            opacity: 0.25,
        });
        let port = NumberInput::fit(5)
            .typed()
            .bind(&shadow, |s| &mut s.port)
            .shared();
        let blur = NumberInput::fit(5)
            .with_precision(1)
            .typed()
            .bind(&shadow, |s| &mut s.blur)
            .shared();
        let alpha = Slider::fit(0, 255)
            .typed()
            .bind(&shadow, |s| &mut s.alpha)
            .shared();
        let opacity = NumberInput::fit(4)
            .with_unit("%")
            .with_scale(100.0)
            .typed()
            .bind(&shadow, |s| &mut s.opacity)
            .shared();
        let mut root = Column::new()
            .add(port.clone())
            .add(blur.clone())
            .add(alpha.clone())
            .add(opacity.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        // Each shows the field, read in the field's own type …
        assert_eq!(port.with(|p| p.widget().value()), 443_u16);
        assert_eq!(blur.with(|b| b.widget().value()), 2.5_f32);
        assert_eq!(alpha.with(|a| a.widget().value()), 128_u8);
        assert_eq!(opacity.with(|o| o.widget().value()), 0.25_f32);
        // … and in the control's.
        assert_eq!(port.with(|p| p.widget().widget().value()), 443.0);
        assert_eq!(alpha.with(|a| a.widget().widget().value()), 128);

        // Up on each writes the field back, in its own type.
        let up = |root: &mut Column| {
            backend.keystroke(root, Key::Named(NamedKey::Up), Modifiers::default())
        };
        root.focus_first();
        up(&mut root);
        assert_eq!(shadow.with(|s| s.port), 444);
        root.focus_child(3);
        up(&mut root);
        assert_eq!(shadow.with(|s| s.opacity), 0.26);
    }

    #[test]
    fn a_choice_binds_a_value_of_the_apps_own_type() {
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Side {
            Outside,
            Inside,
        }
        #[derive(Clone)]
        struct Shadow {
            side: Side,
        }
        let shadow = shared(Shadow { side: Side::Inside });
        let side = ButtonGroup::fit_horizontal()
            .with_choices([(Side::Outside, "Outside"), (Side::Inside, "Inside")])
            .bind(&shadow, |s| &mut s.side)
            .shared();
        let dropdown = Dropdown::fit()
            .with_choices([(Side::Outside, "Outside"), (Side::Inside, "Inside")])
            .bind(&shadow, |s| &mut s.side)
            .shared();
        let mut root = Column::new().add(side.clone()).add(dropdown.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        assert_eq!(side.with(|s| s.widget().widget().selected()), Some(1));
        assert_eq!(dropdown.with(|d| d.widget().value()), Side::Inside);

        root.focus_first();
        backend.keystroke(&mut root, Key::Named(NamedKey::Left), Modifiers::default());
        assert_eq!(shadow.with(|s| s.side), Side::Outside);
        assert_eq!(
            dropdown.with(|d| d.widget().widget().selected_text().map(str::to_owned)),
            Some("Outside".into())
        );
    }

    #[test]
    fn a_value_none_of_the_choices_shows_no_choice() {
        let blur = shared(4_u32);
        let presets = ButtonGroup::fit_horizontal()
            .with_choices([(0_u32, "None"), (4, "Soft"), (12, "Hard")])
            .bind(&blur, |b| b)
            .shared();
        let mut root = Column::new().add(presets.clone());
        let backend = MockBackend::new(300, 100);
        backend.render(&mut root);
        assert_eq!(presets.with(|p| p.selected()), Some(1));

        // Set to a blur of its own: no preset is pressed.
        blur.set(7);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(presets.with(|p| p.selected()), None);
        blur.set(12);
        backend.dispatch(&mut root, &Event::Tick);
        assert_eq!(presets.with(|p| p.selected()), Some(2));
    }

    #[test]
    fn two_controls_bound_to_one_field_follow_each_other() {
        let volume = shared(10);
        let slider = Slider::fit(0, 100).bind(&volume, |v| v).shared();
        let number = NumberInput::fit(4)
            .bind_with(&volume, |v| f64::from(*v), |v, n| *v = n as i32)
            .shared();
        let mut root = Column::new().add(slider.clone()).add(number.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        root.focus_first();
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Right),
                modifiers: Modifiers::default(),
            },
        );
        assert!(volume.get() > 10, "the slider wrote the model");
        assert_eq!(number.with(|n| n.widget().value()), f64::from(volume.get()));
    }

    #[test]
    fn a_text_editor_binds_like_a_text_input() {
        let draft = shared(Draft {
            notes: "one".into(),
            ..Draft::default()
        });
        let notes = TextEditor::new(crate::Rect::sized(200, 80))
            .bind(&draft, |d| &mut d.notes)
            .shared();
        let mut root = Column::new().add(notes.clone());
        let backend = MockBackend::new(300, 200);
        backend.render(&mut root);
        assert_eq!(notes.with(|n| n.widget().text()), "one");
        root.focus_first();
        type_char(&backend, &mut root, 'x');
        assert!(draft.with(|d| d.notes.contains('x')));
    }

    #[test]
    fn a_handler_set_before_binding_still_runs() {
        let draft = shared(Draft::default());
        let heard = shared(0);
        let tls = Checkbox::fit("TLS")
            .on_toggle(crate::clone!(heard, move |_, _, _| heard.update(|n| *n += 1)))
            .bind(&draft, |d| &mut d.tls);
        let mut root = Form::new().unlabeled(tls);
        let backend = MockBackend::new(300, 100);
        backend.render(&mut root);
        root.focus_first();
        backend.dispatch(
            &mut root,
            &Event::KeyDown {
                key: Key::Named(NamedKey::Space),
                modifiers: Modifiers::default(),
            },
        );
        assert!(draft.with(|d| d.tls));
        assert_eq!(heard.get(), 1);
    }
}
