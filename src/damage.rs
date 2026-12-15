//! Which part of a window has to be painted again.
//!
//! A widget that knows its change stays inside a rectangle reports it with
//! [`EventCtx::request_paint_rect`](crate::EventCtx::request_paint_rect); the
//! runtime then repaints only there. The widget tree is still painted in full,
//! but with the painter clipped to the damage, so every fill, glyph and image
//! outside it costs a bounds check and nothing more — and the pixels outside
//! are left as the last frame had them.
//!
//! [`EventCtx::request_paint`](crate::EventCtx::request_paint), which says
//! nothing about where, repaints the whole window as it always did.

use crate::geometry::{Point, Rect};

/// How many separate rectangles a [`Damage`] keeps before it merges the two
/// closest. A handful covers what one frame usually changes (a caret, the
/// button the pointer left and the one it entered, a clock) without the
/// widget tree having to be walked once per rectangle.
const MAX_RECTS: usize = 4;

/// The part of a window to repaint: nothing, a few rectangles in the root
/// widget's logical coordinates, or all of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Damage {
    full: bool,
    len: u8,
    /// One spare, for the rectangle being added before a pair is merged.
    rects: [Rect; MAX_RECTS + 1],
}

impl Default for Damage {
    fn default() -> Self {
        Self::NONE
    }
}

impl Damage {
    /// Nothing to repaint.
    pub const NONE: Self = Self {
        full: false,
        len: 0,
        rects: [Rect::new(0, 0, 0, 0); MAX_RECTS + 1],
    };

    /// The whole window.
    pub const FULL: Self = Self {
        full: true,
        ..Self::NONE
    };

    /// Just `rect`.
    pub fn rect(rect: Rect) -> Self {
        let mut damage = Self::NONE;
        damage.add(rect);
        damage
    }

    /// Whether there is nothing to repaint.
    pub fn is_empty(&self) -> bool {
        !self.full && self.len == 0
    }

    /// Whether the whole window is to be repainted.
    pub fn is_full(&self) -> bool {
        self.full
    }

    /// The rectangles to repaint — empty when [`Self::is_full`], which covers
    /// everything anyway.
    pub fn rects(&self) -> &[Rect] {
        if self.full {
            &[]
        } else {
            &self.rects[..self.len as usize]
        }
    }

    /// The smallest rectangle holding all of the damage, or `None` when there
    /// is none or it is the whole window.
    pub fn bounds(&self) -> Option<Rect> {
        self.rects().iter().copied().reduce(|a, b| a.union(b))
    }

    /// Whether any of the damage lies over `rect`.
    pub fn intersects(&self, rect: Rect) -> bool {
        self.full || self.rects().iter().any(|r| r.intersects(rect))
    }

    /// Whether the damage covers `point`.
    pub fn contains(&self, point: Point) -> bool {
        self.full || self.rects().iter().any(|r| r.contains(point))
    }

    /// Repaint the whole window.
    pub fn add_full(&mut self) {
        *self = Self::FULL;
    }

    /// Repaint `rect` too. A rectangle that touches one already held is
    /// merged into it; past four rectangles the two whose union adds the
    /// least area are merged.
    pub fn add(&mut self, rect: Rect) {
        if self.full || rect.w <= 0 || rect.h <= 0 {
            return;
        }
        let mut rect = rect;
        // Fold in everything it touches, which may in turn touch more.
        let mut i = 0;
        while i < self.len as usize {
            if touches(self.rects[i], rect) {
                rect = rect.union(self.rects[i]);
                self.remove(i);
                i = 0;
            } else {
                i += 1;
            }
        }
        self.rects[self.len as usize] = rect;
        self.len += 1;
        if (self.len as usize) > MAX_RECTS {
            self.merge_closest();
        }
    }

    /// Everything `other` covers as well.
    pub fn merge(&mut self, other: &Damage) {
        if other.full {
            self.add_full();
        } else {
            for &rect in other.rects() {
                self.add(rect);
            }
        }
    }

    fn remove(&mut self, i: usize) {
        let len = self.len as usize;
        self.rects.copy_within(i + 1..len, i);
        self.len -= 1;
    }

    /// Merge the pair of rectangles whose union adds the least area.
    fn merge_closest(&mut self) {
        let len = self.len as usize;
        let mut best = (0, 1, i64::MAX);
        for a in 0..len {
            for b in a + 1..len {
                let u = self.rects[a].union(self.rects[b]);
                let grown = area(u) - area(self.rects[a]) - area(self.rects[b]);
                if grown < best.2 {
                    best = (a, b, grown);
                }
            }
        }
        let (a, b, _) = best;
        self.rects[a] = self.rects[a].union(self.rects[b]);
        self.remove(b);
    }
}

fn area(r: Rect) -> i64 {
    r.w as i64 * r.h as i64
}

/// Overlapping or sharing an edge: close enough that keeping the two apart
/// saves nothing.
fn touches(a: Rect, b: Rect) -> bool {
    a.x <= b.right() && b.x <= a.right() && a.y <= b.bottom() && b.y <= a.bottom()
}

/// A physical-pixel rectangle `(x0, y0, x1, y1)`, end exclusive.
pub(crate) type PhysRect = (i32, i32, i32, i32);

/// `rects` merged the way a [`Damage`] merges its own: touching ones into one,
/// and past a handful the two closest. The tree is painted once per rectangle,
/// so a buffer that fell behind by several frames repaints at most
/// [`MAX_RECTS`] times rather than once per frame it missed. Only the Wayland
/// backend keeps buffers that fall behind.
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) fn merge_phys(rects: &[PhysRect]) -> Vec<PhysRect> {
    let mut damage = Damage::NONE;
    for &(x0, y0, x1, y1) in rects {
        damage.add(Rect::new(x0, y0, x1 - x0, y1 - y0));
    }
    damage
        .rects()
        .iter()
        .map(|r| (r.x, r.y, r.right(), r.bottom()))
        .collect()
}

/// The part `a` and `b` share, or `None` if they share no pixel.
pub(crate) fn intersect_phys(a: PhysRect, b: PhysRect) -> Option<PhysRect> {
    let r = (a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (r.2 > r.0 && r.3 > r.1).then_some(r)
}

/// The device pixels drawing inside the logical rectangle `r` at `scale` can
/// touch, relative to the logical origin: `r` grown outward to whole device
/// pixels, plus one more all round for the anti-aliased edge of a shape or
/// glyph that leans a fraction over its logical bounds.
pub(crate) fn device_reach(r: Rect, scale: f32) -> PhysRect {
    (
        (r.x as f32 * scale).floor() as i32 - 1,
        (r.y as f32 * scale).floor() as i32 - 1,
        (r.right() as f32 * scale).ceil() as i32 + 1,
        (r.bottom() as f32 * scale).ceil() as i32 + 1,
    )
}

/// `damage` in the physical pixels of a buffer `width × height` whose logical
/// origin sits at `origin` and which is drawn at `scale`: each rectangle's
/// [`device_reach`], clipped to the buffer. Empty rectangles are dropped.
pub(crate) fn to_physical(
    damage: &Damage,
    scale: f32,
    origin: (i32, i32),
    width: i32,
    height: i32,
) -> Vec<PhysRect> {
    damage
        .rects()
        .iter()
        .filter_map(|&r| {
            let (x0, y0, x1, y1) = device_reach(r, scale);
            let moved = (x0 + origin.0, y0 + origin.1, x1 + origin.0, y1 + origin.1);
            intersect_phys(moved, (0, 0, width, height))
        })
        .collect()
}

/// Whether `SAUDADE_CHECK_DAMAGE` is set (to anything but `0`). Every frame
/// is then painted whole as well, offscreen, and two things are checked,
/// with whatever fails reported on stderr:
///
/// - a frame repainted in part must match the same frame painted whole
///   ([`report_stale`]) — or a widget changed more than it gave
///   [`EventCtx::request_paint_rect`](crate::EventCtx::request_paint_rect),
///   or a backend lost track of what its buffer holds;
/// - nothing may have changed since the last frame outside the damage the
///   window system was told about ([`DamageCheck`]) — or the window system
///   keeps showing what was there, even where the buffer itself is right.
///
/// Costs a full frame every frame, so it is for debugging only.
pub(crate) fn checking() -> bool {
    static CHECKING: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CHECKING.get_or_init(|| std::env::var_os("SAUDADE_CHECK_DAMAGE").is_some_and(|v| v != "0"))
}

/// Whether `SAUDADE_CHECK_DAMAGE=verbose`: frames that pass are reported too.
fn verbose() -> bool {
    std::env::var_os("SAUDADE_CHECK_DAMAGE").is_some_and(|v| v == "verbose")
}

/// How many pixels of `area` differ between `a` and `b`, both `width` wide,
/// leaving out those inside any of `skip` — and the first that does.
pub(crate) fn differing(
    a: &[u32],
    b: &[u32],
    width: i32,
    area: PhysRect,
    skip: &[PhysRect],
) -> Option<(usize, (i32, i32))> {
    let (x0, y0, x1, y1) = area;
    let mut count = 0usize;
    let mut first = None;
    for y in y0..y1 {
        let row = (y * width) as usize;
        for x in x0..x1 {
            let i = row + x as usize;
            if a[i] != b[i]
                && !skip
                    .iter()
                    .any(|&(sx0, sy0, sx1, sy1)| x >= sx0 && x < sx1 && y >= sy0 && y < sy1)
            {
                count += 1;
                first.get_or_insert((x, y));
            }
        }
    }
    first.map(|first| (count, first))
}

/// Report on stderr where `partial` — a frame repainted where `damage` said —
/// differs from `full`, the same frame painted whole, within `area`; nothing
/// if they agree. Both are `width` pixels wide.
pub(crate) fn report_stale(
    partial: &[u32],
    full: &[u32],
    width: i32,
    area: PhysRect,
    damage: &Damage,
) {
    if let Some((stale, (x, y))) = differing(partial, full, width, area, &[]) {
        eprintln!(
            "saudade: {stale} stale pixels after repainting {:?} (first at device pixel {x}, {y})",
            damage.rects()
        );
    } else if verbose() {
        eprintln!("saudade: repainted {:?}, no stale pixels", damage.rects());
    }
}

/// The second half of `SAUDADE_CHECK_DAMAGE` (see [`checking`]): a window's
/// last frame, painted whole, to tell what changed since.
///
/// Comparing a frame repainted in part with the same frame painted whole
/// can't see a change the damage missed when the buffer was painted whole
/// anyway — as one fresh from the pool, or one that fell behind by more than
/// a few rectangles, is — while the window system was still told only of the
/// damage. This compares frame with frame instead.
#[derive(Default)]
pub(crate) struct DamageCheck {
    last: Vec<u32>,
    width: i32,
    height: i32,
}

impl DamageCheck {
    /// `frame`, painted whole and `width × height`, is being presented, with
    /// the window system told that only `reported` changed (`None` for
    /// everything). Report on stderr any pixel of `area` that changed
    /// elsewhere since the last frame.
    pub(crate) fn presented(
        &mut self,
        frame: &[u32],
        width: i32,
        height: i32,
        area: PhysRect,
        reported: Option<&[PhysRect]>,
    ) {
        let comparable = self.width == width && self.height == height && !self.last.is_empty();
        if let (true, Some(reported)) = (comparable, reported) {
            if let Some((count, (x, y))) = differing(&self.last, frame, width, area, reported) {
                eprintln!(
                    "saudade: {count} pixels changed outside the damage reported to the window \
                     system, {reported:?} (first at device pixel {x}, {y})"
                );
            } else if verbose() {
                eprintln!("saudade: reported {reported:?}, nothing changed outside it");
            }
        }
        self.last.clear();
        self.last.extend_from_slice(frame);
        (self.width, self.height) = (width, height);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_full() {
        assert!(Damage::NONE.is_empty());
        assert!(Damage::FULL.is_full());
        let mut d = Damage::rect(Rect::new(0, 0, 0, 5));
        assert!(d.is_empty(), "an empty rect is no damage");
        d.add(Rect::new(1, 1, 2, 2));
        d.add_full();
        assert!(d.is_full());
        d.add(Rect::new(1, 1, 2, 2));
        assert!(d.is_full() && d.rects().is_empty(), "full absorbs rects");
    }

    #[test]
    fn touching_rects_merge() {
        let mut d = Damage::rect(Rect::new(0, 0, 10, 10));
        d.add(Rect::new(10, 0, 10, 10));
        assert_eq!(d.rects(), &[Rect::new(0, 0, 20, 10)]);
        d.add(Rect::new(100, 100, 5, 5));
        assert_eq!(d.rects().len(), 2);
        // Bridges both: everything folds into one.
        d.add(Rect::new(15, 5, 90, 96));
        assert_eq!(d.rects(), &[Rect::new(0, 0, 105, 105)]);
    }

    #[test]
    fn overflow_merges_the_closest_pair() {
        let mut d = Damage::NONE;
        for i in 0..4 {
            d.add(Rect::new(i * 100, 0, 10, 10));
        }
        assert_eq!(d.rects().len(), 4);
        d.add(Rect::new(312, 0, 10, 10));
        assert_eq!(d.rects().len(), 4);
        assert!(d.rects().contains(&Rect::new(300, 0, 22, 10)));
        assert_eq!(d.bounds(), Some(Rect::new(0, 0, 322, 10)));
    }

    #[test]
    #[cfg(all(unix, not(target_os = "macos")))]
    fn a_backlog_of_physical_rects_merges_to_a_handful() {
        let backlog: Vec<PhysRect> = (0..16).map(|i| (i * 20, 0, i * 20 + 10, 10)).collect();
        let merged = merge_phys(&backlog);
        assert!(merged.len() <= MAX_RECTS, "{merged:?}");
        for &(x0, y0, x1, y1) in &backlog {
            assert!(
                merged
                    .iter()
                    .any(|&(a, b, c, d)| a <= x0 && b <= y0 && c >= x1 && d >= y1),
                "({x0}, {y0}, {x1}, {y1}) is covered"
            );
        }
        assert_eq!(
            merge_phys(&[(0, 0, 5, 5), (5, 0, 9, 5)]),
            vec![(0, 0, 9, 5)]
        );
    }

    #[test]
    fn physical_rects_grow_to_whole_pixels() {
        let d = Damage::rect(Rect::new(1, 1, 1, 1));
        assert_eq!(to_physical(&d, 1.5, (0, 0), 100, 100), vec![(0, 0, 4, 4)]);
        assert_eq!(to_physical(&d, 1.0, (10, 0), 12, 100), vec![(10, 0, 12, 3)]);
        assert!(to_physical(&d, 1.0, (0, 0), 0, 0).is_empty());
    }

    #[test]
    fn only_changes_outside_the_reported_damage_count() {
        let (w, h) = (4, 3);
        let mut frame = vec![0u32; 12];
        frame[5] = 1; // (1, 1)
        frame[11] = 1; // (3, 2)
        let reported = [(0, 0, 2, 2)];
        assert_eq!(
            differing(&[0; 12], &frame, w, (0, 0, w, h), &reported),
            Some((1, (3, 2)))
        );
        assert_eq!(differing(&frame, &frame, w, (0, 0, w, h), &[]), None);

        // The first frame, and one after a resize, have nothing to compare
        // with; neither panics.
        let mut check = DamageCheck::default();
        check.presented(&frame, w, h, (0, 0, w, h), Some(&reported));
        check.presented(&[0; 6], 3, 2, (0, 0, 3, 2), Some(&reported));
        assert_eq!((check.width, check.height, check.last.len()), (3, 2, 6));
    }
}
