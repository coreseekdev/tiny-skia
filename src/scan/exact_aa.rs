// Analytic exact-coverage scan converter for path fills.
//
// For every device pixel row this rasteriser integrates, exactly, the
// winding-weighted covered length along each pixel column.  Curves are
// flattened to line segments in device space with a fixed error bound, then
// each segment is cut at the scanline and integer-column boundaries so that
// inside one vertical slice the edge stays within a single column.  Sorting
// the edges of every slice by their mid-slice x position and accumulating the
// winding gives exact covered *areas* for both NonZero and EvenOdd fills.
//
// This is the per-pixel area coverage model (FreeType ftgrays /
// stb_truetype style), not 4x4 super-sampling: alpha carries 256 levels and
// fractional edges are resolved analytically.
//
// Output matches `path_aa`: per row, an alpha array plus its RLE encoding,
// fed to `Blitter::blit_anti_h`.

use alloc::vec;
use alloc::vec::Vec;
use core::cmp::Ordering;
use core::num::NonZeroU16;

#[cfg(all(not(feature = "std"), feature = "no-std-float"))]
use tiny_skia_path::NoStdFloat;

use crate::alpha_runs::AlphaRun;
use crate::blitter::Blitter;
use crate::geom::ScreenIntRect;
use crate::{FillRule, Path};
use tiny_skia_path::PathSegment;

/// Maximum distance, in device pixels, between a flattening chord and the
/// curve it replaces.
const FLATNESS: f64 = 0.2;
/// Hard recursion limit for curve subdivision, a safety net for cusps that
/// never satisfy the flatness test.
const MAX_DEPTH: u32 = 16;

/// A monotone line segment in device space, normalised so that `y0 < y1`.
#[derive(Clone, Copy)]
struct Edge {
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    /// (x1 - x0) / (y1 - y0); y0 < y1, so this is always finite.
    slope: f64,
    /// +1 when the original path direction runs downward (y increasing),
    /// -1 otherwise.  Only the sign matters for winding accumulation.
    dir: i32,
}

impl Edge {
    #[inline]
    fn x_at(&self, y: f64) -> f64 {
        self.x0 + self.slope * (y - self.y0)
    }
}

/// Squared distance from `(px, py)` to the segment `(x0, y0)-(x1, y1)`
/// treated as an infinite line (the curve control points are close to the
/// chord, so the line distance is a fine flatness proxy).
fn point_line_dist2(px: f64, py: f64, x0: f64, y0: f64, x1: f64, y1: f64) -> f64 {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len2 = dx * dx + dy * dy;
    if len2 <= 1e-20 {
        return (px - x0) * (px - x0) + (py - y0) * (py - y0);
    }
    let cross = (px - x0) * dy - (py - y0) * dx;
    cross * cross / len2
}

fn push_line(out: &mut Vec<Edge>, a: (f64, f64), b: (f64, f64)) {
    if a.1 == b.1 {
        // Horizontal edges contribute no area.
        return;
    }
    if b.1 > a.1 {
        out.push(Edge {
            x0: a.0,
            y0: a.1,
            x1: b.0,
            y1: b.1,
            slope: (b.0 - a.0) / (b.1 - a.1),
            dir: 1,
        });
    } else {
        out.push(Edge {
            x0: b.0,
            y0: b.1,
            x1: a.0,
            y1: a.1,
            slope: (a.0 - b.0) / (a.1 - b.1),
            dir: -1,
        });
    }
}

fn flatten_quad(out: &mut Vec<Edge>, depth: u32, x0: f64, y0: f64, x1: f64, y1: f64, x2: f64, y2: f64) {
    if depth == 0 || point_line_dist2(x1, y1, x0, y0, x2, y2) <= FLATNESS * FLATNESS {
        push_line(out, (x0, y0), (x2, y2));
        return;
    }

    let x01 = (x0 + x1) * 0.5;
    let y01 = (y0 + y1) * 0.5;
    let x12 = (x1 + x2) * 0.5;
    let y12 = (y1 + y2) * 0.5;
    let xm = (x01 + x12) * 0.5;
    let ym = (y01 + y12) * 0.5;

    flatten_quad(out, depth - 1, x0, y0, x01, y01, xm, ym);
    flatten_quad(out, depth - 1, xm, ym, x12, y12, x2, y2);
}

fn flatten_cubic(
    out: &mut Vec<Edge>,
    depth: u32,
    x0: f64,
    y0: f64,
    x1: f64,
    y1: f64,
    x2: f64,
    y2: f64,
    x3: f64,
    y3: f64,
) {
    let flat = point_line_dist2(x1, y1, x0, y0, x3, y3) <= FLATNESS * FLATNESS
        && point_line_dist2(x2, y2, x0, y0, x3, y3) <= FLATNESS * FLATNESS;
    if depth == 0 || flat {
        push_line(out, (x0, y0), (x3, y3));
        return;
    }

    let x01 = (x0 + x1) * 0.5;
    let y01 = (y0 + y1) * 0.5;
    let x12 = (x1 + x2) * 0.5;
    let y12 = (y1 + y2) * 0.5;
    let x23 = (x2 + x3) * 0.5;
    let y23 = (y2 + y3) * 0.5;

    let xa = (x01 + x12) * 0.5;
    let ya = (y01 + y12) * 0.5;
    let xb = (x12 + x23) * 0.5;
    let yb = (y12 + y23) * 0.5;

    let xm = (xa + xb) * 0.5;
    let ym = (ya + yb) * 0.5;

    flatten_cubic(out, depth - 1, x0, y0, x01, y01, xa, ya, xm, ym);
    flatten_cubic(out, depth - 1, xm, ym, xb, yb, x23, y23, x3, y3);
}

/// Flattens a device-space path into closed contours of monotone edges.
///
/// Each subpath is implicitly closed, matching the fill semantics used by the
/// other scan converters in this crate.
fn flatten_path(path: &Path) -> Vec<Edge> {
    let mut out = Vec::new();
    let mut last = (0.0f64, 0.0f64);
    let mut first = (0.0f64, 0.0f64);
    let mut have_sub = false;
    let mut open = false;

    for seg in path.segments() {
        match seg {
            PathSegment::MoveTo(p) => {
                if have_sub && open {
                    push_line(&mut out, last, first);
                }
                let pt = (f64::from(p.x), f64::from(p.y));
                last = pt;
                first = pt;
                have_sub = true;
                open = false;
            }
            PathSegment::LineTo(p) => {
                let pt = (f64::from(p.x), f64::from(p.y));
                push_line(&mut out, last, pt);
                last = pt;
                open = true;
            }
            PathSegment::QuadTo(c, p) => {
                let (x0, y0) = last;
                flatten_quad(
                    &mut out,
                    MAX_DEPTH,
                    x0,
                    y0,
                    f64::from(c.x),
                    f64::from(c.y),
                    f64::from(p.x),
                    f64::from(p.y),
                );
                last = (f64::from(p.x), f64::from(p.y));
                open = true;
            }
            PathSegment::CubicTo(c0, c1, p) => {
                let (x0, y0) = last;
                flatten_cubic(
                    &mut out,
                    MAX_DEPTH,
                    x0,
                    y0,
                    f64::from(c0.x),
                    f64::from(c0.y),
                    f64::from(c1.x),
                    f64::from(c1.y),
                    f64::from(p.x),
                    f64::from(p.y),
                );
                last = (f64::from(p.x), f64::from(p.y));
                open = true;
            }
            PathSegment::Close => {
                if have_sub && open {
                    push_line(&mut out, last, first);
                }
                last = first;
                open = false;
            }
        }
    }

    if have_sub && open {
        push_line(&mut out, last, first);
    }

    out
}

/// One edge evaluated over a single vertical slice, with its x coordinate at
/// the slice top (`xa`), midpoint (`xm`) and bottom (`xb`).
#[derive(Clone, Copy)]
struct Ev {
    xm: f64,
    xa: f64,
    xb: f64,
    dir: i32,
}

/// Adds the covered area of the inside span `[l, r]` over a slice of height
/// `dy` to the per-column accumulator.
fn emit_segment(area: &mut [f64], bx0: i64, bx1: i64, dy: f64, l: Ev, r: Ev) {
    // Within a slice neither boundary crosses an integer, so the midpoint
    // column is representative (an endpoint may sit exactly on a boundary).
    let ca_f = ((l.xa + l.xb) * 0.5).floor();
    let cr_f = ((r.xa + r.xb) * 0.5).floor();

    // Clamp to the emit window before converting, so huge off-screen
    // coordinates cannot produce enormous loops.
    let c_lo_f = ca_f.max(bx0 as f64);
    let c_hi_f = cr_f.min((bx1 - 1) as f64);
    if c_hi_f < c_lo_f {
        return;
    }

    let c_lo = c_lo_f as i64;
    let c_hi = c_hi_f as i64;
    let ca = ca_f as i64;
    let cr = cr_f as i64;

    for c in c_lo..=c_hi {
        let cf = c as f64;
        let v = if c == ca && c == cr {
            ((r.xa - l.xa) + (r.xb - l.xb)) * 0.5 * dy
        } else if c == ca {
            ((cf + 1.0 - l.xa) + (cf + 1.0 - l.xb)) * 0.5 * dy
        } else if c == cr {
            ((r.xa - cf) + (r.xb - cf)) * 0.5 * dy
        } else {
            dy
        };
        area[(c - bx0) as usize] += v;
    }
}

/// Exact-coverage anti-aliased fill of a device-space path.
///
/// `transform` maps the path into the device pixel grid; `clip` bounds the
/// drawing.  Every pixel's alpha is the covered fraction of its area, derived
/// analytically from the geometry — no super-sampling.
pub fn fill_path(
    path: &Path,
    fill_rule: FillRule,
    transform: tiny_skia_path::Transform,
    clip: &ScreenIntRect,
    blitter: &mut dyn Blitter,
) {
    let device = match path.clone().transform(transform) {
        Some(v) => v,
        None => return,
    };

    let edges = flatten_path(&device);
    if edges.is_empty() {
        return;
    }

    // Device-space extent of the flattened geometry (rounded out).
    let mut ex_min = f64::INFINITY;
    let mut ey_min = f64::INFINITY;
    let mut ex_max = f64::NEG_INFINITY;
    let mut ey_max = f64::NEG_INFINITY;
    for e in &edges {
        ey_min = ey_min.min(e.y0);
        ey_max = ey_max.max(e.y1);
        ex_min = ex_min.min(e.x0.min(e.x1));
        ex_max = ex_max.max(e.x0.max(e.x1));
    }

    let clip_l = i64::from(clip.left());
    let clip_t = i64::from(clip.top());
    let clip_r = i64::from(clip.right());
    let clip_b = i64::from(clip.bottom());

    let bx0 = ((ex_min.floor() as i64).max(clip_l)).min(clip_r);
    let bx1 = ((ex_max.ceil() as i64).min(clip_r)).max(bx0);
    let by0 = ((ey_min.floor() as i64).max(clip_t)).min(clip_b);
    let by1 = ((ey_max.ceil() as i64).min(clip_b)).max(by0);

    if bx1 <= bx0 || by1 <= by0 {
        return;
    }

    let width = (bx1 - bx0) as usize;
    let mut area = vec![0.0f64; width];
    let mut alpha = vec![0u8; width];
    let mut runs: Vec<AlphaRun> = vec![None; width + 1];

    let mut crit: Vec<f64> = Vec::new();
    let mut active: Vec<(usize, f64, f64)> = Vec::new();
    let mut evs: Vec<Ev> = Vec::new();

    for row in by0..by1 {
        let row_f = row as f64;
        let row_bottom = row_f + 1.0;

        area.fill(0.0);
        crit.clear();
        crit.push(row_f);
        crit.push(row_bottom);
        active.clear();

        for (i, e) in edges.iter().enumerate() {
            let ya = e.y0.max(row_f);
            let yb = e.y1.min(row_bottom);
            if yb <= ya {
                continue;
            }

            active.push((i, ya, yb));
            crit.push(ya);
            crit.push(yb);

            // Split at every integer column the edge crosses inside this row
            // band, so that each resulting slice keeps the edge in one column.
            let slope = e.slope;
            if slope != 0.0 {
                let xa = e.x0 + slope * (ya - e.y0);
                let xb = e.x0 + slope * (yb - e.y0);
                let lo = xa.min(xb).max(clip_l as f64 - 1.0);
                let hi = xa.max(xb).min(clip_r as f64 + 1.0);
                if lo <= hi {
                    let k0 = lo.ceil();
                    let k1 = hi.floor();
                    if k1 >= k0 {
                        // One division per edge-row instead of one per column.
                        let y_at_x = (e.y1 - e.y0) / (e.x1 - e.x0);
                        let mut k = k0 as i64;
                        let k_end = k1 as i64;
                        while k <= k_end {
                            let y = e.y0 + (k as f64 - e.x0) * y_at_x;
                            if y > ya && y < yb {
                                crit.push(y);
                            }
                            k += 1;
                        }
                    }
                }
            }
        }

        crit.sort_unstable_by(|a, b| a.partial_cmp(b).unwrap_or(Ordering::Equal));

        let mut prev = crit[0];
        for idx in 1..crit.len() {
            let y0 = prev;
            let y1 = crit[idx];
            prev = y1;

            let dy = y1 - y0;
            if dy <= 0.0 {
                continue;
            }
            let mid = (y0 + y1) * 0.5;

            evs.clear();
            for &(ei, ya, yb) in &active {
                if mid < ya || mid > yb {
                    continue;
                }
                let e = &edges[ei];
                evs.push(Ev {
                    xa: e.x_at(y0),
                    xb: e.x_at(y1),
                    xm: e.x_at(mid),
                    dir: e.dir,
                });
            }

            evs.sort_unstable_by(|a, b| a.xm.partial_cmp(&b.xm).unwrap_or(Ordering::Equal));

            let mut winding: i32 = 0;
            let mut start: Option<Ev> = None;
            for &ev in evs.iter() {
                winding += ev.dir;
                let inside = match fill_rule {
                    FillRule::Winding => winding != 0,
                    FillRule::EvenOdd => (winding & 1) != 0,
                };

                match (start, inside) {
                    (None, true) => start = Some(ev),
                    (Some(s), false) => {
                        emit_segment(&mut area, bx0, bx1, dy, s, ev);
                        start = None;
                    }
                    _ => {}
                }
            }
        }

        // Convert covered fractions to 8-bit alpha and detect empty rows.
        let mut any = false;
        for c in 0..width {
            let a = area[c];
            let a = if a < 0.0 {
                0.0
            } else if a > 1.0 {
                1.0
            } else {
                a
            };
            let v = (a * 255.0).round() as u8;
            alpha[c] = v;
            any |= v != 0;
        }

        if any {
            for r in runs.iter_mut() {
                *r = None;
            }

            let mut pos = 0;
            while pos < width {
                let v = alpha[pos];
                let mut len = 1;
                while pos + len < width && alpha[pos + len] == v {
                    len += 1;
                }
                // Run lengths are stored as NonZeroU16; split anything longer.
                let run = len.min(u16::MAX as usize);
                runs[pos] = NonZeroU16::new(run as u16);
                pos += run;
            }
            // runs[width] stays None; the RLE is terminated by that slot.

            blitter.blit_anti_h(bx0 as u32, row as u32, &mut alpha, &mut runs);
        }
    }
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::color::AlphaU8;
    use tiny_skia_path::{PathBuilder, Rect};

    /// A blitter that records the alpha row coverage into a full-frame buffer.
    struct Capture {
        width: u32,
        height: u32,
        data: Vec<u8>,
        rows_blitted: usize,
    }

    impl Capture {
        fn new(width: u32, height: u32) -> Self {
            Capture {
                width,
                height,
                data: vec![0; (width * height) as usize],
                rows_blitted: 0,
            }
        }

        fn at(&self, x: u32, y: u32) -> u8 {
            self.data[(y * self.width + x) as usize]
        }

        fn row_sum(&self, y: u32) -> f64 {
            let mut s = 0.0;
            for x in 0..self.width {
                s += f64::from(self.at(x, y)) / 255.0;
            }
            s
        }

        fn total(&self) -> f64 {
            let mut s = 0.0;
            for y in 0..self.height {
                s += self.row_sum(y);
            }
            s
        }
    }

    impl Blitter for Capture {
        fn blit_anti_h(&mut self, x: u32, y: u32, aa: &mut [AlphaU8], runs: &mut [AlphaRun]) {
            self.rows_blitted += 1;
            let mut aa_off = 0usize;
            let mut run_off = 0usize;
            let mut cx = x;
            while let Some(run) = runs[run_off] {
                let w = u32::from(run.get());
                let alpha = aa[aa_off];
                for _ in 0..w {
                    self.data[(y * self.width + cx) as usize] = alpha;
                    cx += 1;
                }
                aa_off += w as usize;
                run_off += w as usize;
            }
        }
    }

    fn run(path: &Path, rule: FillRule, w: u32, h: u32) -> Capture {
        let clip = ScreenIntRect::from_xywh(0, 0, w, h).unwrap();
        let mut cap = Capture::new(w, h);
        fill_path(path, rule, tiny_skia_path::Transform::identity(), &clip, &mut cap);
        cap
    }

    fn rect_path(x0: f32, y0: f32, x1: f32, y1: f32) -> Path {
        let mut pb = PathBuilder::new();
        pb.move_to(x0, y0);
        pb.line_to(x1, y0);
        pb.line_to(x1, y1);
        pb.line_to(x0, y1);
        pb.close();
        pb.finish().unwrap()
    }

    fn approx(alpha: u8, expected: f64) {
        let got = f64::from(alpha) / 255.0;
        assert!(
            (got - expected).abs() <= 1.0 / 255.0 + 1e-9,
            "alpha {} => {:.5}, expected {:.5}",
            alpha,
            got,
            expected
        );
    }

    #[test]
    fn fractional_rect_edges() {
        let cap = run(&rect_path(10.3, 10.7, 60.9, 70.1), FillRule::Winding, 80, 80);

        // Interior is fully covered.
        assert_eq!(cap.at(30, 30), 255);
        assert_eq!(cap.at(11, 11), 255);

        // Fractional edges.
        approx(cap.at(10, 30), 0.7); // left  (x = 10.3)
        approx(cap.at(30, 10), 0.3); // top   (y = 10.7)
        approx(cap.at(30, 70), 0.1); // bottom (y = 70.1)
        approx(cap.at(60, 30), 0.9); // right (x = 60.9)

        // Corner coverage is the product of the two partial edges.
        approx(cap.at(10, 10), 0.7 * 0.3);

        // Fully outside.
        assert_eq!(cap.at(9, 30), 0);
        assert_eq!(cap.at(61, 30), 0);
        assert_eq!(cap.at(30, 9), 0);
        assert_eq!(cap.at(30, 71), 0);
    }

    #[test]
    fn triangle_scanline_area() {
        // Vertices: (10.3,10.7), (60.9,70.1), (10.3,70.1).
        let mut pb = PathBuilder::new();
        pb.move_to(10.3, 10.7);
        pb.line_to(60.9, 70.1);
        pb.line_to(10.3, 70.1);
        pb.close();
        let path = pb.finish().unwrap();

        let cap = run(&path, FillRule::Winding, 80, 80);

        let top = 10.7f64;
        let bottom = 70.1f64;
        let slope = (60.9 - 10.3) / (70.1 - 10.7);

        for row in 0..80u32 {
            let y_lo = (row as f64).max(top);
            let y_hi = (row as f64 + 1.0).min(bottom);
            if y_hi <= y_lo {
                continue;
            }
            // Integral of the horizontal cross-section width over the row.
            let f = |y: f64| slope * 0.5 * (y - top) * (y - top);
            let expected = f(y_hi) - f(y_lo);
            let got = cap.row_sum(row);

            // On the two boundary rows every column is a constant fraction
            // high, so 8-bit rounding of each column biases the sum by up to
            // ~0.5/255 per column; give those rows room for that.
            let tol = if row == 10 || row == 70 {
                0.5 * f64::from(cap.width) / 255.0 + 2.0 / 255.0
            } else {
                2.5 / 255.0
            };
            assert!(
                (got - expected).abs() <= tol,
                "row {} area {:.5}, expected {:.5} (delta {:.5}, tol {:.5})",
                row,
                got,
                expected,
                (got - expected).abs(),
                tol
            );
        }
    }

    #[test]
    fn even_odd_hole_vs_nonzero() {
        let mut pb = PathBuilder::new();
        pb.push_rect(Rect::from_ltrb(5.0, 5.0, 25.0, 25.0).unwrap());
        pb.push_rect(Rect::from_ltrb(15.0, 15.0, 35.0, 35.0).unwrap());
        let path = pb.finish().unwrap();

        let nonzero = run(&path, FillRule::Winding, 45, 45);
        let even_odd = run(&path, FillRule::EvenOdd, 45, 45);

        // Overlap: filled for NonZero, punched out for EvenOdd.
        assert_eq!(nonzero.at(20, 20), 255);
        assert_eq!(even_odd.at(20, 20), 0);

        // Regions covered by only one rectangle are filled for both rules.
        assert_eq!(nonzero.at(7, 7), 255);
        assert_eq!(even_odd.at(7, 7), 255);
        assert_eq!(nonzero.at(32, 32), 255);
        assert_eq!(even_odd.at(32, 32), 255);
    }

    #[test]
    fn sub_pixel_thin_line_survives() {
        // A 0.25px wide vertical bar must not disappear.
        let cap = run(&rect_path(20.1, 10.0, 20.35, 30.0), FillRule::Winding, 40, 40);
        approx(cap.at(20, 20), 0.25);
        assert_eq!(cap.at(21, 20), 0);

        // A nominal 1px bar stays fully opaque.
        let cap = run(&rect_path(10.0, 10.0, 11.0, 30.0), FillRule::Winding, 40, 40);
        assert_eq!(cap.at(10, 20), 255);
        assert_eq!(cap.at(11, 20), 0);
    }

    #[test]
    fn empty_and_degenerate_paths() {
        // Empty path.
        let mut cap = Capture::new(20, 20);
        let clip = ScreenIntRect::from_xywh(0, 0, 20, 20).unwrap();
        assert!(PathBuilder::new().finish().is_none());

        // A single open segment has no area.
        let mut pb = PathBuilder::new();
        pb.move_to(2.0, 2.0);
        pb.line_to(18.0, 18.0);
        let line = pb.finish().unwrap();
        let cap2 = run(&line, FillRule::Winding, 20, 20);
        assert_eq!(cap2.total(), 0.0);

        // A zero-width rectangle encloses no area.
        let cap3 = run(&rect_path(10.0, 2.0, 10.0, 18.0), FillRule::Winding, 20, 20);
        assert_eq!(cap3.total(), 0.0);

        // The empty clip / path fill leaves the capture untouched.
        fill_path(&line, FillRule::Winding, tiny_skia_path::Transform::identity(), &clip, &mut cap);
        assert_eq!(cap.rows_blitted, 0);
    }

    #[test]
    fn circle_area_matches_analytic() {
        let path = PathBuilder::from_circle(60.0, 60.0, 40.0).unwrap();
        let cap = run(&path, FillRule::Winding, 121, 121);

        assert_eq!(cap.at(60, 60), 255);

        let expected = core::f64::consts::PI * 40.0 * 40.0;
        let got = cap.total();
        let rel = (got - expected).abs() / expected;
        assert!(rel < 0.02, "circle area {:.2}, expected {:.2} (rel {:.4})", got, expected, rel);
    }
}

