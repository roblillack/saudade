//! What [`Row`](super::Row) and [`Column`](super::Column) share: dividing one
//! axis among their children, and placing each across the other.

use crate::geometry::Size;
use crate::widget::Widget;

/// Where a [`Row`](super::Row) or [`Column`](super::Column) puts a child
/// across it: a row's children up and down, a column's left and right.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    /// As tall as the row, as wide as the column.
    #[default]
    Stretch,
    /// At the top of the row, the left of the column, as big as the child was
    /// built.
    Start,
    /// In the middle, as big as the child was built.
    Center,
    /// At the bottom of the row, the right of the column, as big as the child
    /// was built.
    End,
}

#[derive(Clone, Copy)]
pub(crate) enum SizeMode {
    /// As long as this along the main axis.
    Fixed(i32),
    /// A share of what the fixed children leave.
    Fill,
}

pub(crate) struct Child {
    pub(crate) widget: Box<dyn Widget>,
    pub(crate) mode: SizeMode,
    /// The child's size as it was built, for [`Align`] and the container's own
    /// natural size.
    pub(crate) natural: Size,
}

impl super::focus::Slot for Child {
    fn widget(&self) -> &dyn Widget {
        self.widget.as_ref()
    }
    fn widget_mut(&mut self) -> &mut dyn Widget {
        self.widget.as_mut()
    }
}

impl Child {
    pub(crate) fn new(widget: Box<dyn Widget>, mode: SizeMode) -> Self {
        let b = widget.bounds();
        Self {
            widget,
            mode,
            natural: Size::new(b.w, b.h),
        }
    }
}

/// Where each of `modes` starts along an axis `length` long from `start`, and
/// how long it is, with `gap` between neighbours. The fill children share what
/// the fixed ones and the gaps leave, the last taking the rounding slack, so
/// together they cover the axis exactly.
pub(crate) fn spans(modes: &[SizeMode], start: i32, length: i32, gap: i32) -> Vec<(i32, i32)> {
    let gaps = gap * (modes.len() as i32 - 1).max(0);
    let fixed: i32 = modes
        .iter()
        .map(|m| match m {
            SizeMode::Fixed(n) => *n,
            SizeMode::Fill => 0,
        })
        .sum();
    let fill_count = modes.iter().filter(|m| matches!(m, SizeMode::Fill)).count() as i32;
    let leftover = (length - fixed - gaps).max(0);
    let (each, extra) = if fill_count > 0 {
        (leftover / fill_count, leftover % fill_count)
    } else {
        (0, 0)
    };

    let mut at = start;
    let mut fill_seen = 0;
    modes
        .iter()
        .map(|m| {
            let n = match m {
                SizeMode::Fixed(n) => *n,
                SizeMode::Fill => {
                    fill_seen += 1;
                    if fill_seen == fill_count {
                        each + extra
                    } else {
                        each
                    }
                }
            };
            let span = (at, n);
            at += n + gap;
            span
        })
        .collect()
}

/// Where a child `natural` long goes across an axis `length` long from
/// `start`, and how long it is there.
pub(crate) fn across(align: Align, start: i32, length: i32, natural: i32) -> (i32, i32) {
    let n = natural.min(length);
    match align {
        Align::Stretch => (start, length),
        Align::Start => (start, n),
        Align::Center => (start + (length - n) / 2, n),
        Align::End => (start + length - n, n),
    }
}

/// The length along the main axis that gives every child its natural length
/// (`main` of its natural size), with `gap` between them and `padding` at
/// both ends.
pub(crate) fn natural_length(
    children: &[Child],
    main: impl Fn(Size) -> i32,
    gap: i32,
    padding: i32,
) -> i32 {
    let gaps = gap * (children.len() as i32 - 1).max(0);
    let sum: i32 = children
        .iter()
        .map(|c| match c.mode {
            SizeMode::Fixed(n) => n,
            SizeMode::Fill => main(c.natural),
        })
        .sum();
    sum + gaps + 2 * padding
}

/// The breadth across that fits every child's natural breadth (`cross` of its
/// natural size), with `padding` at both sides.
pub(crate) fn natural_breadth(
    children: &[Child],
    cross: impl Fn(Size) -> i32,
    padding: i32,
) -> i32 {
    children.iter().map(|c| cross(c.natural)).max().unwrap_or(0) + 2 * padding
}

#[cfg(test)]
mod tests {
    use super::*;
    use SizeMode::{Fill, Fixed};

    #[test]
    fn fill_children_share_what_the_fixed_ones_and_the_gaps_leave() {
        assert_eq!(
            spans(&[Fixed(20), Fill, Fixed(10), Fill], 5, 100, 4),
            [(5, 20), (29, 29), (62, 10), (76, 29)]
        );
        // The last fill child takes the slack.
        assert_eq!(
            spans(&[Fill, Fill, Fill], 0, 10, 0),
            [(0, 3), (3, 3), (6, 4)]
        );
        assert_eq!(spans(&[], 0, 10, 4), []);
    }

    #[test]
    fn rows_and_columns_lay_out_their_children_at_their_own_size() {
        use crate::{Button, Column, Label, Rect, Row, Shared, TextInput, WidgetExt};

        let label = Label::new(Rect::sized(60, 16), "Name:").shared();
        let input = TextInput::new(Rect::sized(90, 24)).shared();
        let ok = Button::new(Rect::sized(80, 26), "OK").shared();
        let mut root = Column::new()
            .with_padding(10)
            .with_spacing(8)
            .add(
                Row::new()
                    .with_spacing(4)
                    .with_align(Align::Center)
                    .add(label.clone())
                    .add(input.clone()),
            )
            .add(ok.clone());
        // Before it is laid out, a column is as big as its children need.
        assert_eq!(
            root.bounds(),
            Rect::new(0, 0, 10 + 60 + 4 + 90 + 10, 10 + 24 + 8 + 26 + 10)
        );

        root.layout(Rect::new(0, 0, 200, 100));
        fn at<W: Widget + 'static>(w: &Shared<W>) -> Rect {
            w.bounds()
        }
        assert_eq!(at(&label), Rect::new(10, 14, 60, 16));
        assert_eq!(at(&input), Rect::new(74, 10, 90, 24));
        // Stretched across the column.
        assert_eq!(at(&ok), Rect::new(10, 42, 180, 26));
    }

    #[test]
    fn a_child_goes_where_it_is_aligned_no_bigger_than_the_axis() {
        assert_eq!(across(Align::Stretch, 10, 30, 20), (10, 30));
        assert_eq!(across(Align::Start, 10, 30, 20), (10, 20));
        assert_eq!(across(Align::Center, 10, 30, 20), (15, 20));
        assert_eq!(across(Align::End, 10, 30, 20), (20, 20));
        assert_eq!(across(Align::Center, 10, 30, 50), (10, 30));
    }
}
