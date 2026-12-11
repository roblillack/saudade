//! Runtime side of [`include_svg!`](crate::include_svg): replaying baked SVGs.
//!
//! An [`SvgImage`] is *not* parsed at runtime. It is produced at compile time by
//! the `include_svg!` macro, which does all of the SVG work (parsing, curve
//! flattening, stroke expansion) and emits the result as `&'static` polygon
//! data. All this module has to do is fill those polygons — so a saudade binary
//! carries no SVG parser, no `usvg`, no `resvg`, nothing of that tree.
//!
//! The polygons are stored in the SVG's own viewBox coordinate space; [`SvgImage::draw`]
//! scales them to fit the target rectangle (aspect-preserving, centered) and
//! fills each one with an anti-aliased scanline rasterizer, blending straight
//! onto whatever is already in the buffer in document order — the painter's
//! algorithm SVG itself uses. Because the geometry is resolution-independent,
//! the same image fills crisply at any DPI or size with no per-size raster cache
//! (the thing resvg forces, since re-rasterizing it is expensive).

use std::cmp::Ordering;

use crate::geometry::{Color, Rect};
use crate::painter::Painter;

/// Vertical supersampling factor. Each output row is probed at `SAMPLES`
/// sub-scanlines; horizontal coverage within a row is computed analytically
/// from the exact span endpoints. 4 sub-scanlines is plenty for the small marks
/// this is built for and keeps the per-row cost trivial.
const SAMPLES: i32 = 4;

/// Which rule decides whether a point is inside an overlapping set of contours.
/// Mirrors SVG's `fill-rule`. Stroke outlines are always filled [`NonZero`].
///
/// [`NonZero`]: FillRule::NonZero
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FillRule {
    /// Inside where the signed winding number is non-zero.
    NonZero,
    /// Inside where an odd number of contour crossings lie to the left.
    EvenOdd,
}

/// One solid-color paint operation: a set of contours (`rings`) filled together
/// with one color under one [`FillRule`]. A `<path>`'s fill and its stroke each
/// become one of these. Built by `include_svg!`; not meant to be hand-written.
#[derive(Clone, Copy)]
pub struct SvgPolygon {
    /// Straight-alpha fill color (`0xAARRGGBB`).
    pub color: Color,
    /// Winding rule for this contour set.
    pub fill_rule: FillRule,
    /// Closed contours, each a ring of `(x, y)` points in viewBox coordinates.
    pub rings: &'static [&'static [(f32, f32)]],
}

/// A compile-time-baked vector image: the viewBox box its geometry lives in,
/// plus the polygons to paint, in back-to-front document order.
///
/// Produced by [`include_svg!`](crate::include_svg). Draw it with
/// [`SvgImage::draw`] (or [`Painter::draw_svg`]).
#[derive(Clone, Copy)]
pub struct SvgImage {
    /// viewBox width the polygon coordinates are expressed in.
    pub width: f32,
    /// viewBox height the polygon coordinates are expressed in.
    pub height: f32,
    /// Polygons in document order; later ones paint over earlier ones.
    pub polygons: &'static [SvgPolygon],
}

impl SvgImage {
    /// Fill the image into the logical-pixel rectangle `rect`, scaled to fit
    /// while preserving aspect ratio and centered, anti-aliased and blended over
    /// the current buffer contents.
    ///
    /// Like saudade's other DPI-aware drawing, this drops to physical pixels via
    /// [`Painter::physical`], so the mark is rasterized crisply at the device
    /// footprint the live scale factor implies — not a logical raster stretched
    /// up.
    pub fn draw(&self, painter: &mut Painter, rect: Rect) {
        self.render(painter, rect, None);
    }

    /// Like [`draw`](Self::draw), but paint every polygon in `tint` instead of
    /// its baked color (anti-aliased coverage is preserved). Intended for
    /// single-color glyphs whose SVG color is just a placeholder — e.g. a
    /// scrollbar arrow that should follow the theme's text color. A multi-color
    /// image would be flattened to `tint`, which is rarely what you want.
    pub fn draw_tinted(&self, painter: &mut Painter, rect: Rect, tint: Color) {
        self.render(painter, rect, Some(tint));
    }

    /// Shared body of [`draw`](Self::draw) / [`draw_tinted`](Self::draw_tinted):
    /// `tint` overrides every polygon's color when `Some`.
    fn render(&self, painter: &mut Painter, rect: Rect, tint: Option<Color>) {
        if self.width <= 0.0 || self.height <= 0.0 || self.polygons.is_empty() {
            return;
        }
        painter.physical(rect, |p, phys| self.fill_phys(p, phys, tint));
    }

    /// Fill into the physical-pixel rectangle `phys` (origin-relative device
    /// coordinates, as handed in by [`Painter::physical`]).
    /// Only the part inside the painter's clip is rasterized: an icon clipped
    /// away — by a repaint of some other part of the window, say — costs
    /// next to nothing.
    fn fill_phys(&self, painter: &mut Painter, phys: Rect, tint: Option<Color>) {
        let Some(window) = intersect(phys, painter.clip_rel()) else {
            return;
        };
        self.scan(phys, window, tint, |x, y, color, alpha| {
            painter.blend_pixel_phys(x, y, color, alpha)
        });
    }

    /// Rasterize the image into a `size` × `size` **straight-alpha RGBA8**
    /// buffer, row-major, composited over full transparency.
    ///
    /// This is the fill [`draw`](Self::draw) performs, only onto nothing rather
    /// than onto a window: the image is aspect-fit and centered, and a
    /// non-square one leaves its margins transparent. It is what window icons
    /// are built from — see [`WindowConfig::icon`](crate::WindowConfig::icon) —
    /// since every platform that takes an icon takes it as loose RGBA pixels,
    /// and each wants its own sizes. The geometry is resolution-independent, so
    /// asking for another size re-rasterizes rather than resamples.
    ///
    /// A zero `size`, or an image with nothing in it, yields a fully
    /// transparent buffer of the size asked for.
    pub fn rasterize_rgba(&self, size: u32) -> Vec<u8> {
        let px = size as usize;
        let mut rgba = vec![0u8; px * px * 4];
        let edge = size as i32;
        let all = Rect::new(0, 0, edge, edge);
        self.scan(all, all, None, |x, y, color, alpha| {
            if x < 0 || y < 0 || x >= edge || y >= edge {
                return;
            }
            let idx = (y as usize * px + x as usize) * 4;
            blend_over(&mut rgba[idx..idx + 4], color, alpha);
        });
        rgba
    }

    /// Shared rasterization core: aspect-fit the viewBox into the physical-pixel
    /// rectangle `phys` and hand every covered device pixel to `blend` as
    /// `(x, y, color, alpha)`, `alpha` being the polygon's own alpha scaled by
    /// that pixel's anti-aliased coverage. Polygons arrive in document order, so
    /// a sink that composites in the order it is called reproduces the painter's
    /// algorithm. Only pixels inside `window` are visited.
    fn scan(
        &self,
        phys: Rect,
        window: Rect,
        tint: Option<Color>,
        mut blend: impl FnMut(i32, i32, Color, u8),
    ) {
        if phys.w <= 0 || phys.h <= 0 || self.width <= 0.0 || self.height <= 0.0 {
            return;
        }
        // Aspect-fit the viewBox into the footprint and center it.
        let scale = (phys.w as f32 / self.width).min(phys.h as f32 / self.height);
        if scale <= 0.0 {
            return;
        }
        let tx = phys.x as f32 + (phys.w as f32 - self.width * scale) * 0.5;
        let ty = phys.y as f32 + (phys.h as f32 - self.height * scale) * 0.5;

        let mut raster = Rasterizer::new(window);
        for poly in self.polygons {
            raster.fill(&mut blend, poly, scale, tx, ty, tint);
        }
    }
}

/// Composite `color` at `alpha` over one straight-alpha RGBA8 pixel — `dst` is
/// exactly its four bytes — with Porter-Duff *over*.
///
/// Straight rather than premultiplied alpha, because that is the form every
/// icon consumer wants back: winit's `Icon::from_rgba`, `_NET_WM_ICON`, and
/// macOS' `NSImage`. Wayland's `xdg_toplevel_icon` buffers are the one
/// exception (ARGB8888 there is premultiplied), so that path converts on the
/// way into the buffer.
fn blend_over(dst: &mut [u8], color: Color, alpha: u8) {
    let sa = alpha as u32;
    if sa == 0 {
        return;
    }
    let da = dst[3] as u32;
    // Both terms are an alpha times 255, so `out_a` is the composited alpha
    // scaled by 255 — exactly the denominator the color channels, weighted by
    // the same two alphas, divide back out.
    let out_a = sa * 255 + da * (255 - sa);
    if out_a == 0 {
        return;
    }
    let mix = |s: u8, d: u8| {
        let num = s as u32 * sa * 255 + d as u32 * da * (255 - sa);
        (num / out_a) as u8
    };
    dst[0] = mix(color.red(), dst[0]);
    dst[1] = mix(color.green(), dst[1]);
    dst[2] = mix(color.blue(), dst[2]);
    dst[3] = ((out_a + 127) / 255) as u8;
}

/// A single non-horizontal polygon edge, oriented top-to-bottom, plus the
/// winding direction of the original (un-oriented) edge.
struct Edge {
    /// Top / bottom y of the edge (`y_top < y_bot`).
    y_top: f32,
    y_bot: f32,
    /// x at `y_top`, and dx/dy so x at any y is `x_top + (y - y_top) * dxdy`.
    x_top: f32,
    dxdy: f32,
    /// `+1` if the source edge ran downward, `-1` if upward.
    dir: i32,
}

/// Reused scratch for filling polygons within one footprint, so per-polygon
/// work allocates nothing beyond its own edge list.
struct Rasterizer {
    /// Footprint bounds in device pixels: `[x0, x1) × [y0, y1)`.
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    /// Per-row coverage accumulator, sized to the footprint width and reused.
    coverage: Vec<f32>,
    /// Edge/x-crossing scratch, reused across rows.
    edges: Vec<Edge>,
    crossings: Vec<(f32, i32)>,
}

impl Rasterizer {
    fn new(phys: Rect) -> Self {
        let width = phys.w.max(0) as usize;
        Self {
            x0: phys.x,
            y0: phys.y,
            x1: phys.x + phys.w,
            y1: phys.y + phys.h,
            coverage: vec![0.0; width],
            edges: Vec::new(),
            crossings: Vec::new(),
        }
    }

    /// Fill one polygon, transforming its rings by `p * scale + (tx, ty)` and
    /// handing each covered pixel to `blend`. `tint`, when `Some`, replaces the
    /// polygon's own color (its alpha still scales the anti-aliased coverage).
    fn fill(
        &mut self,
        blend: &mut impl FnMut(i32, i32, Color, u8),
        poly: &SvgPolygon,
        scale: f32,
        tx: f32,
        ty: f32,
        tint: Option<Color>,
    ) {
        let color = tint.unwrap_or(poly.color);
        self.fill_rings(blend, poly.rings, poly.fill_rule, color, scale, tx, ty);
    }

    /// Fill the polygon made of `rings` with `color` under `fill_rule`,
    /// transforming every point by `p * scale + (tx, ty)` into device pixels
    /// and handing each covered pixel to `blend` with the color's alpha scaled
    /// by its anti-aliased coverage. The workhorse behind both a baked
    /// [`SvgPolygon`] and [`Painter::fill_polygon`].
    #[allow(clippy::too_many_arguments)]
    fn fill_rings<R: AsRef<[(f32, f32)]>>(
        &mut self,
        blend: &mut impl FnMut(i32, i32, Color, u8),
        rings: &[R],
        fill_rule: FillRule,
        color: Color,
        scale: f32,
        tx: f32,
        ty: f32,
    ) {
        self.edges.clear();
        let map = |&(x, y): &(f32, f32)| (tx + x * scale, ty + y * scale);

        // Build edges and the polygon's tight device-pixel bounding box.
        let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
        let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
        for ring in rings {
            let ring = ring.as_ref();
            let n = ring.len();
            if n < 3 {
                continue;
            }
            for i in 0..n {
                let (x, y) = map(&ring[i]);
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
                let (xa, ya) = (x, y);
                let (xb, yb) = map(&ring[(i + 1) % n]);
                if ya == yb {
                    continue; // horizontal edges never cross a scanline
                }
                let (y_top, x_top, y_bot, x_bot, dir) = if ya < yb {
                    (ya, xa, yb, xb, 1)
                } else {
                    (yb, xb, ya, xa, -1)
                };
                self.edges.push(Edge {
                    y_top,
                    y_bot,
                    x_top,
                    dxdy: (x_bot - x_top) / (y_bot - y_top),
                    dir,
                });
            }
        }
        if self.edges.is_empty() {
            return;
        }

        // Clamp the scan range to the footprint; blend_pixel_phys clips the rest.
        let row_lo = (min_y.floor() as i32).max(self.y0);
        let row_hi = (max_y.ceil() as i32).min(self.y1);
        let col_lo = (min_x.floor() as i32).max(self.x0);
        let col_hi = (max_x.ceil() as i32).min(self.x1);
        if row_hi <= row_lo || col_hi <= col_lo {
            return;
        }

        // Window the coverage row to the polygon's own column span, not the
        // whole footprint — a handful of small polygons over a large footprint
        // would otherwise pay to zero and scan hundreds of empty columns a row.
        let width = (col_hi - col_lo) as usize;
        if self.coverage.len() < width {
            self.coverage.resize(width, 0.0);
        }
        let cov = &mut self.coverage[..width];

        let max_alpha = color.alpha() as f32;
        let weight = 1.0 / SAMPLES as f32;
        for iy in row_lo..row_hi {
            for c in cov.iter_mut() {
                *c = 0.0;
            }
            for s in 0..SAMPLES {
                let sy = iy as f32 + (s as f32 + 0.5) * weight;
                self.crossings.clear();
                for e in &self.edges {
                    if sy >= e.y_top && sy < e.y_bot {
                        self.crossings
                            .push((e.x_top + (sy - e.y_top) * e.dxdy, e.dir));
                    }
                }
                if self.crossings.len() < 2 {
                    continue;
                }
                self.crossings
                    .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(Ordering::Equal));

                let mut winding = 0i32;
                for i in 0..self.crossings.len() - 1 {
                    winding += self.crossings[i].1;
                    let inside = match fill_rule {
                        FillRule::NonZero => winding != 0,
                        FillRule::EvenOdd => (i as i32 + 1) & 1 == 1,
                    };
                    if !inside {
                        continue;
                    }
                    let xa = self.crossings[i].0.max(col_lo as f32);
                    let xb = self.crossings[i + 1].0.min(col_hi as f32);
                    add_span(cov, col_lo, xa, xb, weight);
                }
            }

            for (k, &cv) in cov.iter().enumerate() {
                if cv <= 0.0 {
                    continue;
                }
                let alpha = (max_alpha * cv.min(1.0)).round() as i32;
                if alpha <= 0 {
                    continue;
                }
                blend(col_lo + k as i32, iy, color, alpha.min(255) as u8);
            }
        }
    }
}

/// The part `a` and `b` share, or `None` if they don't meet.
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Fill the polygon made of `rings` — points in *logical* coordinates, which
/// may be fractional — into `painter` with `color`, anti-aliased, under
/// `fill_rule`. Backs [`Painter::fill_polygon`] and friends: the points are
/// scaled to device pixels at the painter's scale, so the shape stays crisp at
/// any DPI, and every pixel goes through the painter's clip.
pub(crate) fn fill_logical_rings<R: AsRef<[(f32, f32)]>>(
    painter: &mut Painter,
    rings: &[R],
    fill_rule: FillRule,
    color: Color,
) {
    if color.alpha() == 0 {
        return;
    }
    let scale = painter.scale();
    let (mut min_x, mut min_y) = (f32::MAX, f32::MAX);
    let (mut max_x, mut max_y) = (f32::MIN, f32::MIN);
    for &(x, y) in rings.iter().flat_map(|r| r.as_ref().iter()) {
        min_x = min_x.min(x * scale);
        min_y = min_y.min(y * scale);
        max_x = max_x.max(x * scale);
        max_y = max_y.max(y * scale);
    }
    if min_x > max_x || min_y > max_y {
        return;
    }
    let x0 = min_x.floor() as i32;
    let y0 = min_y.floor() as i32;
    let footprint = Rect::new(
        x0,
        y0,
        max_x.ceil() as i32 - x0 + 1,
        max_y.ceil() as i32 - y0 + 1,
    );
    // Only what the clip lets through is worth rasterizing.
    let Some(footprint) = intersect(footprint, painter.clip_rel()) else {
        return;
    };
    let mut raster = Rasterizer::new(footprint);
    raster.fill_rings(
        &mut |x, y, c, a| painter.blend_pixel_phys(x, y, c, a),
        rings,
        fill_rule,
        color,
        scale,
        0.0,
        0.0,
    );
}

/// Add `weight × horizontal_coverage` of the span `[xa, xb)` to the coverage
/// row. End pixels get the fraction they're actually covered by; interior
/// pixels get the full `weight`. `base_x` is the device x of `cov[0]`.
fn add_span(cov: &mut [f32], base_x: i32, xa: f32, xb: f32, weight: f32) {
    if xb <= xa {
        return;
    }
    let start = xa.floor() as i32;
    let end = xb.ceil() as i32;
    for ix in start..end {
        let left = (ix as f32).max(xa);
        let right = ((ix + 1) as f32).min(xb);
        let frac = (right - left).clamp(0.0, 1.0);
        if frac <= 0.0 {
            continue;
        }
        let idx = ix - base_x;
        if idx >= 0 && (idx as usize) < cov.len() {
            cov[idx as usize] += frac * weight;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::FontSet;

    /// Paint `image` into a fresh `size × size` device buffer over `WHITE` at
    /// scale 1.0 and return the pixels.
    fn render(image: &SvgImage, size: i32) -> Vec<u32> {
        let mut pixels = vec![Color::WHITE.0; (size * size) as usize];
        {
            let mut p = Painter::new(&mut pixels, size, size, 1.0, 0, 0, FontSet::default());
            image.draw(&mut p, Rect::new(0, 0, size, size));
        }
        pixels
    }

    /// A solid black unit square filling its viewBox — opaque at every interior
    /// pixel, so we can probe the footprint without depending on AA details.
    const SQUARE: SvgImage = SvgImage {
        width: 1.0,
        height: 1.0,
        polygons: &[SvgPolygon {
            color: Color::BLACK,
            fill_rule: FillRule::NonZero,
            rings: &[&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]],
        }],
    };

    #[test]
    fn fills_the_whole_box_opaquely() {
        let px = render(&SQUARE, 16);
        let at = |x: i32, y: i32| Color(px[(y * 16 + x) as usize]);
        // Interior is solid black; the box fills the entire footprint.
        for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15), (8, 8)] {
            assert_eq!(at(x, y), Color::BLACK, "({x},{y}) should be filled");
        }
    }

    #[test]
    fn draw_tinted_recolors_every_polygon() {
        // The black SQUARE drawn tinted RED fills the footprint with RED instead
        // of its baked black — coverage is unchanged, only the color.
        let size = 8;
        let mut px = vec![Color::WHITE.0; (size * size) as usize];
        {
            let mut p = Painter::new(&mut px, size, size, 1.0, 0, 0, FontSet::default());
            SQUARE.draw_tinted(&mut p, Rect::new(0, 0, size, size), Color::RED);
        }
        let at = |x: i32, y: i32| Color(px[(y * size + x) as usize]);
        for (x, y) in [(0, 0), (7, 7), (4, 4)] {
            assert_eq!(at(x, y), Color::RED, "({x},{y}) should be tinted red");
        }
    }

    #[test]
    fn empty_or_degenerate_images_draw_nothing() {
        // No polygons.
        let blank = SvgImage {
            width: 1.0,
            height: 1.0,
            polygons: &[],
        };
        assert!(render(&blank, 8).iter().all(|&p| Color(p) == Color::WHITE));

        // A ring with too few points carries no area.
        let sliver = SvgImage {
            width: 1.0,
            height: 1.0,
            polygons: &[SvgPolygon {
                color: Color::BLACK,
                fill_rule: FillRule::NonZero,
                rings: &[&[(0.0, 0.0), (1.0, 1.0)]],
            }],
        };
        assert!(render(&sliver, 8).iter().all(|&p| Color(p) == Color::WHITE));
    }

    #[test]
    fn even_odd_rule_punches_a_hole() {
        // An outer square with an inner square; even-odd leaves the inner region
        // unfilled (a donut). Probe the center (hole) vs. the band (filled).
        let donut = SvgImage {
            width: 9.0,
            height: 9.0,
            polygons: &[SvgPolygon {
                color: Color::BLACK,
                fill_rule: FillRule::EvenOdd,
                rings: &[
                    &[(0.0, 0.0), (9.0, 0.0), (9.0, 9.0), (0.0, 9.0)],
                    &[(3.0, 3.0), (6.0, 3.0), (6.0, 6.0), (3.0, 6.0)],
                ],
            }],
        };
        let px = render(&donut, 9);
        let at = |x: i32, y: i32| Color(px[(y * 9 + x) as usize]);
        assert_eq!(at(1, 1), Color::BLACK, "outer band is filled");
        assert_eq!(at(4, 4), Color::WHITE, "even-odd leaves the center hole");
    }

    #[test]
    fn blends_partial_coverage_at_edges() {
        // A box covering only the left 1.5 px of a 3px-wide buffer: column 0 is
        // fully covered (black), column 1 is half covered (a gray blend), column
        // 2 is untouched (white). Confirms analytic horizontal AA.
        let half = SvgImage {
            width: 3.0,
            height: 1.0,
            polygons: &[SvgPolygon {
                color: Color::BLACK,
                fill_rule: FillRule::NonZero,
                rings: &[&[(0.0, 0.0), (1.5, 0.0), (1.5, 1.0), (0.0, 1.0)]],
            }],
        };
        // Draw into a 3x1 footprint at scale 1 so 1 viewBox unit == 1 px.
        let mut pixels = vec![Color::WHITE.0; 3];
        {
            let mut p = Painter::new(&mut pixels, 3, 1, 1.0, 0, 0, FontSet::default());
            half.draw(&mut p, Rect::new(0, 0, 3, 1));
        }
        assert_eq!(Color(pixels[0]), Color::BLACK, "fully covered column");
        assert_eq!(Color(pixels[2]), Color::WHITE, "untouched column");
        let mid = Color(pixels[1]);
        assert!(
            mid != Color::BLACK && mid != Color::WHITE,
            "half-covered column should be a gray blend, got {mid:?}",
        );
    }

    /// One RGBA pixel of `rgba`, as `(r, g, b, a)`.
    fn rgba_at(rgba: &[u8], size: u32, x: u32, y: u32) -> (u8, u8, u8, u8) {
        let i = ((y * size + x) * 4) as usize;
        (rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3])
    }

    #[test]
    fn rasterize_rgba_fills_the_square_opaquely() {
        let size = 16;
        let rgba = SQUARE.rasterize_rgba(size);
        assert_eq!(rgba.len(), (size * size * 4) as usize);
        for (x, y) in [(0, 0), (15, 0), (0, 15), (15, 15), (8, 8)] {
            assert_eq!(
                rgba_at(&rgba, size, x, y),
                (0, 0, 0, 255),
                "({x},{y}) should be opaque black",
            );
        }
    }

    #[test]
    fn rasterize_rgba_leaves_the_letterbox_transparent() {
        // A 3:1 image aspect-fits a square as a band across the middle: at
        // size 12 it scales by 4 and lands on rows 4..8, leaving four fully
        // transparent rows above and below. Nothing writes those, so their
        // color bytes stay zero along with their alpha.
        const WIDE: SvgImage = SvgImage {
            width: 3.0,
            height: 1.0,
            polygons: &[SvgPolygon {
                color: Color::RED,
                fill_rule: FillRule::NonZero,
                rings: &[&[(0.0, 0.0), (3.0, 0.0), (3.0, 1.0), (0.0, 1.0)]],
            }],
        };
        let size = 12;
        let rgba = WIDE.rasterize_rgba(size);
        for y in [0, 3, 8, 11] {
            assert_eq!(
                rgba_at(&rgba, size, 6, y),
                (0, 0, 0, 0),
                "row {y} is outside the fitted image and should be transparent",
            );
        }
        for y in [4, 7] {
            let (r, g, b, a) = rgba_at(&rgba, size, 6, y);
            assert_eq!(
                (r, g, b),
                (Color::RED.red(), 0, 0),
                "row {y} keeps its color"
            );
            assert_eq!(a, 255, "row {y} is inside the image and fully covered");
        }
    }

    #[test]
    fn rasterize_rgba_keeps_a_translucent_fill_translucent() {
        // Straight alpha out, so a 50%-alpha fill over nothing stays a
        // 50%-alpha pixel of its own color — not that color blended halfway to
        // black, which is what a buffer without an alpha channel would give.
        const GHOST: SvgImage = SvgImage {
            width: 1.0,
            height: 1.0,
            polygons: &[SvgPolygon {
                color: Color::argb(0x80, 0x00, 0xA0, 0x00),
                fill_rule: FillRule::NonZero,
                rings: &[&[(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)]],
            }],
        };
        let rgba = GHOST.rasterize_rgba(4);
        assert_eq!(rgba_at(&rgba, 4, 2, 2), (0x00, 0xA0, 0x00, 0x80));
    }

    #[test]
    fn rasterize_rgba_handles_degenerate_requests() {
        assert!(SQUARE.rasterize_rgba(0).is_empty());
        let blank = SvgImage {
            width: 1.0,
            height: 1.0,
            polygons: &[],
        };
        assert!(blank.rasterize_rgba(8).iter().all(|&b| b == 0));
    }
}
