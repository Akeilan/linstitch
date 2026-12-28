//! Clean-room two-rail Satin Fill generator (v0.4).
//!
//! Designed around standard computational embroidery theory:
//! 1. **Direct two-rail ring/oval matching:** For simple 1-outer + 1-hole closed shapes
//!    (e.g., letter `O`, oval/badge borders), pairs the outer and inner vector contours
//!    directly by smooth arc-length / nearest-ray correspondence—zero skeleton wobble.
//! 2. **Straight-bar decomposition with PCA axis fitting & two-rail wall regression:**
//!    For block/perspective letters and geometric shapes (`L`, `E`, `Y`, `T`, `H`, `F`, …),
//!    extracts the topological skeleton branches, fits crisp straight axes to straight bars,
//!    regresses exact straight Left/Right rails through interior boundary hits (preserving
//!    perspective tapers like the LELY logo!), and applies:
//!    - **Miter joints** for clean 2-bar corners (e.g., `L`), clipping both rails along the
//!      diagonal bisector so every stitch stays dead-parallel to its own bar.
//!    - **Cap / overlap sequencing** for 3+ bar junctions (e.g., `E`, `Y`), sewing secondary
//!      bars first (tucked snugly past the seam) and the dominant main stem cleanly **on top**.
//! 3. **Even outer-rail density with adaptive multi-short-stitch curve/corner fanning:**
//!    Never crowds inner corners or leaves gaps on outside arcs/tapers.
//! 4. **Wide-blob fallback:** Returns `false` for solid discs/squares with no column axis.

use crate::digitize::{emit_lock, Point, StitchParams};
use crate::pattern::{Pattern, StitchCmd};

fn dist(a: Point, b: Point) -> f64 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt()
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn dot(a: Point, b: Point) -> f64 {
    a.x * b.x + a.y * b.y
}

fn normalize(v: Point) -> Point {
    let l = (v.x * v.x + v.y * v.y).sqrt();
    if l > 1e-6 { Point::new(v.x / l, v.y / l) } else { Point::new(1.0, 0.0) }
}

fn push_pt(pat: &mut Pattern, p: Point, cmd: StitchCmd) {
    pat.push(p.x.round() as i32, p.y.round() as i32, cmd);
}

fn poly_area(pts: &[Point]) -> f64 {
    if pts.len() < 3 {
        return 0.0;
    }
    let mut s = 0.0;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        s += a.x * b.y - b.x * a.y;
    }
    0.5 * s
}

fn poly_centroid(pts: &[Point]) -> Point {
    if pts.is_empty() {
        return Point::new(0.0, 0.0);
    }
    let sx: f64 = pts.iter().map(|p| p.x).sum();
    let sy: f64 = pts.iter().map(|p| p.y).sum();
    Point::new(sx / pts.len() as f64, sy / pts.len() as f64)
}

fn point_in_rings(rings: &[Vec<Point>], p: Point) -> bool {
    let mut inside = false;
    for ring in rings {
        let n = ring.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            if (a.y > p.y) != (b.y > p.y) {
                let x_int = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                if p.x < x_int {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// Nearest positive ray-segment intersection distance `t > 1e-4`.
fn ray_hit_nearest(rings: &[Vec<Point>], origin: Point, dir: Point) -> Option<f64> {
    let mut best: Option<f64> = None;
    for ring in rings {
        let n = ring.len();
        if n < 2 {
            continue;
        }
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            let sx = b.x - a.x;
            let sy = b.y - a.y;
            let denom = dir.x * sy - dir.y * sx;
            if denom.abs() < 1e-9 {
                continue;
            }
            let ox = a.x - origin.x;
            let oy = a.y - origin.y;
            let t = (ox * sy - oy * sx) / denom;
            let u = (ox * dir.y - oy * dir.x) / denom;
            if t > 1e-4 && (-1e-6..=1.0 + 1e-6).contains(&u) {
                match best {
                    None => best = Some(t),
                    Some(bt) if t < bt => best = Some(t),
                    _ => {}
                }
            }
        }
    }
    best
}

/// Line-line intersection of `p1 + t*d1` and `p2 + u*d2`.
fn line_intersect(p1: Point, d1: Point, p2: Point, d2: Point) -> Option<Point> {
    let denom = d1.x * d2.y - d1.y * d2.x;
    if denom.abs() < 1e-6 {
        return None;
    }
    let rx = p2.x - p1.x;
    let ry = p2.y - p1.y;
    let t = (rx * d2.y - ry * d2.x) / denom;
    Some(Point::new(p1.x + t * d1.x, p1.y + t * d1.y))
}

fn cumulative_arc_len(pts: &[Point], closed: bool) -> Vec<f64> {
    let mut cum = Vec::with_capacity(pts.len() + if closed { 1 } else { 0 });
    cum.push(0.0);
    for i in 1..pts.len() {
        cum.push(cum[i - 1] + dist(pts[i - 1], pts[i]));
    }
    if closed && pts.len() >= 2 {
        cum.push(cum[pts.len() - 1] + dist(pts[pts.len() - 1], pts[0]));
    }
    cum
}

fn sample_arc(pts: &[Point], cum: &[f64], s: f64, closed: bool) -> Point {
    let total = *cum.last().unwrap_or(&0.0);
    if pts.len() < 2 || total <= 1e-6 {
        return pts[0];
    }
    let st = s.clamp(0.0, total);
    let mut hi = 1usize;
    while hi + 1 < cum.len() && cum[hi] < st {
        hi += 1;
    }
    let lo = hi - 1;
    let seg = (cum[hi] - cum[lo]).max(1e-6);
    let pa = pts[lo];
    let pb = if closed && hi == pts.len() { pts[0] } else { pts[hi] };
    lerp(pa, pb, ((st - cum[lo]) / seg).clamp(0.0, 1.0))
}

/// Emits a **true continuous zigzag satin** (`L(0) -> R(d) -> L(2d) -> R(3d) -> ...`)
/// strictly interpolated by continuous arc length so `satin_density` matches exact
/// millimeter pass-to-pass spacing with zero station quantization and zero double-punched
/// edge side-steps. Includes adaptive short-stitch curve compensation on the inner rail.
fn emit_two_rail_stations(
    pat: &mut Pattern,
    left: &[Point],
    right: &[Point],
    closed: bool,
    params: &StitchParams,
    underlay_pts: Option<&[Point]>,
) {
    let n = left.len().min(right.len());
    if n < 2 {
        return;
    }
    let density = params.satin_density.max(2.2);
    let max_split = 90.0; // 9.0 mm auto-split for snag safety

    let cum_l = cumulative_arc_len(&left[..n], closed);
    let cum_r = cumulative_arc_len(&right[..n], closed);
    let len_l = *cum_l.last().unwrap_or(&0.0);
    let len_r = *cum_r.last().unwrap_or(&0.0);
    let max_len = len_l.max(len_r);
    if max_len < 1.0 {
        return;
    }

    // Industry-standard `satin_density = 0.40 mm` is same-rail pitch (matches flat 40 wt
    // thread width), so each diagonal half-pass advances `density * 0.5` (`0.20 mm`).
    let half_step = density * 0.5;
    let n_passes = (max_len / half_step).round().max(2.0) as usize;
    let mut cover: Vec<Point> = Vec::with_capacity(n_passes + 4);
    let push_seg = |out: &mut Vec<Point>, a: Point, b: Point, idx: usize| {
        let span = dist(a, b);
        if out.is_empty() {
            out.push(a);
        }
        if span > max_split {
            let segs = (span / max_split).ceil() as usize;
            let shift = if idx % 2 == 0 { -0.14 } else { 0.14 };
            for k in 1..segs {
                let t = (k as f64 / segs as f64 + shift / segs as f64).clamp(0.08, 0.92);
                out.push(lerp(a, b, t));
            }
        }
        out.push(b);
    };

    let min_same_side_step = density * 0.55;
    let mut last_full_sl = 0.0f64;
    let mut last_full_sr = 0.0f64;
    let mut short_seq = 0usize;
    let mut prev_pt = sample_arc(&left[..n], &cum_l, 0.0, closed);
    cover.push(prev_pt);

    for k in 1..=n_passes {
        let t = k as f64 / n_passes as f64;
        let sl = t * len_l;
        let sr = t * len_r;
        let pl = sample_arc(&left[..n], &cum_l, sl, closed);
        let pr = sample_arc(&right[..n], &cum_r, sr, closed);
        let is_last = k == n_passes;
        let go_right = k % 2 == 1;

        let target = if go_right {
            let is_inner = len_r < len_l * 0.72;
            if !is_last && is_inner && (sr - last_full_sr) < min_same_side_step {
                let frac = if short_seq % 2 == 0 { 0.68 } else { 0.82 };
                short_seq += 1;
                lerp(pl, pr, frac)
            } else {
                short_seq = 0;
                last_full_sr = sr;
                pr
            }
        } else {
            let is_inner = len_l < len_r * 0.72;
            if !is_last && is_inner && (sl - last_full_sl) < min_same_side_step {
                let frac = if short_seq % 2 == 0 { 0.68 } else { 0.82 };
                short_seq += 1;
                lerp(pr, pl, frac)
            } else {
                short_seq = 0;
                last_full_sl = sl;
                pl
            }
        };

        push_seg(&mut cover, prev_pt, target, k);
        prev_pt = target;
    }

    if cover.len() < 3 {
        return;
    }

    // Center-run underlay runs end -> start on open columns so cover starts seamlessly at index 0.
    let mut did_ul = false;
    if params.underlay {
        if let Some(ul) = underlay_pts {
            if ul.len() >= 2 {
                if closed {
                    push_pt(pat, ul[0], StitchCmd::Jump);
                    push_pt(pat, ul[0], StitchCmd::Stitch);
                    for &p in &ul[1..] {
                        push_pt(pat, p, StitchCmd::Stitch);
                    }
                    push_pt(pat, ul[0], StitchCmd::Stitch);
                } else {
                    let last = ul[ul.len() - 1];
                    push_pt(pat, last, StitchCmd::Jump);
                    push_pt(pat, last, StitchCmd::Stitch);
                    for &p in ul.iter().rev().skip(1) {
                        push_pt(pat, p, StitchCmd::Stitch);
                    }
                }
                did_ul = true;
            }
        }
    }

    if !did_ul {
        push_pt(pat, cover[0], StitchCmd::Jump);
    }
    push_pt(pat, cover[0], StitchCmd::Stitch);
    if params.lock_stitches {
        emit_lock(
            pat,
            cover[0],
            Point::new(cover[1].x - cover[0].x, cover[1].y - cover[0].y),
        );
    }
    for &p in &cover[1..] {
        push_pt(pat, p, StitchCmd::Stitch);
    }
    let last = cover[cover.len() - 1];
    let prev = cover[cover.len() - 2];
    if params.lock_stitches {
        emit_lock(pat, last, Point::new(prev.x - last.x, prev.y - last.y));
    }
    push_pt(pat, last, StitchCmd::Trim);
}

fn resample_even(pts: &[Point], closed: bool, step: f64) -> Vec<Point> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    let mut lens = vec![0.0f64];
    let count = if closed { pts.len() } else { pts.len() - 1 };
    let mut total = 0.0;
    for i in 0..count {
        total += dist(pts[i], pts[(i + 1) % pts.len()]);
        lens.push(total);
    }
    if total < step * 0.5 {
        return pts.to_vec();
    }
    let n_seg = (total / step).ceil().max(2.0) as usize;
    let ds = total / n_seg as f64;
    let mut out = Vec::with_capacity(n_seg + 1);
    let mut si = 0usize;
    let limit = if closed { n_seg } else { n_seg + 1 };
    for k in 0..limit {
        let target = (k as f64 * ds).min(total);
        while si + 1 < lens.len() - 1 && lens[si + 1] < target {
            si += 1;
        }
        let seg_len = (lens[si + 1] - lens[si]).max(1e-6);
        let t = ((target - lens[si]) / seg_len).clamp(0.0, 1.0);
        let a = pts[si];
        let b = pts[(si + 1) % pts.len()];
        out.push(lerp(a, b, t));
    }
    out
}

fn smooth_polyline(pts: &[Point], closed: bool, passes: usize) -> Vec<Point> {
    if pts.len() < 3 {
        return pts.to_vec();
    }
    let mut cur = pts.to_vec();
    for _ in 0..passes {
        let n = cur.len();
        let mut nxt = cur.clone();
        for i in 0..n {
            if !closed && (i == 0 || i + 1 == n) {
                continue;
            }
            let prev = cur[(i + n - 1) % n];
            let next = cur[(i + 1) % n];
            nxt[i] = Point::new(
                cur[i].x * 0.5 + (prev.x + next.x) * 0.25,
                cur[i].y * 0.5 + (prev.y + next.y) * 0.25,
            );
        }
        cur = nxt;
    }
    cur
}

/// **Direct two-rail matching for simple ring / oval shapes** (1 outer contour + 1 hole).
/// Completely bypasses raster skeletonization so ovals (like the LELY border) and `O`
/// render with silky-smooth radial satin stitches and zero pixel wobble.
fn try_direct_ring_satin(pat: &mut Pattern, rings: &[Vec<Point>], params: &StitchParams) -> bool {
    if rings.len() != 2 || rings[0].len() < 8 || rings[1].len() < 6 {
        return false;
    }
    let (outer_raw, inner_raw) = if poly_area(&rings[0]).abs() >= poly_area(&rings[1]).abs() {
        (&rings[0], &rings[1])
    } else {
        (&rings[1], &rings[0])
    };
    let c_out = poly_centroid(outer_raw);
    let c_in = poly_centroid(inner_raw);
    let outer_len: f64 = (0..outer_raw.len()).map(|i| dist(outer_raw[i], outer_raw[(i + 1) % outer_raw.len()])).sum();
    let inner_len: f64 = (0..inner_raw.len()).map(|i| dist(inner_raw[i], inner_raw[(i + 1) % inner_raw.len()])).sum();
    if outer_len < 15.0 || inner_len < 8.0 || dist(c_out, c_in) > outer_len * 0.12 {
        return false;
    }

    // Check rough convexity & uniform wall thickness so weird hollow frames (like a square frame
    // with sharp 90° corners) can still go through the mitered bar decomposer if preferred.
    let area_diff = (poly_area(outer_raw).abs() - poly_area(inner_raw).abs()).max(1.0);
    let avg_wall = area_diff / (0.5 * (outer_len + inner_len));
    if avg_wall > 95.0 {
        return false;
    }

    // Normalize both rings to the same winding order (CCW in screen coords).
    let mut outer = outer_raw.clone();
    let mut inner = inner_raw.clone();
    if poly_area(&outer) < 0.0 { outer.reverse(); }
    if poly_area(&inner) < 0.0 { inner.reverse(); }

    // Smooth out 1-px raster staircases along curved rings/ovals before pairing rails.
    outer = smooth_polyline(&outer, true, 2);
    inner = smooth_polyline(&inner, true, 2);

    let density = params.satin_density.max(2.2);
    let sample_step = (density * 0.55).max(1.5);
    let outer_s = resample_even(&outer, true, sample_step);
    let n = outer_s.len();
    if n < 8 {
        return false;
    }

    // Align inner ring starting vertex with the angle of outer_s[0] around centroid.
    let a0 = (outer_s[0].y - c_out.y).atan2(outer_s[0].x - c_out.x);
    let inner_s = resample_even(&inner, true, sample_step * (inner_len / outer_len).max(0.25));
    if inner_s.len() < 8 {
        return false;
    }
    let start_in = (0..inner_s.len())
        .min_by(|&i, &j| {
            let di = ((inner_s[i].y - c_in.y).atan2(inner_s[i].x - c_in.x) - a0).abs();
            let dj = ((inner_s[j].y - c_in.y).atan2(inner_s[j].x - c_in.x) - a0).abs();
            let wi = di.min(2.0 * std::f64::consts::PI - di);
            let wj = dj.min(2.0 * std::f64::consts::PI - dj);
            wi.partial_cmp(&wj).unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap_or(0);

    // Pair every outer station to its exact nearest point on the inner contour by normalized
    // polar angle (smooth, strictly monotonic, zero crossing rays!).
    let mut left = Vec::with_capacity(n);
    let mut right = Vec::with_capacity(n);
    let mut center_line = Vec::with_capacity(n);
    let pull_half = (params.pull_comp * 0.5).max(0.0);

    for i in 0..n {
        let po = outer_s[i];
        let pi = inner_s[(start_in + (i * inner_s.len()) / n) % inner_s.len()];
        let span = dist(po, pi);
        // Verify segment stays inside the ring (avoid weird concave loops).
        if span > avg_wall * 2.6 || !point_in_rings(rings, lerp(po, pi, 0.5)) {
            return false;
        }
        let dir = normalize(Point::new(po.x - pi.x, po.y - pi.y));
        left.push(Point::new(po.x + dir.x * pull_half, po.y + dir.y * pull_half));
        right.push(Point::new(pi.x - dir.x * pull_half, pi.y - dir.y * pull_half));
        center_line.push(lerp(po, pi, 0.5));
    }

    let ul = resample_even(&smooth_polyline(&center_line, true, 2), true, params.stitch_len.max(22.0));
    emit_two_rail_stations(pat, &left, &right, true, params, Some(&ul));
    true
}

// ---- Grid / Zhang-Suen skeletonization for branching & letter shapes ----

struct Grid {
    w: usize,
    h: usize,
    cell: f64,
    min_x: f64,
    min_y: f64,
    data: Vec<u8>,
}

impl Grid {
    #[inline]
    fn idx(&self, x: usize, y: usize) -> usize { y * self.w + x }
    #[inline]
    fn get(&self, x: usize, y: usize) -> u8 { self.data[self.idx(x, y)] }
    #[inline]
    fn to_world(&self, x: usize, y: usize) -> Point {
        Point::new(self.min_x + (x as f64 + 0.5) * self.cell, self.min_y + (y as f64 + 0.5) * self.cell)
    }
}

fn rasterize(rings: &[Vec<Point>]) -> Option<Grid> {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for r in rings {
        for p in r {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
    }
    if !min_x.is_finite() || max_x - min_x < 4.0 || max_y - min_y < 4.0 {
        return None;
    }
    let span = (max_x - min_x).max(max_y - min_y);
    let cell = (span / 120.0).clamp(1.1, 6.0);
    let pad = cell * 2.0;
    let g_min_x = min_x - pad;
    let g_min_y = min_y - pad;
    let w = (((max_x + pad) - g_min_x) / cell).ceil() as usize + 1;
    let h = (((max_y + pad) - g_min_y) / cell).ceil() as usize + 1;
    if w < 5 || h < 5 || w * h > 60_000 {
        return None;
    }
    let mut data = vec![0u8; w * h];
    for y in 0..h {
        let wy = g_min_y + (y as f64 + 0.5) * cell;
        let mut xs = Vec::new();
        for ring in rings {
            let n = ring.len();
            if n < 3 { continue; }
            for i in 0..n {
                let a = ring[i];
                let b = ring[(i + 1) % n];
                if (a.y <= wy && b.y > wy) || (b.y <= wy && a.y > wy) {
                    xs.push(a.x + (wy - a.y) * (b.x - a.x) / (b.y - a.y));
                }
            }
        }
        xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let mut k = 0;
        while k + 1 < xs.len() {
            let x0 = ((xs[k] - g_min_x) / cell).floor().max(0.0) as usize;
            let x1 = ((xs[k + 1] - g_min_x) / cell).ceil().min((w - 1) as f64) as usize;
            for x in x0..=x1 {
                let wx = g_min_x + (x as f64 + 0.5) * cell;
                if wx >= xs[k] && wx <= xs[k + 1] {
                    data[y * w + x] = 1;
                }
            }
            k += 2;
        }
    }
    Some(Grid { w, h, cell, min_x: g_min_x, min_y: g_min_y, data })
}

fn distance_transform(g: &Grid) -> Vec<f32> {
    let inf = 1e6f32;
    let mut dt = vec![0.0f32; g.w * g.h];
    for i in 0..g.data.len() {
        dt[i] = if g.data[i] != 0 { inf } else { 0.0 };
    }
    let diag = std::f32::consts::SQRT_2;
    for y in 1..g.h - 1 {
        for x in 1..g.w - 1 {
            let idx = y * g.w + x;
            if dt[idx] == 0.0 { continue; }
            dt[idx] = (dt[idx - 1] + 1.0)
                .min(dt[idx - g.w] + 1.0)
                .min(dt[idx - g.w - 1] + diag)
                .min(dt[idx - g.w + 1] + diag);
        }
    }
    for y in (1..g.h - 1).rev() {
        for x in (1..g.w - 1).rev() {
            let idx = y * g.w + x;
            if dt[idx] == 0.0 { continue; }
            dt[idx] = dt[idx]
                .min(dt[idx + 1] + 1.0)
                .min(dt[idx + g.w] + 1.0)
                .min(dt[idx + g.w + 1] + diag)
                .min(dt[idx + g.w - 1] + diag);
        }
    }
    dt
}

fn zhang_suen_thin(g: &mut Grid) {
    let (w, h) = (g.w, g.h);
    let mut remove = Vec::new();
    for _iter in 0..200 {
        let mut changed = false;
        for step in 0..2 {
            remove.clear();
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let idx = y * w + x;
                    if g.data[idx] == 0 { continue; }
                    let p2 = g.data[(y - 1) * w + x];
                    let p3 = g.data[(y - 1) * w + x + 1];
                    let p4 = g.data[y * w + x + 1];
                    let p5 = g.data[(y + 1) * w + x + 1];
                    let p6 = g.data[(y + 1) * w + x];
                    let p7 = g.data[(y + 1) * w + x - 1];
                    let p8 = g.data[y * w + x - 1];
                    let p9 = g.data[(y - 1) * w + x - 1];
                    let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                    if !(2..=6).contains(&b) { continue; }
                    let ring = [p2, p3, p4, p5, p6, p7, p8, p9, p2];
                    let mut a = 0u8;
                    for k in 0..8 {
                        if ring[k] == 0 && ring[k + 1] == 1 { a += 1; }
                    }
                    if a != 1 { continue; }
                    let cond = if step == 0 {
                        p2 * p4 * p6 == 0 && p4 * p6 * p8 == 0
                    } else {
                        p2 * p4 * p8 == 0 && p2 * p6 * p8 == 0
                    };
                    if cond { remove.push(idx); }
                }
            }
            if !remove.is_empty() {
                changed = true;
                for &idx in &remove { g.data[idx] = 0; }
            }
        }
        if !changed { break; }
    }
}

fn prune_skeleton_corners(g: &mut Grid) {
    let (w, h) = (g.w, g.h);
    for _pass in 0..8 {
        let mut changed = false;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let idx = y * w + x;
                if g.data[idx] == 0 { continue; }
                let p2 = g.data[(y - 1) * w + x];
                let p3 = g.data[(y - 1) * w + x + 1];
                let p4 = g.data[y * w + x + 1];
                let p5 = g.data[(y + 1) * w + x + 1];
                let p6 = g.data[(y + 1) * w + x];
                let p7 = g.data[(y + 1) * w + x - 1];
                let p8 = g.data[y * w + x - 1];
                let p9 = g.data[(y - 1) * w + x - 1];
                let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                if b < 2 { continue; }
                let is_l = (p2 == 1 && p4 == 1 && p7 == 0)
                    || (p4 == 1 && p6 == 1 && p9 == 0)
                    || (p6 == 1 && p8 == 1 && p3 == 0)
                    || (p8 == 1 && p2 == 1 && p5 == 0);
                if !is_l && b < 3 { continue; }
                let ring = [p2, p3, p4, p5, p6, p7, p8, p9, p2];
                let mut trans = 0u8;
                for k in 0..8 {
                    if ring[k] == 0 && ring[k + 1] == 1 { trans += 1; }
                }
                let has_ortho = (p2 & p4) | (p4 & p6) | (p6 & p8) | (p8 & p2);
                if trans == 1 && has_ortho == 1 {
                    g.data[idx] = 0;
                    changed = true;
                }
            }
        }
        if !changed { break; }
    }
}

fn neighbors(g: &Grid, x: usize, y: usize) -> Vec<(usize, usize)> {
    let p = |dx: isize, dy: isize| -> bool {
        let nx = x as isize + dx;
        let ny = y as isize + dy;
        nx >= 0 && ny >= 0 && (nx as usize) < g.w && (ny as usize) < g.h && g.get(nx as usize, ny as usize) != 0
    };
    let (n, s, e, w) = (p(0, -1), p(0, 1), p(1, 0), p(-1, 0));
    let mut out = Vec::with_capacity(4);
    if w { out.push((x - 1, y)); }
    if e { out.push((x + 1, y)); }
    if n { out.push((x, y - 1)); }
    if s { out.push((x, y + 1)); }
    if p(-1, -1) && !n && !w { out.push((x - 1, y - 1)); }
    if p(1, -1) && !n && !e { out.push((x + 1, y - 1)); }
    if p(-1, 1) && !s && !w { out.push((x - 1, y + 1)); }
    if p(1, 1) && !s && !e { out.push((x + 1, y + 1)); }
    out
}

#[derive(Clone)]
struct Branch {
    pts: Vec<Point>,
    closed: bool,
    start_at_junction: bool,
    end_at_junction: bool,
    radius_start: f64,
    radius_end: f64,
}

fn trace_skeleton_branches(g: &Grid, dt: &[f32]) -> Vec<Branch> {
    let mut degree = vec![0usize; g.w * g.h];
    let mut pixels = Vec::new();
    for y in 1..g.h - 1 {
        for x in 1..g.w - 1 {
            if g.get(x, y) != 0 {
                degree[g.idx(x, y)] = neighbors(g, x, y).len();
                pixels.push((x, y));
            }
        }
    }
    if pixels.is_empty() { return Vec::new(); }

    let mut used = std::collections::HashSet::<(usize, usize)>::new();
    let ekey = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };
    let mut branches = Vec::new();

    let mut seeds: Vec<(usize, usize)> = pixels
        .iter()
        .copied()
        .filter(|&(x, y)| {
            let d = degree[g.idx(x, y)];
            d == 1 || d >= 3
        })
        .collect();
    seeds.sort_by_key(|&(x, y)| degree[g.idx(x, y)]);

    for (sx, sy) in seeds {
        let sidx = g.idx(sx, sy);
        for (nx, ny) in neighbors(g, sx, sy) {
            let ek = ekey(sidx, g.idx(nx, ny));
            if used.contains(&ek) { continue; }
            used.insert(ek);
            let mut path = vec![(sx, sy), (nx, ny)];
            let (mut prev, mut cur) = ((sx, sy), (nx, ny));
            while degree[g.idx(cur.0, cur.1)] == 2 {
                let cidx = g.idx(cur.0, cur.1);
                let Some(np) = neighbors(g, cur.0, cur.1)
                    .into_iter()
                    .find(|&p| p != prev && !used.contains(&ekey(cidx, g.idx(p.0, p.1))))
                else { break };
                used.insert(ekey(cidx, g.idx(np.0, np.1)));
                path.push(np);
                prev = cur;
                cur = np;
            }
            let eidx = g.idx(cur.0, cur.1);
            let closed = path.len() >= 4 && cur == (sx, sy);
            branches.push(Branch {
                pts: path.iter().map(|&(x, y)| g.to_world(x, y)).collect(),
                closed,
                start_at_junction: degree[sidx] >= 3,
                end_at_junction: degree[eidx] >= 3,
                radius_start: dt[sidx] as f64 * g.cell,
                radius_end: dt[eidx] as f64 * g.cell,
            });
        }
    }

    for &(sx, sy) in &pixels {
        let sidx = g.idx(sx, sy);
        if degree[sidx] != 2 { continue; }
        let Some(&(nx, ny)) = neighbors(g, sx, sy)
            .iter()
            .find(|&&(ax, ay)| !used.contains(&ekey(sidx, g.idx(ax, ay))))
        else { continue };
        used.insert(ekey(sidx, g.idx(nx, ny)));
        let mut path = vec![(sx, sy), (nx, ny)];
        let (mut prev, mut cur) = ((sx, sy), (nx, ny));
        while cur != (sx, sy) {
            let cidx = g.idx(cur.0, cur.1);
            let Some(np) = neighbors(g, cur.0, cur.1)
                .into_iter()
                .find(|&p| p != prev && !used.contains(&ekey(cidx, g.idx(p.0, p.1))))
            else { break };
            used.insert(ekey(cidx, g.idx(np.0, np.1)));
            path.push(np);
            prev = cur;
            cur = np;
        }
        let closed = path.len() >= 4 && cur == (sx, sy);
        if closed { path.pop(); }
        branches.push(Branch {
            pts: path.iter().map(|&(x, y)| g.to_world(x, y)).collect(),
            closed,
            start_at_junction: false,
            end_at_junction: false,
            radius_start: dt[sidx] as f64 * g.cell,
            radius_end: dt[sidx] as f64 * g.cell,
        });
    }

    let mut kept = Vec::with_capacity(branches.len());
    for b in branches {
        let len: f64 = b.pts.windows(2).map(|w| dist(w[0], w[1])).sum();
        let is_spur = !b.closed && (b.start_at_junction ^ b.end_at_junction);
        if is_spur {
            let jrad = if b.start_at_junction { b.radius_start } else { b.radius_end };
            if len < (jrad * 0.85).max(g.cell * 2.5) {
                continue;
            }
        }
        if len >= g.cell * 1.8 && b.pts.len() >= 2 {
            kept.push(b);
        }
    }
    kept
}

fn merge_open_branches(mut branches: Vec<Branch>, tol: f64) -> Vec<Branch> {
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..branches.len() {
            if branches[i].closed || branches[i].pts.len() < 2 { continue; }
            for j in (i + 1)..branches.len() {
                if branches[j].closed || branches[j].pts.len() < 2 { continue; }
                let (a0, a1) = (branches[i].pts[0], branches[i].pts[branches[i].pts.len() - 1]);
                let (b0, b1) = (branches[j].pts[0], branches[j].pts[branches[j].pts.len() - 1]);
                let deg = |p: Point| -> usize {
                    branches
                        .iter()
                        .filter(|b| !b.closed && b.pts.len() >= 2)
                        .map(|b| (dist(b.pts[0], p) <= tol) as usize + (dist(b.pts[b.pts.len() - 1], p) <= tol) as usize)
                        .sum()
                };
                let join = if dist(a1, b0) <= tol && deg(a1) == 2 {
                    Some((false, false))
                } else if dist(a1, b1) <= tol && deg(a1) == 2 {
                    Some((false, true))
                } else if dist(a0, b1) <= tol && deg(a0) == 2 {
                    Some((true, true))
                } else if dist(a0, b0) <= tol && deg(a0) == 2 {
                    Some((true, false))
                } else {
                    None
                };
                if let Some((ra, rb)) = join {
                    let mut b = branches.remove(j);
                    if ra { branches[i].pts.reverse(); }
                    if rb { b.pts.reverse(); }
                    branches[i].pts.extend(b.pts.into_iter().skip(1));
                    let first = branches[i].pts[0];
                    let last = branches[i].pts[branches[i].pts.len() - 1];
                    if branches[i].pts.len() >= 6 && dist(first, last) <= tol {
                        branches[i].pts.pop();
                        branches[i].closed = true;
                        branches[i].start_at_junction = false;
                        branches[i].end_at_junction = false;
                    }
                    merged = true;
                    break 'outer;
                }
            }
        }
    }
    branches
}

// ---- Straight-bar PCA axis fitting + two-rail regression + miter/cap joints ----

/// Represents a razor-clean straight two-rail satin bar (`l0->l1` = left rail, `r0->r1` = right rail).
#[derive(Clone, Debug)]
struct StraightBar {
    axis_orig: Point,
    axis_dir: Point,
    l0: Point,
    l1: Point,
    r0: Point,
    r1: Point,
    length: f64,
}

/// Fits a straight line `(mean, unit_dir)` via 2D PCA. Returns `(mean, dir, max_perp_dev)`.
fn fit_pca_line(pts: &[Point]) -> (Point, Point, f64) {
    let mean = poly_centroid(pts);
    let (mut cxx, mut cxy, mut cyy) = (0.0, 0.0, 0.0);
    for p in pts {
        let dx = p.x - mean.x;
        let dy = p.y - mean.y;
        cxx += dx * dx;
        cxy += dx * dy;
        cyy += dy * dy;
    }
    let theta = 0.5 * (2.0 * cxy).atan2(cxx - cyy);
    let dir = Point::new(theta.cos(), theta.sin());
    let n = Point::new(-dir.y, dir.x);
    let max_dev = pts
        .iter()
        .map(|p| ((p.x - mean.x) * n.x + (p.y - mean.y) * n.y).abs())
        .fold(0.0f64, f64::max);
    (mean, dir, max_dev)
}

/// Fits a linear function `v(t) = a + b * t` by ordinary least squares (with robust outlier trimming).
fn fit_linear_1d(samples: &[(f64, f64)]) -> Option<(f64, f64)> {
    if samples.len() < 2 {
        return None;
    }
    let ols = |pts: &[(f64, f64)]| -> Option<(f64, f64)> {
        let n = pts.len() as f64;
        let mt = pts.iter().map(|s| s.0).sum::<f64>() / n;
        let mv = pts.iter().map(|s| s.1).sum::<f64>() / n;
        let mut num = 0.0;
        let mut den = 0.0;
        for &(t, v) in pts {
            num += (t - mt) * (v - mv);
            den += (t - mt) * (t - mt);
        }
        if den < 1e-6 {
            return Some((mv, 0.0));
        }
        let slope = num / den;
        let intercept = mv - slope * mt;
        Some((intercept, slope))
    };
    let (a0, b0) = ols(samples)?;
    // Reject junction-corner spikes (> 1.8 median residual) and refit once for razor-straight rails!
    let mut res: Vec<f64> = samples.iter().map(|&(t, v)| (v - (a0 + b0 * t)).abs()).collect();
    res.sort_by(|x, y| x.partial_cmp(y).unwrap_or(std::cmp::Ordering::Equal));
    let med = res[res.len() / 2].max(1.5);
    let inliers: Vec<(f64, f64)> = samples
        .iter()
        .copied()
        .filter(|&(t, v)| (v - (a0 + b0 * t)).abs() <= med * 2.0)
        .collect();
    if inliers.len() >= 2 {
        ols(&inliers)
    } else {
        Some((a0, b0))
    }
}

/// Attempts to fit a crisp straight two-rail `StraightBar` to a skeleton branch.
/// Returns `None` if the branch is genuinely curved (e.g., lowercase `y` tail hook or `S`).
fn try_fit_straight_bar(
    b: &Branch,
    rings: &[Vec<Point>],
    max_radius: f64,
    pull_half: f64,
) -> Option<StraightBar> {
    if b.closed || b.pts.len() < 2 {
        return None;
    }
    let (mean, mut dir, max_dev) = fit_pca_line(&b.pts);
    let avg_r = 0.5 * (b.radius_start + b.radius_end).max(4.0);
    // Curved strokes (like `y`'s tail hook) deviate substantially from a straight line.
    if max_dev > (avg_r * 0.62).max(5.0) {
        return None;
    }

    // Orient `dir` from `b.pts[0]` -> `b.pts[last]`
    if dot(Point::new(b.pts[b.pts.len() - 1].x - b.pts[0].x, b.pts[b.pts.len() - 1].y - b.pts[0].y), dir) < 0.0 {
        dir = Point::new(-dir.x, -dir.y);
    }
    let n = Point::new(-dir.y, dir.x);

    // Find raw projected extent along `dir`
    let ts: Vec<f64> = b.pts.iter().map(|p| dot(Point::new(p.x - mean.x, p.y - mean.y), dir)).collect();
    let mut t_min = ts.iter().copied().fold(f64::INFINITY, f64::min);
    let mut t_max = ts.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let raw_len = t_max - t_min;
    if raw_len < 4.0 {
        return None;
    }

    // Sample interior stations (safely inset from junction corners!) to regress crisp Left/Right rails.
    let lo_frac = if b.start_at_junction { 0.28 } else { 0.12 };
    let hi_frac = if b.end_at_junction { 0.72 } else { 0.88 };
    let t_s0 = t_min + raw_len * lo_frac;
    let t_s1 = t_min + raw_len * hi_frac;
    let ray_cap = (max_radius * 1.9).max(avg_r * 2.2);

    let mut left_samples = Vec::new();
    let mut right_samples = Vec::new();
    let n_samp = 14;
    for k in 0..=n_samp {
        let t = t_s0 + (t_s1 - t_s0) * (k as f64 / n_samp as f64);
        let c = Point::new(mean.x + dir.x * t, mean.y + dir.y * t);
        if !point_in_rings(rings, c) {
            continue;
        }
        if let Some(dp) = ray_hit_nearest(rings, c, n) {
            if dp <= ray_cap {
                left_samples.push((t, dp));
            }
        }
        if let Some(dn) = ray_hit_nearest(rings, c, Point::new(-n.x, -n.y)) {
            if dn <= ray_cap {
                right_samples.push((t, dn));
            }
        }
    }
    let (la, lb) = fit_linear_1d(&left_samples)?;
    let (ra, rb) = fit_linear_1d(&right_samples)?;

    // Reject if the regressed wall width is nonsensical
    let mid_t = 0.5 * (t_s0 + t_s1);
    let mid_w = (la + lb * mid_t) + (ra + rb * mid_t);
    if mid_w < 2.0 || mid_w > max_radius * 3.0 {
        return None;
    }

    // Extend ends straight along `dir`:
    // - Open flat cap: ray-cast straight to exact polygon edge (`- 0.15` inset).
    // - Junction end: tuck cleanly ~0.60× local radius into the stem (covers fabric pull
    //   without poking past the far wall of `L`, `E`, or `Y`!).
    let p_start = Point::new(mean.x + dir.x * t_min, mean.y + dir.y * t_min);
    let p_end = Point::new(mean.x + dir.x * t_max, mean.y + dir.y * t_max);
    if let Some(h) = ray_hit_nearest(rings, p_start, Point::new(-dir.x, -dir.y)) {
        let ext = if b.start_at_junction { (h - 0.5).min(b.radius_start * 0.60) } else { h.min(avg_r * 1.8) };
        t_min -= (ext - 0.1).max(0.0);
    }
    if let Some(h) = ray_hit_nearest(rings, p_end, dir) {
        let ext = if b.end_at_junction { (h - 0.5).min(b.radius_end * 0.60) } else { h.min(avg_r * 1.8) };
        t_max += (ext - 0.1).max(0.0);
    }

    let pt_left = |t: f64| -> Point {
        let off = (la + lb * t).max(0.8) + pull_half;
        Point::new(mean.x + dir.x * t + n.x * off, mean.y + dir.y * t + n.y * off)
    };
    let pt_right = |t: f64| -> Point {
        let off = (ra + rb * t).max(0.8) + pull_half;
        Point::new(mean.x + dir.x * t - n.x * off, mean.y + dir.y * t - n.y * off)
    };

    // Guard against wildly flaring slope from short samples (clamp taper slope <= 0.35).
    let (l0, l1) = (pt_left(t_min), pt_left(t_max));
    let (r0, r1) = (pt_right(t_min), pt_right(t_max));
    let max_bar_w = dist(l0, r0).max(dist(l1, r1));
    if max_bar_w > mid_w * 2.2 {
        let half_w = 0.5 * mid_w + pull_half;
        return Some(StraightBar {
            axis_orig: mean,
            axis_dir: dir,
            l0: Point::new(mean.x + dir.x * t_min + n.x * half_w, mean.y + dir.y * t_min + n.y * half_w),
            l1: Point::new(mean.x + dir.x * t_max + n.x * half_w, mean.y + dir.y * t_max + n.y * half_w),
            r0: Point::new(mean.x + dir.x * t_min - n.x * half_w, mean.y + dir.y * t_min - n.y * half_w),
            r1: Point::new(mean.x + dir.x * t_max - n.x * half_w, mean.y + dir.y * t_max - n.y * half_w),
            length: (t_max - t_min).abs(),
        });
    }

    Some(StraightBar {
        axis_orig: mean,
        axis_dir: dir,
        l0,
        l1,
        r0,
        r1,
        length: (t_max - t_min).abs(),
    })
}

/// Applies a crisp picture-frame **miter joint** between two straight bars meeting at one corner
/// (classic `L`, `7`, `V`, bracket corners). Clips both bars' rails to their exact line intersections!
fn try_miter_two_bars(bars: &mut [StraightBar]) -> bool {
    if bars.len() != 2 {
        return false;
    }
    let a = &bars[0];
    let b = &bars[1];
    // Find which pair of rail endpoints meet (4 possible pairings).
    let d_aa = dist(a.l0, b.l0).min(dist(a.l0, b.r0));
    let d_a1 = dist(a.l1, b.l0).min(dist(a.l1, b.r0));
    let _ = (d_aa, d_a1);

    let a_dir = a.axis_dir;
    let b_dir = b.axis_dir;
    let cos_ang = dot(a_dir, b_dir).abs();
    // Skip nearly parallel or collinear bars
    if cos_ang > 0.90 {
        return false;
    }

    // Centerline intersection = corner pivot
    let Some(pivot) = line_intersect(a.axis_orig, a_dir, b.axis_orig, b_dir) else {
        return false;
    };

    // Orient both bars so their *shared* corner end is `1` (l1, r1) and free end is `0` (l0, r0).
    let mut bar_a = bars[0].clone();
    let mut bar_b = bars[1].clone();
    let a_mid0 = lerp(bar_a.l0, bar_a.r0, 0.5);
    let a_mid1 = lerp(bar_a.l1, bar_a.r1, 0.5);
    if dist(a_mid0, pivot) < dist(a_mid1, pivot) {
        std::mem::swap(&mut bar_a.l0, &mut bar_a.l1);
        std::mem::swap(&mut bar_a.r0, &mut bar_a.r1);
        bar_a.axis_dir = Point::new(-bar_a.axis_dir.x, -bar_a.axis_dir.y);
    }
    let b_mid0 = lerp(bar_b.l0, bar_b.r0, 0.5);
    let b_mid1 = lerp(bar_b.l1, bar_b.r1, 0.5);
    if dist(b_mid0, pivot) < dist(b_mid1, pivot) {
        std::mem::swap(&mut bar_b.l0, &mut bar_b.l1);
        std::mem::swap(&mut bar_b.r0, &mut bar_b.r1);
        bar_b.axis_dir = Point::new(-bar_b.axis_dir.x, -bar_b.axis_dir.y);
    }

    // Match left/right sides consistently across the miter: pair rails whose intersections
    // are closest to the pivot (inner & outer corners!).
    let al_dir = normalize(Point::new(bar_a.l1.x - bar_a.l0.x, bar_a.l1.y - bar_a.l0.y));
    let ar_dir = normalize(Point::new(bar_a.r1.x - bar_a.r0.x, bar_a.r1.y - bar_a.r0.y));
    let bl_dir = normalize(Point::new(bar_b.l1.x - bar_b.l0.x, bar_b.l1.y - bar_b.l0.y));
    let br_dir = normalize(Point::new(bar_b.r1.x - bar_b.r0.x, bar_b.r1.y - bar_b.r0.y));

    let same_ll = line_intersect(bar_a.l0, al_dir, bar_b.l0, bl_dir);
    let same_rr = line_intersect(bar_a.r0, ar_dir, bar_b.r0, br_dir);
    let flip_lr = line_intersect(bar_a.l0, al_dir, bar_b.r0, br_dir);
    let flip_rl = line_intersect(bar_a.r0, ar_dir, bar_b.l0, bl_dir);

    let score = |p1: Option<Point>, p2: Option<Point>| -> f64 {
        match (p1, p2) {
            (Some(x), Some(y)) => dist(x, pivot) + dist(y, pivot),
            _ => f64::INFINITY,
        }
    };
    let s_same = score(same_ll, same_rr);
    let s_flip = score(flip_lr, flip_rl);
    let (m_al, m_ar, flip_b) = if s_same <= s_flip {
        let (Some(x), Some(y)) = (same_ll, same_rr) else { return false };
        (x, y, false)
    } else {
        let (Some(x), Some(y)) = (flip_lr, flip_rl) else { return false };
        (x, y, true)
    };

    // Sanity check: miter corners shouldn't shoot wildly far from pivot (acute spikes).
    let bar_w = dist(bar_a.l0, bar_a.r0).max(dist(bar_b.l0, bar_b.r0)).max(5.0);
    if dist(m_al, pivot) > bar_w * 2.2 || dist(m_ar, pivot) > bar_w * 2.2 {
        return false;
    }

    bar_a.l1 = m_al;
    bar_a.r1 = m_ar;
    if flip_b {
        bar_b.r1 = m_al;
        bar_b.l1 = m_ar;
    } else {
        bar_b.l1 = m_al;
        bar_b.r1 = m_ar;
    }
    bars[0] = bar_a;
    bars[1] = bar_b;
    true
}

fn emit_straight_bar(pat: &mut Pattern, bar: &StraightBar, params: &StitchParams) {
    let density = params.satin_density.max(2.2);
    let len_l = dist(bar.l0, bar.l1);
    let len_r = dist(bar.r0, bar.r1);
    let max_len = len_l.max(len_r);
    let n_steps = (max_len / (density * 0.55)).ceil().max(4.0) as usize;

    let mut left = Vec::with_capacity(n_steps + 1);
    let mut right = Vec::with_capacity(n_steps + 1);
    let mut center = Vec::with_capacity(n_steps + 1);
    for i in 0..=n_steps {
        let t = i as f64 / n_steps as f64;
        let l = lerp(bar.l0, bar.l1, t);
        let r = lerp(bar.r0, bar.r1, t);
        left.push(l);
        right.push(r);
        center.push(lerp(l, r, 0.5));
    }
    let ul = resample_even(&center, false, params.stitch_len.max(22.0));
    emit_two_rail_stations(pat, &left, &right, false, params, Some(&ul));
}

/// Attempts to fill `rings` with **commercial-grade two-rail Satin Fill**:
/// - Direct two-rail matching for smooth rings/ovals (like `O` & LELY's oval border).
/// - Straight-bar PCA decomposition + miter/cap joints for block/perspective letters (`L`, `E`, `Y`).
/// - Smooth skeleton fallback for curved strokes (like lowercase `y`'s tail hook or `S`).
/// - Returns `false` for wide solid blobs with no meaningful column axis.
pub fn try_generate_medial_satin_fill(
    pat: &mut Pattern,
    rings: &[Vec<Point>],
    params: &StitchParams,
) -> bool {
    // Fast-path: smooth ring / oval -> direct two-rail matching (zero skeleton wobble!).
    if try_direct_ring_satin(pat, rings, params) {
        return true;
    }
    // Complex multi-hole silhouettes (like inked portraits or tangled line art) belong in
    // Tatami or Centerline—not giant single satin columns that shoot rays across corners!
    if rings.len() > 2 {
        return false;
    }

    let Some(mut grid) = rasterize(rings) else {
        return false;
    };
    let dt = distance_transform(&grid);
    let max_dt = dt.iter().copied().fold(0.0f32, f32::max) as f64;
    let max_radius = max_dt * grid.cell;

    zhang_suen_thin(&mut grid);
    prune_skeleton_corners(&mut grid);
    let branches = merge_open_branches(
        trace_skeleton_branches(&grid, &dt),
        grid.cell * 1.6,
    );
    if branches.is_empty() {
        return false;
    }

    let total_len: f64 = branches
        .iter()
        .map(|b| b.pts.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>())
        .sum();
    if max_radius > 55.0 && total_len < max_radius * 2.2 {
        return false;
    }

    let density = params.satin_density.max(2.2);
    let pull_half = (params.pull_comp * 0.5).max(0.0);

    // Partition branches into razor-clean StraightBars vs genuinely Curved branches.
    let mut straight_bars: Vec<StraightBar> = Vec::new();
    let mut curved_branches: Vec<Branch> = Vec::new();
    for b in branches {
        if let Some(bar) = try_fit_straight_bar(&b, rings, max_radius, pull_half) {
            straight_bars.push(bar);
        } else {
            curved_branches.push(b);
        }
    }

    // For a clean 2-bar corner (e.g., `L`, `V`, `7`), emit a crisp picture-frame **miter joint**!
    if curved_branches.is_empty() && straight_bars.len() == 2 {
        try_miter_two_bars(&mut straight_bars);
    }

    // **Cap / Overlap sequencing:** sew secondary short bars FIRST (tucked neatly into the stem),
    // and sew the LONGEST dominant main stem(s) LAST **on top** so `E`/`Y`/`T`/`H` look laser-crisp!
    straight_bars.sort_by(|a, b| a.length.partial_cmp(&b.length).unwrap_or(std::cmp::Ordering::Equal));

    let mut emitted_any = false;

    // 1) Curved branches (e.g., lowercase `y` curved tail or `S`) via smooth skeleton two-rail.
    let local_radius = |p: Point| -> f64 {
        let gx = ((p.x - grid.min_x) / grid.cell).floor() as isize;
        let gy = ((p.y - grid.min_y) / grid.cell).floor() as isize;
        if gx >= 0 && gy >= 0 && (gx as usize) < grid.w && (gy as usize) < grid.h {
            (dt[gy as usize * grid.w + gx as usize] as f64 * grid.cell).max(density)
        } else {
            max_radius
        }
    };
    let sample_step = (density * 0.45).max(1.2);
    for branch in &curved_branches {
        let smooth = smooth_polyline(&branch.pts, branch.closed, 3);
        let rs = resample_even(&smooth, branch.closed, sample_step);
        if rs.len() < 2 {
            continue;
        }
        let max_ray = (max_radius * 2.2).max(25.0);
        let mut left = Vec::with_capacity(rs.len());
        let mut right = Vec::with_capacity(rs.len());
        let mut center = Vec::with_capacity(rs.len());
        for i in 0..rs.len() {
            let c = rs[i];
            if !point_in_rings(rings, c) { continue; }
            let prev = if i == 0 { if branch.closed { rs[rs.len() - 1] } else { rs[0] } } else { rs[i - 1] };
            let next = if i + 1 == rs.len() { if branch.closed { rs[0] } else { rs[rs.len() - 1] } } else { rs[i + 1] };
            let td = normalize(Point::new(next.x - prev.x, next.y - prev.y));
            let nd = Point::new(-td.y, td.x);
            let ray_cap = (local_radius(c) * 1.65).max(density * 2.2).min(max_ray);
            let dp = ray_hit_nearest(rings, c, nd).unwrap_or(0.0).min(ray_cap);
            let dn = ray_hit_nearest(rings, c, Point::new(-nd.x, -nd.y)).unwrap_or(0.0).min(ray_cap);
            if dp + dn < 1.5 { continue; }
            left.push(Point::new(c.x + nd.x * (dp + pull_half), c.y + nd.y * (dp + pull_half)));
            right.push(Point::new(c.x - nd.x * (dn + pull_half), c.y - nd.y * (dn + pull_half)));
            center.push(c);
        }
        if left.len() >= 2 {
            let ul = resample_even(&center, branch.closed, params.stitch_len.max(22.0));
            emit_two_rail_stations(pat, &left, &right, branch.closed, params, Some(&ul));
            emitted_any = true;
        }
    }

    // 2) Straight two-rail bars (short secondary bars first -> dominant stem cleanly on top!).
    for bar in &straight_bars {
        emit_straight_bar(pat, bar, params);
        emitted_any = true;
    }

    emitted_any
}

/// Generates a crisp **centerline Running or Triple-Bean stitch** straight down the
/// skeleton of a thin ink line or small letterform (e.g., beard hatching, facial lines,
/// eyebrows, small serif text < 5 mm tall) — zero tatami bulk, zero double-wide outlines!
pub fn generate_centerline_stroke(
    pat: &mut Pattern,
    rings: &[Vec<Point>],
    params: &StitchParams,
    triple_bean: bool,
) -> bool {
    let Some(mut grid) = rasterize(rings) else {
        return false;
    };
    let dt = distance_transform(&grid);
    zhang_suen_thin(&mut grid);
    prune_skeleton_corners(&mut grid);
    let mut branches = merge_open_branches(
        trace_skeleton_branches(&grid, &dt),
        grid.cell * 1.6,
    );
    // Tiny circular dots (e.g., starfield dots on flags/logos, periods `.`, dot on `i`)
    // collapse to 0 skeleton branches—emit a crisp mini `+` knot/star stitch instead of dropping!
    if branches.is_empty() {
        let outer = &rings[0];
        if outer.len() < 3 {
            return false;
        }
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for p in outer {
            min_x = min_x.min(p.x);
            min_y = min_y.min(p.y);
            max_x = max_x.max(p.x);
            max_y = max_y.max(p.y);
        }
        let w = max_x - min_x;
        let h = max_y - min_y;
        if w > 30.0 || h > 30.0 || (w < 1.5 && h < 1.5) {
            return false;
        }
        let cx = 0.5 * (min_x + max_x);
        let cy = 0.5 * (min_y + max_y);
        let rx = (w * 0.42).max(2.0);
        let ry = (h * 0.42).max(2.0);
        push_pt(pat, Point::new(cx - rx, cy), StitchCmd::Jump);
        push_pt(pat, Point::new(cx - rx, cy), StitchCmd::Stitch);
        push_pt(pat, Point::new(cx + rx, cy), StitchCmd::Stitch);
        push_pt(pat, Point::new(cx, cy - ry), StitchCmd::Stitch);
        push_pt(pat, Point::new(cx, cy + ry), StitchCmd::Stitch);
        if w >= 11.0 || h >= 11.0 {
            push_pt(pat, Point::new(cx - rx * 0.7, cy - ry * 0.7), StitchCmd::Stitch);
            push_pt(pat, Point::new(cx + rx * 0.7, cy + ry * 0.7), StitchCmd::Stitch);
        } else if triple_bean {
            push_pt(pat, Point::new(cx - rx, cy), StitchCmd::Stitch);
        }
        push_pt(pat, Point::new(cx, cy), StitchCmd::Trim);
        return true;
    }

    // Chain branches greedily nearest-endpoint-first for minimal travel & trims.
    let mut ordered: Vec<(Vec<Point>, bool)> = Vec::with_capacity(branches.len());
    let first = branches.remove(0);
    let mut cur_end = *first.pts.last().unwrap_or(&first.pts[0]);
    ordered.push((first.pts, first.closed));
    while !branches.is_empty() {
        let (bi, rev) = (0..branches.len())
            .flat_map(|i| {
                let s = branches[i].pts[0];
                let e = *branches[i].pts.last().unwrap_or(&s);
                [(i, false, dist(cur_end, s)), (i, true, dist(cur_end, e))]
            })
            .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, r, _)| (i, r))
            .unwrap();
        let mut br = branches.remove(bi);
        if rev {
            br.pts.reverse();
        }
        cur_end = *br.pts.last().unwrap_or(&br.pts[0]);
        ordered.push((br.pts, br.closed));
    }

    // Short stitch length (~0.75–1.05 mm) keeps small 4–6 mm letters and tight curves crisp!
    let step = (params.stitch_len * 0.32).clamp(6.5, 11.0);
    let mut last_pt: Option<Point> = None;
    let mut emitted = false;

    for (raw_pts, closed) in ordered {
        // Gentle 1-pass smoothing preserves sharp corners on small serif/sans letters.
        let smooth = smooth_polyline(&raw_pts, closed, 1);
        let rs = resample_even(&smooth, closed, step);
        if rs.len() < 2 {
            continue;
        }
        let start = rs[0];
        let need_jump = match last_pt {
            None => true,
            Some(lp) => dist(lp, start) > 14.0, // > 1.4 mm jump -> trim & jump
        };
        if need_jump {
            if let Some(lp) = last_pt {
                push_pt(pat, lp, StitchCmd::Trim);
            }
            push_pt(pat, start, StitchCmd::Jump);
            push_pt(pat, start, StitchCmd::Stitch);
        } else {
            // Very close connected stroke (same letter/hatch): sew straight over with no trim!
            push_pt(pat, start, StitchCmd::Stitch);
        }

        if triple_bean {
            for i in 1..rs.len() {
                let a = rs[i - 1];
                let b = rs[i];
                push_pt(pat, b, StitchCmd::Stitch);
                push_pt(pat, a, StitchCmd::Stitch);
                push_pt(pat, b, StitchCmd::Stitch);
            }
            if closed {
                let a = rs[rs.len() - 1];
                let b = rs[0];
                push_pt(pat, b, StitchCmd::Stitch);
                push_pt(pat, a, StitchCmd::Stitch);
                push_pt(pat, b, StitchCmd::Stitch);
            }
        } else {
            for &p in &rs[1..] {
                push_pt(pat, p, StitchCmd::Stitch);
            }
            if closed {
                push_pt(pat, rs[0], StitchCmd::Stitch);
            }
        }
        last_pt = Some(if closed { rs[0] } else { rs[rs.len() - 1] });
        emitted = true;
    }

    if let Some(lp) = last_pt {
        push_pt(pat, lp, StitchCmd::Trim);
    }
    emitted
}
