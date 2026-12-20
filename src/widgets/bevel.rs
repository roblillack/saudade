use crate::geometry::Rect;
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::Widget;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BevelStyle {
    /// Two-line etched horizontal divider — shadow over highlight.
    EtchedLine,
    /// Raised 3D frame (light top/left, dark bottom/right).
    Raised,
    /// Sunken 3D frame (dark top/left, light bottom/right).
    Sunken,
}

/// Decorative chrome: a thin etched line or a 3D frame.
pub struct Bevel {
    rect: Rect,
    style: BevelStyle,
    redraw: Redraw,
}

impl Bevel {
    pub fn etched_line(x: i32, y: i32, w: i32) -> Self {
        Self {
            rect: Rect::new(x, y, w, 2),
            style: BevelStyle::EtchedLine,
            redraw: Redraw::new(),
        }
    }

    /// A 2-px-tall horizontal etched divider for layout containers such as
    /// [`Column`](crate::Column) and [`Form::full_width`](crate::Form::full_width),
    /// stretching to whatever width it is laid out into.
    pub fn horizontal() -> Self {
        Self::etched_line(0, 0, 0)
    }

    pub fn raised(rect: Rect) -> Self {
        Self {
            rect,
            style: BevelStyle::Raised,
            redraw: Redraw::new(),
        }
    }

    pub fn sunken(rect: Rect) -> Self {
        Self {
            rect,
            style: BevelStyle::Sunken,
            redraw: Redraw::new(),
        }
    }

    pub fn style(&self) -> BevelStyle {
        self.style
    }

    pub fn set_style(&mut self, style: BevelStyle) {
        if style != self.style {
            self.style = style;
            self.redraw.request();
        }
    }

    /// Move the bevel to `rect`, repainting where it was and where it is.
    pub fn set_rect(&mut self, rect: Rect) {
        if rect != self.rect {
            self.rect = rect;
            self.redraw.request_moved();
        }
    }
}

impl Widget for Bevel {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn layout(&mut self, bounds: Rect) {
        self.set_rect(bounds);
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        match self.style {
            BevelStyle::EtchedLine => {
                painter.etched_h_line(self.rect.x, self.rect.y, self.rect.w, theme);
            }
            BevelStyle::Raised => {
                painter.raised_bevel(self.rect, theme.highlight, theme.shadow);
            }
            BevelStyle::Sunken => {
                painter.sunken_bevel(self.rect, theme.highlight, theme.shadow);
            }
        }
    }
}
