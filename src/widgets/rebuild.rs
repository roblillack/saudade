//! A part of the window built anew from a model whenever a key of it changes.

use crate::decorator::Decorator;
use crate::event::EventCtx;
use crate::redraw::Redraw;
use crate::shared::{Reads, track};
use crate::widget::Widget;

/// What builds a [`Rebuild`]'s widget for a key.
type Builder<K> = Box<dyn FnMut(&K) -> Box<dyn Widget>>;

/// A widget built from a model, and built anew whenever `key` — what about
/// the model decides which widget it is — changes: for a panel that shows a
/// different form for each kind of thing selected, say, where a few controls
/// bound to the model wouldn't do.
///
/// `key` runs after every event that changed a [`Shared`](crate::Shared)
/// value — or a [`Revision`](crate::Revision) — it read; while it gives the
/// same key, the widget stays, with its focus and whatever the user typed.
///
/// ```
/// # use saudade::*;
/// #[derive(Clone, PartialEq)]
/// enum Selected { Nothing, Shape(usize), Slide(usize) }
///
/// let selected = shared(Selected::Nothing);
/// let inspector = Rebuild::new(
///     clone!(selected, move || selected.get()),
///     |selected| -> Box<dyn Widget> {
///         match selected {
///             Selected::Nothing => Box::new(Label::fit("Nothing selected.")),
///             Selected::Shape(id) => Box::new(Form::new().row("&X:", NumberInput::fit(5))),
///             Selected::Slide(n) => Box::new(Label::fit(format!("Slide {n}"))),
///         }
///     },
/// );
/// let panel = ScrollView::vertical(inspector);
/// # let _ = panel;
/// ```
///
/// A widget built anew takes the room the one before it had: the window is
/// laid out again, but the room the container gives the rebuilt part is
/// worked out from the first widget it built. Give it the room to fill — as
/// [`add_fill`](crate::Column::add_fill) does, or a
/// [`ScrollView`](crate::ScrollView) — when its widgets differ in size.
pub struct Rebuild<K> {
    child: Box<dyn Widget>,
    key: Box<dyn FnMut() -> K>,
    build: Builder<K>,
    /// The key the child was built for.
    built: K,
    /// What `key` read the last time it ran.
    reads: Reads,
    redraw: Redraw,
}

impl<K: PartialEq + 'static> Rebuild<K> {
    /// Build the widget `build` makes for what `key` says now, and again
    /// whenever that changes.
    pub fn new<W: Widget + 'static>(
        mut key: impl FnMut() -> K + 'static,
        mut build: impl FnMut(&K) -> W + 'static,
    ) -> Self {
        let (built, reads) = track(&mut key);
        let child: Box<dyn Widget> = Box::new(build(&built));
        Self {
            child,
            key: Box::new(key),
            build: Box::new(move |key| Box::new(build(key))),
            built,
            reads,
            redraw: Redraw::polling(),
        }
    }

    /// The key the widget shown was built for.
    pub fn key(&self) -> &K {
        &self.built
    }
}

impl<K: PartialEq + 'static> Decorator for Rebuild<K> {
    type Inner = Box<dyn Widget>;

    fn inner(&self) -> &Box<dyn Widget> {
        &self.child
    }

    fn inner_mut(&mut self) -> &mut Box<dyn Widget> {
        &mut self.child
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn on_update(&mut self, ctx: &mut EventCtx) {
        if !self.reads.changed() {
            return;
        }
        let (key, reads) = track(&mut self.key);
        self.reads = reads;
        if key == self.built {
            return;
        }
        let bounds = self.child.bounds();
        let mut child = (self.build)(&key);
        crate::widget::fit_with_system_fonts(child.as_mut());
        child.layout(bounds);
        self.child = child;
        self.built = key;
        ctx.request_layout();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::Event;
    use crate::mock::MockBackend;
    use crate::{Column, Label, Rect, Shared, shared};

    #[test]
    fn a_new_key_builds_the_widget_anew_and_the_same_key_keeps_it() {
        let selected = shared(1);
        let builds = shared(0);
        let shown = shared(String::new());
        let view = Rebuild::new(
            {
                let selected = selected.clone();
                move || selected.get()
            },
            {
                let (builds, shown) = (builds.clone(), shown.clone());
                move |n: &i32| {
                    builds.update(|b| *b += 1);
                    let text = format!("Item {n}");
                    shown.set(text.clone());
                    Label::new(Rect::sized(80, 16), text)
                }
            },
        );
        let other: Shared<i32> = shared(0);
        let mut root = Column::new().add_fill(view);
        let mock = MockBackend::new(100, 40);
        mock.render(&mut root);
        assert_eq!(builds.get(), 1);

        // Something else changing doesn't rebuild it.
        other.set(5);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(builds.get(), 1);

        selected.set(2);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(builds.get(), 2);
        assert_eq!(shown.get(), "Item 2");

        // Set to what it is, it stays.
        selected.set(2);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(builds.get(), 2);
    }
}
