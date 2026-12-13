//! [`WidgetExt`], the methods every widget has on top of [`Widget`]'s hooks.

use crate::decorator::Decorator;
use crate::event::{Event, EventCtx};
use crate::geometry::Rect;
use crate::redraw::Redraw;
use crate::shared::{Reads, Shared, shared, track};
use crate::widget::Widget;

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
}

impl<W: Widget + 'static> WidgetExt for W {}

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
}
