//! [`WidgetExt`], the methods every widget has on top of [`Widget`]'s hooks.

use crate::decorator::Decorator;
use crate::event::EventCtx;
use crate::redraw::Redraw;
use crate::shared::{Shared, shared};
use crate::widget::Widget;

/// Methods every widget has, on top of [`Widget`]'s hooks.
pub trait WidgetExt: Widget + Sized + 'static {
    /// Put the widget behind a [`Shared`] handle, for the handlers that change
    /// it: add one clone to the tree and move the others into the handlers.
    fn shared(self) -> Shared<Self> {
        shared(self)
    }

    /// Bring the widget up to date after every event, wherever in the tree
    /// the event went: `update` gets the widget and sets what it shows from
    /// state it can't hear change — a model other widgets share.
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
    /// The built-in widgets' setters repaint them only when what they show
    /// changes, so `update` can set the same value after every event. It runs
    /// after every event, pointer moves included, so keep it cheap. See
    /// [`Widget::on_update`].
    fn update_with(self, update: impl FnMut(&mut Self, &mut EventCtx) + 'static) -> Updating<Self> {
        Updating {
            widget: self,
            update: Box::new(update),
            redraw: Redraw::polling(),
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
    fn on_update(&mut self, ctx: &mut EventCtx) {
        (self.update)(&mut self.widget, ctx);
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
}
