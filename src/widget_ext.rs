//! [`WidgetExt`], the methods every widget has on top of [`Widget`]'s hooks.

use crate::decorator::Decorator;
use crate::event::{Event, EventCtx};
use crate::geometry::{Point, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::shared::{Reads, Shared, shared, track};
use crate::theme::Theme;
use crate::widget::Widget;
use crate::widgets::{
    Button, ButtonGroup, Checkbox, Dropdown, List, MenuItem, NumberInput, Slider, SpinButton,
    TextEditor, TextInput, WithContextMenu,
};

/// Methods every widget has, on top of [`Widget`]'s hooks.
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
    /// after every event. State it reads some other way — a `Cell` of its
    /// own, the clock — isn't watched, so keep that in a `Shared`.
    ///
    /// The built-in widgets' setters repaint them only when what they show
    /// changes, so `update` can set the same value each time. See
    /// [`Widget::on_update`].
    fn update_with(self, update: impl FnMut(&mut Self, &mut EventCtx) + 'static) -> Updating<Self> {
        Updating {
            widget: self,
            update: Box::new(update),
            redraw: Redraw::polling(),
            reads: None,
            touched: true,
        }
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
    /// What it changes itself in its own `event` it still asks to repaint
    /// there. It wraps the widget in a [`Repainting`].
    fn repaint_on_change(self) -> Repainting<Self> {
        Repainting {
            widget: self,
            redraw: Redraw::polling(),
            reads: None,
        }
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
    ) -> Watching<Self, M> {
        Watching {
            widget: self,
            model: model.clone(),
            last_version: model.version(),
            on_change: Box::new(on_change),
            redraw: Redraw::polling(),
        }
    }
}

impl<W: Widget + 'static> WidgetExt for W {}

/// A widget repainted once a shared value it painted from has changed: see
/// [`WidgetExt::repaint_on_change`].
pub struct Repainting<W> {
    widget: W,
    redraw: Redraw,
    /// What the widget read the last time it painted; `None` before it has, and
    /// once a repaint has been asked for.
    reads: Option<Reads>,
}

impl<W> Repainting<W> {
    /// The widget inside.
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// The widget inside, to change.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<W: Widget> Decorator for Repainting<W> {
    type Inner = W;
    fn inner(&self) -> &W {
        &self.widget
    }
    fn inner_mut(&mut self) -> &mut W {
        &mut self.widget
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }
    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.widget.paint_bounds());
        let ((), reads) = track(|| self.widget.paint(painter, theme));
        self.reads = Some(reads);
    }
    fn on_update(&mut self, _ctx: &mut EventCtx) {
        if self.reads.as_ref().is_some_and(Reads::any_changed) {
            self.reads = None;
            self.redraw.request();
        }
    }
}

type UpdateFn<W> = Box<dyn FnMut(&mut W, &mut EventCtx)>;

/// A widget brought up to date after every event: see
/// [`WidgetExt::update_with`].
pub struct Updating<W> {
    widget: W,
    update: UpdateFn<W>,
    redraw: Redraw,
    /// What `update` read the last time it ran; `None` before it first has.
    reads: Option<Reads>,
    /// Whether the runtime has handed the widget something since `update`
    /// last ran: an event, the focus, a new place in the layout.
    touched: bool,
}

impl<W> Updating<W> {
    /// The widget inside.
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// The widget inside, to change.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<W: Widget> Decorator for Updating<W> {
    type Inner = W;
    fn inner(&self) -> &W {
        &self.widget
    }
    fn inner_mut(&mut self) -> &mut W {
        &mut self.widget
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }
    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        // Every widget gets the ticks while anything animates.
        self.touched |= !matches!(event, Event::Tick);
        self.widget.event(event, ctx);
    }
    fn on_cancel(&mut self, ctx: &mut EventCtx) {
        self.touched = true;
        self.widget.on_cancel(ctx);
    }
    fn set_focused(&mut self, focused: bool) {
        self.touched = true;
        self.widget.set_focused(focused);
    }
    fn layout(&mut self, bounds: Rect) {
        self.touched = true;
        self.widget.layout(bounds);
    }
    fn on_update(&mut self, ctx: &mut EventCtx) {
        if !self.touched && self.reads.as_ref().is_some_and(|r| !r.changed()) {
            return;
        }
        self.touched = false;
        let ((), reads) = track(|| (self.update)(&mut self.widget, ctx));
        self.reads = Some(reads);
    }
}

type WatchFn<M> = Box<dyn FnMut(&M, &mut EventCtx)>;

/// A widget that invokes a side-effect callback whenever a [`Shared`] model
/// changes: see [`WidgetExt::watch`].
pub struct Watching<W, M> {
    widget: W,
    model: Shared<M>,
    last_version: u64,
    on_change: WatchFn<M>,
    redraw: Redraw,
}

impl<W, M> Watching<W, M> {
    /// The widget inside.
    pub fn widget(&self) -> &W {
        &self.widget
    }

    /// The widget inside, to change.
    pub fn widget_mut(&mut self) -> &mut W {
        &mut self.widget
    }
}

impl<W: Widget, M: 'static> Decorator for Watching<W, M> {
    type Inner = W;
    fn inner(&self) -> &W {
        &self.widget
    }
    fn inner_mut(&mut self) -> &mut W {
        &mut self.widget
    }
    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }
    fn on_update(&mut self, ctx: &mut EventCtx) {
        let version = self.model.version();
        if version != self.last_version {
            self.last_version = version;
            self.model.with(|m| (self.on_change)(m, ctx));
        }
    }
}

impl<W: Enableable, M: 'static> Enableable for Watching<W, M> {
    fn set_enabled(&mut self, enabled: bool) {
        self.widget.set_enabled(enabled);
    }
}

impl<W, M, T> crate::dialogs::DialogContent<T> for Watching<W, M>
where
    W: crate::dialogs::DialogContent<T>,
    M: 'static,
{
    fn result_slot(&self) -> std::rc::Rc<std::cell::RefCell<Option<T>>> {
        self.widget.result_slot()
    }
}

/// Widgets whose interactive enabled state can be toggled at runtime.
///
/// Implemented for every built-in interactive control as well as wrappers
/// (`Updating<W>`, `Repainting<W>`, `Shared<W>`), so
/// [`enabled_when`](Self::enabled_when) composes directly after `.bind(...)`
/// or `.shared()`.
pub trait Enableable: Widget + Sized + 'static {
    /// Enable or disable this widget.
    fn set_enabled(&mut self, enabled: bool);

    /// Initialize this widget's enabled state from `predicate` and keep it in
    /// sync whenever any [`Shared`] value read by `predicate` changes.
    ///
    /// ```
    /// # use saudade::*;
    /// let active = shared(false);
    /// let input = TextInput::fit(16)
    ///     .enabled_when(clone!(active, move || active.get()));
    /// # let _ = input;
    /// ```
    fn enabled_when(mut self, mut predicate: impl FnMut() -> bool + 'static) -> Updating<Self> {
        let initial = predicate();
        self.set_enabled(initial);
        self.update_with(move |w, _| w.set_enabled(predicate()))
    }
}

macro_rules! impl_enableable {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl Enableable for $ty {
                fn set_enabled(&mut self, enabled: bool) {
                    <$ty>::set_enabled(self, enabled);
                }
            }
        )+
    };
}

impl_enableable!(
    Button,
    ButtonGroup,
    Checkbox,
    Dropdown,
    List,
    NumberInput,
    Slider,
    SpinButton,
    TextEditor,
    TextInput,
);

impl<W: Enableable> Enableable for Updating<W> {
    fn set_enabled(&mut self, enabled: bool) {
        self.widget.set_enabled(enabled);
    }
}

impl<W: Enableable> Enableable for Repainting<W> {
    fn set_enabled(&mut self, enabled: bool) {
        self.widget.set_enabled(enabled);
    }
}

impl<W: Enableable> Enableable for Shared<W> {
    fn set_enabled(&mut self, enabled: bool) {
        self.update(move |w| w.set_enabled(enabled));
    }
}

#[cfg(test)]
mod tests {
    use crate::mock::MockBackend;
    use crate::*;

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
