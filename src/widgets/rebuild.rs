//! A part of the window built anew from a model whenever a key of it changes.

use crate::decorator::Decorator;
use crate::event::EventCtx;
use crate::geometry::Size;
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
///     selected.map(Selected::clone),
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
/// The widget going away loses the focus first — an edit in it ends, and is
/// [committed](crate::WidgetExt::on_commit) — and the one built in its place
/// has none until the user gives it the focus. The new widget takes the room
/// the one
/// before it had, and the window is laid out again; a
/// [`ScrollView`](crate::ScrollView) around it scrolls as far as the new
/// widget needs, but a row or column keeps the room it worked out from the
/// first widget built — so give the rebuilt part the room to fill, as
/// [`add_fill`](crate::Column::add_fill) does, when its widgets differ in
/// size.
pub struct Rebuild<K> {
    child: Box<dyn Widget>,
    key: Box<dyn FnMut() -> K>,
    build: Builder<K>,
    /// The key the child was built for.
    built: K,
    /// What `key` read the last time it ran.
    reads: Reads,
    /// The size the widget was built at, before it was laid out.
    natural: Size,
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
        let b = child.bounds();
        Self {
            natural: Size::new(b.w, b.h),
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

    fn redraw_handle(this: &Self) -> Option<&Redraw> {
        Some(&this.redraw)
    }

    fn natural_size(this: &Self) -> Option<Size> {
        Some(this.child.natural_size().unwrap_or(this.natural))
    }

    fn on_update(this: &mut Self, ctx: &mut EventCtx) {
        if !this.reads.changed() {
            return;
        }
        let (key, reads) = track(&mut this.key);
        this.reads = reads;
        if key == this.built {
            return;
        }
        // The widget going hears it loses the focus, and brings itself up to
        // date once more — so an edit in it ends, and is committed.
        this.child.set_focused(false);
        crate::redraw::poll(this.child.as_mut(), ctx);
        let bounds = this.child.bounds();
        let mut child = (this.build)(&key);
        crate::widget::fit_with_system_fonts(child.as_mut());
        let b = child.bounds();
        this.natural = Size::new(b.w, b.h);
        child.layout(bounds);
        this.child = child;
        this.built = key;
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

    #[test]
    fn an_edit_in_the_widget_going_away_is_committed() {
        use crate::{Form, Key, Modifiers, TextInput, ValueWidget, WidgetExt};

        let selected = shared(1);
        let name = shared(String::new());
        let commits = shared(0);
        let inspector = Rebuild::new(
            {
                let selected = selected.clone();
                move || selected.get()
            },
            {
                let name = name.clone();
                move |_: &i32| Form::new().row("&Name:", TextInput::fit(10).bind(&name, |n| n))
            },
        )
        .on_commit({
            let commits = commits.clone();
            move |_| commits.update(|c| *c += 1)
        });
        let mut root = Column::new().add_fill(inspector);
        let mock = MockBackend::new(200, 60);
        mock.render(&mut root);
        root.focus_first();
        mock.keystroke(&mut root, Key::Char('a'), Modifiers::default());
        assert_eq!(name.get(), "a");
        assert_eq!(commits.get(), 0);

        // The form is built anew while the field is still being typed in.
        selected.set(2);
        mock.dispatch(&mut root, &Event::Tick);
        assert_eq!(commits.get(), 1);
    }

    #[test]
    fn a_rebuilt_widget_takes_no_focus_away_from_where_it_is() {
        use crate::{Modifiers, MouseButton, Point, Row, TextInput, WidgetExt};

        let selected = shared(1);
        let stage = TextInput::new(Rect::sized(80, 20)).shared();
        let fields = shared(Vec::<Shared<TextInput>>::new());
        let panel = Rebuild::new(
            {
                let selected = selected.clone();
                move || selected.get()
            },
            {
                let fields = fields.clone();
                move |_: &i32| {
                    let field = TextInput::new(Rect::sized(80, 20)).shared();
                    fields.update({
                        let field = field.clone();
                        move |f| f.push(field)
                    });
                    Column::new().add(field)
                }
            },
        );
        let mut root = Row::new().add(stage.clone()).add(panel);
        let mock = MockBackend::new(200, 20);
        mock.render(&mut root);
        let click = |root: &mut Row, x| {
            let pos = Point::new(x, 10);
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
        };
        // Into the panel's field, then back to the stage.
        click(&mut root, 120);
        click(&mut root, 20);
        assert!(stage.with(TextInput::is_focused));

        selected.set(2);
        mock.dispatch(&mut root, &Event::Tick);
        assert!(stage.with(TextInput::is_focused));
        let newest = fields.with(|f| f.last().cloned()).expect("built");
        assert!(
            !newest.with(TextInput::is_focused),
            "one widget has the focus"
        );
    }
}
