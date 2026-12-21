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
    /// As long as the child's natural size along the main axis.
    Natural,
    /// A share of what the fixed children leave.
    Fill,
}

impl SizeMode {
    /// [`Natural`](Self::Natural) as the [`Fixed`](Self::Fixed) length
    /// `natural` it stands for.
    pub(crate) fn resolve(self, natural: i32) -> Self {
        match self {
            Self::Natural => Self::Fixed(natural),
            mode => mode,
        }
    }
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

/// Take each child's size as it is now for its natural size: after the
/// children were [fit](crate::Widget::fit) to what they show.
pub(crate) fn refit(children: &mut [Child]) {
    for child in children {
        let b = child.widget.bounds();
        child.natural = Size::new(b.w, b.h);
    }
}

/// Where each of `modes` starts along an axis `length` long from `start`, and
/// how long it is, with `gap` between neighbours. The fill children share what
/// the fixed ones and the gaps leave, the last taking the rounding slack, so
/// together they cover the axis exactly.
///
/// `modes` are [resolved](SizeMode::resolve): a natural length counts as the
/// fixed length it is.
pub(crate) fn spans(modes: &[SizeMode], start: i32, length: i32, gap: i32) -> Vec<(i32, i32)> {
    let gaps = gap * (modes.len() as i32 - 1).max(0);
    let fixed: i32 = modes
        .iter()
        .map(|m| match m {
            SizeMode::Fixed(n) => *n,
            SizeMode::Natural | SizeMode::Fill => 0,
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
                SizeMode::Natural => 0,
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

/// Lay out the visible ones of `children` along an axis `length` long from
/// `start`, with `gap` between neighbours: `place` gets each child with where
/// it starts along the axis and how long it is there. A child that isn't
/// [visible](crate::Widget::is_visible) takes no room, and no gap.
pub(crate) fn lay_out(
    children: &mut [Child],
    main: impl Fn(Size) -> i32,
    start: i32,
    length: i32,
    gap: i32,
    mut place: impl FnMut(&mut Child, i32, i32),
) {
    let shown: Vec<usize> = (0..children.len())
        .filter(|&i| children[i].widget.is_visible())
        .collect();
    let modes: Vec<SizeMode> = shown
        .iter()
        .map(|&i| children[i].mode.resolve(main(children[i].natural)))
        .collect();
    for (i, (at, n)) in shown.into_iter().zip(spans(&modes, start, length, gap)) {
        place(&mut children[i], at, n);
    }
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
    let shown = children.iter().filter(|c| c.widget.is_visible());
    let gaps = gap * (shown.clone().count() as i32 - 1).max(0);
    let sum: i32 = shown
        .map(|c| match c.mode {
            SizeMode::Fixed(n) => n,
            SizeMode::Natural | SizeMode::Fill => main(c.natural),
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
    children
        .iter()
        .filter(|c| c.widget.is_visible())
        .map(|c| cross(c.natural))
        .max()
        .unwrap_or(0)
        + 2 * padding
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
    fn rows_and_columns_take_the_size_their_children_fit_to() {
        use crate::mock::MockBackend;
        use crate::{Button, Column, Font, Label, Rect, Row, Theme, WidgetExt, WindowConfig};

        let Ok(sans) = std::fs::read("tests/fonts/DejaVuSans.ttf") else {
            return;
        };
        let font = Font::from_sans_bytes(sans).expect("DejaVuSans.ttf");
        let theme = Theme::default();
        let size = theme.font_size;
        let name = font.measure("Name:", size);
        let line = font.measure("", size).1.ceil() as i32;
        let ok_w = font.measure_styled("OK", size, theme.button_style).0;
        let cancel_w = font
            .measure_styled("Cancel and close", size, theme.button_style)
            .0;

        let label = Label::fit("Name:").shared();
        let sunken = Label::fit("Name:").with_sunken_frame(true).shared();
        let ok = Button::fit("OK").shared();
        let cancel = Button::fit("Cancel and close").shared();
        let mut root = Column::new()
            .with_padding(10)
            .with_spacing(8)
            .with_align(Align::Start)
            .add(
                Row::new()
                    .with_spacing(4)
                    .with_align(Align::Center)
                    .add(label.clone())
                    .add(sunken.clone()),
            )
            .add(
                Row::new()
                    .with_spacing(4)
                    .add(ok.clone())
                    .add(cancel.clone()),
            );
        let backend = MockBackend::new(0, 0)
            .with_sans_font(font)
            .sized_for(&WindowConfig::new("Form"), &mut root);

        // As big as the text: the widest line across, a line down.
        let label_size = (name.0.ceil() as i32, line);
        assert_eq!((label.bounds().w, label.bounds().h), label_size);
        // A sunken label leaves room around it for its frame.
        assert_eq!(
            (sunken.bounds().w, sunken.bounds().h),
            (label_size.0 + 12, label_size.1 + 10)
        );
        // A short label makes a button of the narrowest width, a long one a
        // button that leaves room either side of it.
        assert_eq!((ok_w.ceil() as i32 + 24).max(72), ok.bounds().w);
        assert_eq!(cancel.bounds().w, cancel_w.ceil() as i32 + 24);
        assert_eq!(ok.bounds().h, line.max(12) + 12);

        // The window is as big as the column: what the rows need, padded.
        let rows_w = (2 * label_size.0 + 12 + 4).max(ok.bounds().w + 4 + cancel.bounds().w);
        let rows_h = label_size.1 + 10 + 8 + ok.bounds().h;
        assert_eq!(
            backend.logical_size(),
            crate::Size::new(10 + rows_w + 10, 10 + rows_h + 10)
        );

        // Laid out, the children keep the sizes they fit to.
        backend.render(&mut root);
        assert_eq!(
            cancel.bounds(),
            Rect::new(
                10 + ok.bounds().w + 4,
                10 + label_size.1 + 10 + 8,
                cancel.bounds().w,
                ok.bounds().h
            )
        );
    }

    #[test]
    fn fields_fit_a_line_of_text_and_what_they_are_to_hold() {
        use crate::mock::MockBackend;
        use crate::{Column, Dropdown, Font, Slider, TextInput, Theme, WidgetExt, WindowConfig};

        let Ok(sans) = std::fs::read("tests/fonts/DejaVuSans.ttf") else {
            return;
        };
        let font = Font::from_sans_bytes(sans).expect("DejaVuSans.ttf");
        let size = Theme::default().font_size;
        let digit = font.measure("0", size).0;
        let line = font.measure("", size).1.ceil() as i32;
        let widest = font.measure("return flight", size).0.ceil() as i32;

        let field = TextInput::fit(10).shared();
        let dropdown = Dropdown::fit()
            .with_items(["one-way", "return flight"])
            .shared();
        let slider = Slider::fit(0, 30).shared();
        let mut root = Column::new()
            .with_align(Align::Start)
            .add(field.clone())
            .add(dropdown.clone())
            .add(slider.clone());
        MockBackend::new(0, 0)
            .with_sans_font(font)
            .sized_for(&WindowConfig::new("Form"), &mut root);

        // Ten digits and the padding either side, a line and the room above
        // and below it.
        let field_w = digit.ceil() as i32 * 10 + 8;
        assert_eq!((field.bounds().w, field.bounds().h), (field_w, line + 10));
        // The widest item, padded inside the border, beside a square arrow
        // button as tall as the field.
        let h = line + 10;
        assert_eq!(
            (dropdown.bounds().w, dropdown.bounds().h),
            (2 + 5 + widest + 5 + h, h)
        );
        // A slider has nothing to measure: a standard one.
        assert_eq!((slider.bounds().w, slider.bounds().h), (150, 20));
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
