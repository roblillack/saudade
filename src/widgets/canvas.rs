use std::ops::{Deref, DerefMut};

use crate::event::{Event, EventCtx};
use crate::geometry::Rect;
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::Widget;

/// What a [`Canvas`] shows, and how it answers the pointer: the part of a
/// widget of the app's own that is the app's own. The canvas keeps the
/// rectangle a row or column gives it, draws its frame, and clips the drawing
/// to what is inside.
///
/// A closure that paints is a `Drawing`, for a canvas that only shows
/// something:
///
/// ```
/// # use saudade::*;
/// let swatch = Canvas::new(|painter: &mut Painter, _: &Theme, area: Rect| {
///     painter.fill_rect(area, Color::RED)
/// })
/// .with_size(32, 32);
/// ```
pub trait Drawing {
    /// Paint into `area`: the canvas's rectangle, inside its frame if it
    /// [has one](Canvas::with_sunken_frame). The painter is clipped to it.
    fn paint(&mut self, painter: &mut Painter, theme: &Theme, area: Rect);

    /// Handle `event`, which happened on the canvas, whose drawing is in
    /// `area`. Ask for a repaint of what changed with
    /// [`EventCtx::request_paint_rect`]. Default: nothing.
    fn event(&mut self, _event: &Event, _ctx: &mut EventCtx, _area: Rect) {}
}

impl<F: FnMut(&mut Painter, &Theme, Rect)> Drawing for F {
    fn paint(&mut self, painter: &mut Painter, theme: &Theme, area: Rect) {
        self(painter, theme, area)
    }
}

/// A widget the app draws itself: a [`Drawing`] in the rectangle a row or
/// column gives it — as big as is left with `add_fill` — optionally in a
/// sunken frame, like the 7GUIs circle drawer's:
///
/// ```
/// # use saudade::*;
/// struct Dot {
///     at: Option<Point>,
/// }
///
/// impl Drawing for Dot {
///     fn paint(&mut self, painter: &mut Painter, theme: &Theme, _area: Rect) {
///         if let Some(at) = self.at {
///             painter.fill_ellipse(Rect::new(at.x - 4, at.y - 4, 9, 9), theme.text);
///         }
///     }
///
///     fn event(&mut self, event: &Event, ctx: &mut EventCtx, area: Rect) {
///         if let Event::PointerDown { pos, .. } = *event {
///             self.at = Some(pos);
///             ctx.request_paint_rect(area);
///         }
///     }
/// }
///
/// let root = Column::new()
///     .with_padding(12)
///     .add_fill(Canvas::new(Dot { at: None }).with_sunken_frame(true));
/// ```
///
/// The canvas dereferences to its drawing, so a handler a wrapper around it
/// hands it to — [`with_context_menu`](crate::WidgetExt::with_context_menu)'s,
/// say — reaches the drawing's state directly, and asks for a repaint with
/// [`repaint`](Self::repaint).
///
/// A drawing that takes the keyboard focus, or holds widgets of its own, is
/// better written as a [`Widget`].
pub struct Canvas<D> {
    rect: Rect,
    drawing: D,
    sunken: bool,
    redraw: Redraw,
}

impl<D: Drawing> Canvas<D> {
    /// A canvas showing `drawing`, of no size of its own: for a row or
    /// column to give it one — see [`with_size`](Self::with_size).
    pub fn new(drawing: D) -> Self {
        Self {
            rect: Rect::sized(0, 0),
            drawing,
            sunken: false,
            redraw: Redraw::new(),
        }
    }

    /// Make the canvas this big until a row or column lays it out: what it
    /// asks a row or column for with `add`, and what a window as big as its
    /// root opens at.
    pub fn with_size(mut self, width: i32, height: i32) -> Self {
        self.rect = Rect::new(self.rect.x, self.rect.y, width, height);
        self
    }

    /// Set the drawing in a sunken frame on the window's background, the way
    /// a field is: a drawing surface.
    pub fn with_sunken_frame(mut self, sunken: bool) -> Self {
        self.sunken = sunken;
        self
    }

    /// Where the drawing goes: the canvas's rectangle, inside its frame if
    /// it has one.
    pub fn area(&self) -> Rect {
        if self.sunken {
            self.rect.inset(1)
        } else {
            self.rect
        }
    }

    /// Repaint the canvas, from wherever its drawing was changed.
    pub fn repaint(&self) {
        self.redraw.request();
    }

    /// The drawing, for a caller that wants it whole rather than through the
    /// canvas.
    pub fn into_drawing(self) -> D {
        self.drawing
    }
}

impl<D> Deref for Canvas<D> {
    type Target = D;
    fn deref(&self) -> &D {
        &self.drawing
    }
}

impl<D> DerefMut for Canvas<D> {
    fn deref_mut(&mut self) -> &mut D {
        &mut self.drawing
    }
}

impl<D: Drawing> Widget for Canvas<D> {
    fn bounds(&self) -> Rect {
        self.rect
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn layout(&mut self, bounds: Rect) {
        if bounds != self.rect {
            self.redraw.request_moved();
        }
        self.rect = bounds;
    }

    fn paint(&mut self, painter: &mut Painter, theme: &Theme) {
        painter.track(&self.redraw, self.rect);
        if self.sunken {
            painter.fill_rect(self.rect, theme.background);
            painter.sunken_bevel(self.rect, theme.highlight, theme.shadow);
            painter.stroke_rect(self.rect, theme.border);
        }
        let area = self.area();
        let saved = painter.push_clip(area);
        self.drawing.paint(painter, theme, area);
        painter.restore_clip(saved);
    }

    fn event(&mut self, event: &Event, ctx: &mut EventCtx) {
        let area = self.area();
        self.drawing.event(event, ctx, area);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockBackend;
    use crate::{Column, Modifiers, MouseButton, Point, WidgetExt, shared};

    struct Taps {
        at: Vec<Point>,
        area: Option<Rect>,
    }

    impl Drawing for Taps {
        fn paint(&mut self, _: &mut Painter, _: &Theme, area: Rect) {
            self.area = Some(area);
        }

        fn event(&mut self, event: &Event, _: &mut EventCtx, _: Rect) {
            if let Event::PointerDown { pos, .. } = *event {
                self.at.push(pos);
            }
        }
    }

    #[test]
    fn a_canvas_hands_its_drawing_the_room_it_was_given_inside_its_frame() {
        let canvas = Canvas::new(Taps {
            at: Vec::new(),
            area: None,
        })
        .with_sunken_frame(true)
        .shared();
        let mut root = Column::new().with_padding(10).add_fill(canvas.clone());
        let mock = MockBackend::new(100, 80);
        mock.render(&mut root);
        assert_eq!(canvas.bounds(), Rect::new(10, 10, 80, 60));
        assert_eq!(canvas.with(|c| c.area), Some(Rect::new(11, 11, 78, 58)));

        mock.dispatch(
            &mut root,
            &Event::PointerDown {
                pos: Point::new(40, 30),
                button: MouseButton::Left,
                modifiers: Modifiers::default(),
            },
        );
        assert_eq!(canvas.with(|c| c.at.clone()), [Point::new(40, 30)]);
    }

    #[test]
    fn a_closure_paints_a_canvas_of_the_size_it_was_given() {
        let painted = shared(None);
        let canvas = Canvas::new({
            let painted = painted.clone();
            move |_: &mut Painter, _: &Theme, area: Rect| painted.set(Some(area))
        })
        .with_size(32, 24);
        let mut root = Column::new().with_align(crate::Align::Start).add(canvas);
        MockBackend::new(100, 80).render(&mut root);
        assert_eq!(painted.get(), Some(Rect::new(0, 0, 32, 24)));
    }
}
