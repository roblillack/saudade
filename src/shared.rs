//! Values shared between the widget tree and the handlers that change them.

use std::cell::RefCell;
use std::rc::Rc;

use crate::widget::Widget;

/// A value shared between the widget tree and the handlers that change it: a
/// widget one handler rewrites, or a model several of them read.
///
/// A `Shared` widget is a widget (see [`Widget`]'s implementation for
/// `Rc<RefCell<W>>`), so one clone goes into the tree and the others into the
/// handlers:
///
/// ```
/// # use saudade::*;
/// let label = Label::new(Rect::new(16, 16, 120, 16), "Not yet").shared();
/// let button = Button::new(Rect::new(16, 40, 80, 24), "Click")
///     .on_click(clone!(label, move |_, _| label.borrow_mut().set_text("Clicked")));
/// let root = Container::new(160, 80).add(label).add(button);
/// ```
///
/// A handler mustn't hold a borrow while the runtime dispatches, paints or lays
/// out the widget; `RefCell` panics if one does.
pub type Shared<T> = Rc<RefCell<T>>;

/// Put `value` behind a [`Shared`] handle — a model the handlers share, or a
/// widget (for which [`WidgetExt::shared`] reads better at the end of a
/// builder chain).
pub fn shared<T>(value: T) -> Shared<T> {
    Rc::new(RefCell::new(value))
}

/// Methods every widget has, on top of [`Widget`]'s hooks.
pub trait WidgetExt: Widget + Sized {
    /// Put the widget behind a [`Shared`] handle, for the handlers that change
    /// it: add one clone to the tree and move the others into the handlers.
    fn shared(self) -> Shared<Self> {
        shared(self)
    }
}

impl<W: Widget> WidgetExt for W {}

/// Clone each of the named handles, then evaluate the last argument — usually a
/// `move` closure — with the clones in scope under the same names.
///
/// ```
/// # use saudade::*;
/// let count = shared(0);
/// let label = Label::new(Rect::new(16, 16, 64, 16), "0").shared();
/// let button = Button::new(Rect::new(16, 40, 80, 24), "Count").on_click(
///     clone!(count, label, move |_, _| {
///         *count.borrow_mut() += 1;
///         label.borrow_mut().set_text(count.borrow().to_string());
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
///         *count.borrow_mut() += 1;
///         label.borrow_mut().set_text(count.borrow().to_string());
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
    use crate::{Label, Rect};

    #[test]
    fn a_shared_widget_is_one_widget_under_every_clone() {
        let label = Label::new(Rect::new(0, 0, 10, 10), "a").shared();
        let set = clone!(label, move |text: &str| label.borrow_mut().set_text(text));
        set("b");
        assert_eq!(label.borrow().text(), "b");
        assert_eq!(Rc::strong_count(&label), 2);
    }
}
