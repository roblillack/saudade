#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    pub x: i32,
    pub y: i32,
}

impl Point {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Size {
    pub w: i32,
    pub h: i32,
}

impl Size {
    pub const fn new(w: i32, h: i32) -> Self {
        Self { w, h }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self { x, y, w, h }
    }

    pub const fn from_xywh(x: i32, y: i32, w: i32, h: i32) -> Self {
        Self::new(x, y, w, h)
    }

    /// A rect `w` × `h` at the origin: the size of a widget that a
    /// [`Row`](crate::Row) or [`Column`](crate::Column) places, which only
    /// reads the size.
    pub const fn sized(w: i32, h: i32) -> Self {
        Self::new(0, 0, w, h)
    }

    pub fn contains(&self, p: Point) -> bool {
        p.x >= self.x && p.x < self.x + self.w && p.y >= self.y && p.y < self.y + self.h
    }

    pub fn inset(&self, n: i32) -> Self {
        Self {
            x: self.x + n,
            y: self.y + n,
            w: (self.w - 2 * n).max(0),
            h: (self.h - 2 * n).max(0),
        }
    }

    pub fn right(&self) -> i32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> i32 {
        self.y + self.h
    }

    /// Whether `self` and `other` share any pixel. Rectangles that only
    /// meet along an edge don't.
    pub fn intersects(&self, other: Rect) -> bool {
        self.x < other.right()
            && other.x < self.right()
            && self.y < other.bottom()
            && other.y < self.bottom()
    }

    /// The part `self` and `other` share, or `None` if they share no pixel.
    pub fn intersection(&self, other: Rect) -> Option<Rect> {
        let x0 = self.x.max(other.x);
        let y0 = self.y.max(other.y);
        let x1 = self.right().min(other.right());
        let y1 = self.bottom().min(other.bottom());
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }

    /// The smallest rectangle holding both `self` and `other`.
    pub fn union(&self, other: Rect) -> Rect {
        let x0 = self.x.min(other.x);
        let y0 = self.y.min(other.y);
        let x1 = self.right().max(other.right());
        let y1 = self.bottom().max(other.bottom());
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color(pub u32);

impl Color {
    pub const fn argb(a: u8, r: u8, g: u8, b: u8) -> Self {
        Color(((a as u32) << 24) | ((r as u32) << 16) | ((g as u32) << 8) | b as u32)
    }

    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::argb(0xFF, r, g, b)
    }

    pub const fn alpha(self) -> u8 {
        (self.0 >> 24) as u8
    }

    pub const fn red(self) -> u8 {
        (self.0 >> 16) as u8
    }

    pub const fn green(self) -> u8 {
        (self.0 >> 8) as u8
    }

    pub const fn blue(self) -> u8 {
        self.0 as u8
    }

    /// The color `t` of the way from `self` to `other`, channel by channel
    /// (alpha included): `0.0` is `self`, `1.0` is `other`. For a shade that
    /// should follow the theme rather than be pinned — a grid line a little
    /// darker than the background on a light theme is a little lighter on a
    /// dark one when it is mixed toward the text color:
    ///
    /// ```
    /// # use saudade::*;
    /// let grid = Color::WHITE.mix(Color::BLACK, 0.25);
    /// assert_eq!(grid, Color::rgb(0xBF, 0xBF, 0xBF));
    /// ```
    pub fn mix(self, other: Color, t: f32) -> Color {
        let t = t.clamp(0.0, 1.0);
        let channel = |shift: u32| {
            let a = ((self.0 >> shift) & 0xFF) as f32;
            let b = ((other.0 >> shift) & 0xFF) as f32;
            ((a + (b - a) * t).round() as u32) << shift
        };
        Color(channel(24) | channel(16) | channel(8) | channel(0))
    }

    pub const TRANSPARENT: Color = Color(0);
    pub const BLACK: Color = Color::rgb(0x00, 0x00, 0x00);
    pub const WHITE: Color = Color::rgb(0xFF, 0xFF, 0xFF);
    pub const LIGHT_GRAY: Color = Color::rgb(0xC0, 0xC0, 0xC0);
    pub const MID_GRAY: Color = Color::rgb(0x80, 0x80, 0x80);
    pub const DARK_GRAY: Color = Color::rgb(0x40, 0x40, 0x40);
    pub const NAVY: Color = Color::rgb(0x00, 0x00, 0x80);
    pub const RED: Color = Color::rgb(0xCC, 0x00, 0x00);
    pub const GREEN: Color = Color::rgb(0x00, 0xA0, 0x00);
    pub const YELLOW: Color = Color::rgb(0xCC, 0xCC, 0x00);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rects_meet_only_where_they_share_pixels() {
        let a = Rect::new(0, 0, 10, 10);
        assert!(a.intersects(Rect::new(9, 9, 5, 5)));
        assert!(
            !a.intersects(Rect::new(10, 0, 5, 5)),
            "an edge is not a pixel"
        );
        assert_eq!(
            a.intersection(Rect::new(5, -5, 10, 10)),
            Some(Rect::new(5, 0, 5, 5))
        );
        assert_eq!(a.intersection(Rect::new(10, 0, 5, 5)), None);
        assert_eq!(a.union(Rect::new(20, 5, 5, 10)), Rect::new(0, 0, 25, 15));
    }
}
