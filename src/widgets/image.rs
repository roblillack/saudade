use crate::geometry::{Color, Rect};
use crate::painter::Painter;
use crate::redraw::Redraw;
use crate::theme::Theme;
use crate::widget::Widget;

/// Static ARGB32 pixel buffer drawn at an absolute position. Alpha == 0 means
/// "transparent — skip the pixel". This is the workhorse for small retro
/// glyphs/logos that you draw procedurally.
///
/// Drawing into it — [`set_pixel`](Self::set_pixel),
/// [`fill_rect`](Self::fill_rect), [`pixels_mut`](Self::pixels_mut) —
/// repaints it, from wherever that happens.
pub struct Image {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    pixels: Vec<u32>,
    redraw: Redraw,
}

impl Image {
    pub fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        let len = (width.max(0) * height.max(0)) as usize;
        Self {
            x,
            y,
            width,
            height,
            pixels: vec![0; len],
            redraw: Redraw::new(),
        }
    }

    pub fn from_pixels(x: i32, y: i32, width: i32, height: i32, pixels: Vec<u32>) -> Self {
        debug_assert_eq!(pixels.len(), (width * height) as usize);
        Self {
            x,
            y,
            width,
            height,
            pixels,
            redraw: Redraw::new(),
        }
    }

    pub fn width(&self) -> i32 {
        self.width
    }

    pub fn height(&self) -> i32 {
        self.height
    }

    /// The pixels, row by row, `width × height` of them.
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    /// The pixels to draw into, row by row. The image is repainted, whatever
    /// is done with them.
    pub fn pixels_mut(&mut self) -> &mut [u32] {
        self.redraw.request();
        &mut self.pixels
    }

    /// Move the image's top-left corner to `x`, `y`, repainting where it was
    /// and where it is.
    pub fn set_position(&mut self, x: i32, y: i32) {
        if (x, y) != (self.x, self.y) {
            (self.x, self.y) = (x, y);
            self.redraw.request_moved();
        }
    }

    pub fn set_pixel(&mut self, px: i32, py: i32, color: Color) {
        if px < 0 || py < 0 || px >= self.width || py >= self.height {
            return;
        }
        let pixel = &mut self.pixels[(py * self.width + px) as usize];
        if *pixel != color.0 {
            *pixel = color.0;
            self.redraw
                .request_rect(Rect::new(self.x + px, self.y + py, 1, 1));
        }
    }

    pub fn fill_rect(&mut self, rect: Rect, color: Color) {
        let x0 = rect.x.max(0);
        let y0 = rect.y.max(0);
        let x1 = rect.right().min(self.width);
        let y1 = rect.bottom().min(self.height);
        if x1 > x0 && y1 > y0 {
            self.redraw
                .request_rect(Rect::new(self.x + x0, self.y + y0, x1 - x0, y1 - y0));
        }
        for y in y0..y1 {
            let row = (y * self.width) as usize;
            for x in x0..x1 {
                self.pixels[row + x as usize] = color.0;
            }
        }
    }
}

impl Widget for Image {
    fn bounds(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }

    /// An image keeps its size: it sits in the middle of the rect it is given.
    fn layout(&mut self, bounds: Rect) {
        self.set_position(
            bounds.x + (bounds.w - self.width) / 2,
            bounds.y + (bounds.h - self.height) / 2,
        );
    }

    fn redraw_handle(&self) -> Option<&Redraw> {
        Some(&self.redraw)
    }

    fn paint(&mut self, painter: &mut Painter, _theme: &Theme) {
        painter.track(&self.redraw, self.paint_bounds());
        for py in 0..self.height {
            for px in 0..self.width {
                let color = Color(self.pixels[(py * self.width + px) as usize]);
                if color.alpha() == 0 {
                    continue;
                }
                painter.pixel(self.x + px, self.y + py, color);
            }
        }
    }
}
