//! Moving the keyboard focus through a container's children, and through the
//! containers among them: what [`Container`](super::Container),
//! [`Column`](super::Column) and [`Row`](super::Row) share.
//!
//! Each container remembers which of its children holds the focus — the
//! branch it routes the keyboard down. Tab is handled by the outermost
//! container, which sees it first: it steps on inside the focused branch, and
//! once that has nothing more to give, on to the next sibling that does, only
//! wrapping around at the root. A widget deep inside that takes the focus by
//! itself, as a clicked field does, says so on the [`EventCtx`] so every
//! container on the way up switches to its branch.

use crate::event::EventCtx;
use crate::geometry::Rect;
use crate::widget::Widget;

/// A container's child, however the container keeps it.
pub(crate) trait Slot {
    fn widget(&self) -> &dyn Widget;
    fn widget_mut(&mut self) -> &mut dyn Widget;
}

impl Slot for Box<dyn Widget> {
    fn widget(&self) -> &dyn Widget {
        self.as_ref()
    }
    fn widget_mut(&mut self) -> &mut dyn Widget {
        self.as_mut()
    }
}

/// Where the focus is among `children`, of which `focused` holds it: see
/// [`Widget::focus_rect`].
pub(crate) fn rect<S: Slot>(children: &[S], focused: Option<usize>) -> Option<Rect> {
    let child = children.get(focused?)?.widget();
    child
        .focus_rect()
        .or_else(|| child.focusable().then(|| child.bounds()))
}

/// Focus the first focusable widget among `children` — or, for a negative
/// `dir`, the last — the way into a container from the one before or after it.
pub(crate) fn enter<S: Slot>(children: &mut [S], focused: &mut Option<usize>, dir: i32) -> bool {
    let n = children.len();
    let order: Box<dyn Iterator<Item = usize>> = if dir > 0 {
        Box::new(0..n)
    } else {
        Box::new((0..n).rev())
    };
    for i in order {
        let w = children[i].widget_mut();
        if w.focusable()
            && if dir > 0 {
                w.focus_first()
            } else {
                w.focus_last()
            }
        {
            *focused = Some(i);
            return true;
        }
    }
    false
}

/// Move the focus one step on among `children` — inside the focused one
/// first, then into the next one that takes it — without wrapping around.
/// `false` when it would leave them. See [`Widget::focus_next`].
pub(crate) fn step<S: Slot>(
    children: &mut [S],
    focused: &mut Option<usize>,
    dir: i32,
    ctx: &mut EventCtx,
) -> bool {
    if let Some(i) = *focused
        && let Some(child) = children.get_mut(i)
        && child.widget_mut().focus_next(dir, ctx)
    {
        return true;
    }
    let n = children.len() as i32;
    let mut j = match *focused {
        Some(i) => i as i32 + dir.signum(),
        None if dir > 0 => 0,
        None => n - 1,
    };
    while (0..n).contains(&j) {
        let w = children[j as usize].widget_mut();
        if w.focusable()
            && if dir > 0 {
                w.focus_first()
            } else {
                w.focus_last()
            }
        {
            // Only the widgets losing the focus and taking it change, so only
            // they are repainted — however they show it.
            ctx.request_paint_rect(w.paint_bounds());
            if let Some(old) = focused.and_then(|i| children.get_mut(i)) {
                old.widget_mut().set_focused(false);
                ctx.request_paint_rect(old.widget().paint_bounds());
            }
            *focused = Some(j as usize);
            return true;
        }
        j += dir.signum();
    }
    false
}

/// Tab (or Shift+Tab, for a negative `dir`) at a container that saw it first:
/// a [`step`], wrapping around at the end. `false`, and the key left to the
/// focused widget, where there are fewer than two widgets to move between — so
/// a lone `TextEditor` can still take a `'\t'` as indentation.
pub(crate) fn tab<S: Slot>(
    children: &mut [S],
    focused: &mut Option<usize>,
    dir: i32,
    ctx: &mut EventCtx,
) -> bool {
    if count(children) < 2 {
        return false;
    }
    if step(children, focused, dir, ctx) {
        return true;
    }
    if let Some(old) = focused.take().and_then(|i| children.get_mut(i)) {
        old.widget_mut().set_focused(false);
        ctx.request_paint_rect(old.widget().paint_bounds());
    }
    step(children, focused, dir, ctx)
}

/// How many widgets among `children` take the focus. See
/// [`Widget::focus_count`].
pub(crate) fn count<S: Slot>(children: &[S]) -> usize {
    children.iter().map(|c| c.widget().focus_count()).sum()
}

/// After the event went to child `idx`: if a widget inside it took the focus
/// by itself — a click into a field of a row of a column — make `idx` the
/// focused branch here too, taking the focus from the one that had it.
pub(crate) fn follow<S: Slot>(
    children: &mut [S],
    focused: &mut Option<usize>,
    idx: usize,
    ctx: &mut EventCtx,
) {
    if !ctx.focus_entered || *focused == Some(idx) {
        return;
    }
    if let Some(old) = focused.and_then(|i| children.get_mut(i)) {
        old.widget_mut().set_focused(false);
        ctx.request_paint_rect(old.widget().paint_bounds());
    }
    *focused = Some(idx);
}

/// Pass [`Widget::set_focused`] on to the focused child: the focus leaves or
/// comes back to the branch it is in.
pub(crate) fn set_focused<S: Slot>(children: &mut [S], focused: Option<usize>, on: bool) {
    if let Some(child) = focused.and_then(|i| children.get_mut(i)) {
        child.widget_mut().set_focused(on);
    }
}

#[cfg(test)]
mod tests {
    use crate::mock::MockBackend;
    use crate::*;

    fn press(key: NamedKey, shift: bool) -> Event {
        Event::KeyDown {
            key: Key::Named(key),
            modifiers: Modifiers {
                shift,
                ..Modifiers::default()
            },
        }
    }

    fn click(mock: &MockBackend, root: &mut dyn Widget, at: Point) {
        for event in [
            Event::PointerDown {
                pos: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
            Event::PointerUp {
                pos: at,
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        ] {
            mock.dispatch(root, &event);
        }
    }

    /// A column of a row of two fields above a third one, each built at
    /// (0, 0) and laid out by the row and column.
    fn form() -> (Column, [Shared<TextInput>; 3]) {
        let fields = [(); 3].map(|_| TextInput::new(Rect::sized(80, 20)).shared());
        let root = Column::new()
            .with_spacing(10)
            .add(
                Row::new()
                    .with_spacing(10)
                    .add(fields[0].clone())
                    .add(fields[1].clone()),
            )
            .add(fields[2].clone());
        (root, fields)
    }

    fn focused(fields: &[Shared<TextInput>; 3]) -> Vec<usize> {
        (0..3)
            .filter(|&i| fields[i].with(TextInput::is_focused))
            .collect()
    }

    #[test]
    fn a_click_into_a_nested_field_routes_the_keyboard_there() {
        let (mut root, fields) = form();
        let mock = MockBackend::new(170, 50);
        mock.render(&mut root);
        // As the runtime does once it has laid the window out.
        root.focus_first();
        assert_eq!(focused(&fields), [0]);

        click(&mock, &mut root, Point::new(5, 35));
        assert_eq!(focused(&fields), [2]);
        click(&mock, &mut root, Point::new(95, 5));
        assert_eq!(focused(&fields), [1]);
        mock.dispatch(
            &mut root,
            &Event::Char {
                ch: 'x',
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(fields[1].with(TextInput::text), "x");
        assert_eq!(fields[2].with(TextInput::text), "");
    }

    #[test]
    fn tab_steps_through_nested_rows_and_wraps_at_the_root() {
        let (mut root, fields) = form();
        let mock = MockBackend::new(170, 50);
        mock.render(&mut root);
        // As the runtime does once it has laid the window out.
        root.focus_first();
        for expected in [1, 2, 0, 1] {
            mock.dispatch(&mut root, &press(NamedKey::Tab, false));
            assert_eq!(focused(&fields), [expected]);
        }
        for expected in [0, 2, 1] {
            mock.dispatch(&mut root, &press(NamedKey::Tab, true));
            assert_eq!(focused(&fields), [expected]);
        }
    }

    #[test]
    fn a_lone_editor_still_gets_its_tab() {
        let editor = TextEditor::new(Rect::sized(100, 50)).shared();
        let mut root = Column::new().add_fill(Row::new().add_fill(editor.clone()));
        let mock = MockBackend::new(100, 50);
        mock.render(&mut root);
        // As the runtime does once it has laid the window out.
        root.focus_first();
        mock.dispatch(&mut root, &press(NamedKey::Tab, false));
        mock.dispatch(
            &mut root,
            &Event::Char {
                ch: '\t',
                modifiers: Modifiers::default(),
            },
        );
        assert!(editor.with(|e| e.text().contains('\t')));
    }
}
