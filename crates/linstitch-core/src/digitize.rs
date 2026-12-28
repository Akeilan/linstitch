//! Clean-room embroidery stitch generators (v0.2).
//!
//! All input geometry and output stitches use integer tenths of a millimeter (`0.1 mm`).
//! Includes tie-in / tie-off lock stitches, running, triple-bean, satin border/column,
//! rotated scanline tatami fill with holes + stagger + underlay + pull compensation,
//! appliqué sequencing (placement -> Stop -> tack-down -> Stop -> satin cover), and
//! basting box generation.

use crate::pattern::{Pattern, StitchCmd, Thread};

#[derive(Clone, Copy, Debug)]
pub struct Point {
    pub x: f64,
    pub y: f64,
}

impl Point {
    pub fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct StitchParams {
    /// Target stitch length along runs/tatami rows (0.1 mm, default 25 = 2.5 mm).
    pub stitch_len: f64,
    /// Row spacing for tatami fills (0.1 mm, default 4.0 = 0.4 mm).
    pub row_spacing: f64,
    /// Tatami fill angle in degrees (0 = horizontal).
    pub angle_deg: f64,
    /// Tatami row stagger fraction (0.25 or 0.33 prevents vertical groove lines).
    pub stagger: f64,
    /// Satin column width (0.1 mm, default 24 = 2.4 mm).
    pub satin_width: f64,
    /// Satin rung spacing (0.1 mm, default 4.0 = 0.4 mm).
    pub satin_density: f64,
    /// Extra widening along stitch direction to counter fabric pull (0.1 mm).
    pub pull_comp: f64,
    /// Add low-density perpendicular/center-run underlay beneath fill/satin.
    pub underlay: bool,
    /// Add 3-point tie-in and tie-off lock stitches on jumps/color starts/ends.
    pub lock_stitches: bool,
}

impl Default for StitchParams {
    fn default() -> Self {
        Self {
            stitch_len: 35.0,
            row_spacing: 3.6,
            angle_deg: 0.0,
            stagger: 0.33,
            satin_width: 24.0,
            satin_density: 4.2,
            pull_comp: 2.0,
            underlay: true,
            lock_stitches: true,
        }
    }
}

fn dist(a: Point, b: Point) -> f64 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt()
}

fn push_pt(pat: &mut Pattern, p: Point, cmd: StitchCmd) {
    pat.push(p.x.round() as i32, p.y.round() as i32, cmd);
}

/// Emits a non-binding tie-in / tie-off lock stitch spanning 0.8 mm strictly along
/// the stitch direction (3 distinct points: +0.8 mm, +0.4 mm, origin) so the needle
/// never stacks 5 drops inside 0.4 mm or pokes outside exact boundaries.
pub fn emit_lock(pat: &mut Pattern, p: Point, dir: Point) {
    let len = (dir.x * dir.x + dir.y * dir.y).sqrt();
    let (ux, uy) = if len > 1e-4 {
        (dir.x / len, dir.y / len)
    } else {
        (1.0, 0.0)
    };
    let q = Point::new(p.x + ux * 8.0, p.y + uy * 8.0);
    let r = Point::new(p.x + ux * 4.0, p.y + uy * 4.0);
    push_pt(pat, q, StitchCmd::Stitch);
    push_pt(pat, r, StitchCmd::Stitch);
    push_pt(pat, p, StitchCmd::Stitch);
}

/// Resamples an open or closed polyline into evenly spaced points (plus corners).
pub fn resample_polyline(pts: &[Point], closed: bool, step: f64) -> Vec<Point> {
    if pts.len() < 2 {
        return pts.to_vec();
    }
    let st = step.max(2.0);
    let mut out = Vec::with_capacity(pts.len() * 2);
    let seg_count = if closed { pts.len() } else { pts.len() - 1 };
    out.push(pts[0]);
    for i in 0..seg_count {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        let d = dist(a, b);
        if d < 0.1 {
            continue;
        }
        let n = (d / st).ceil() as usize;
        for k in 1..=n {
            let t = k as f64 / n as f64;
            out.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
        }
    }
    out
}

/// Generates a single-pass running stitch along `pts`.
pub fn generate_running(pat: &mut Pattern, pts: &[Point], closed: bool, params: &StitchParams) {
    let rs = resample_polyline(pts, closed, params.stitch_len);
    if rs.len() < 2 {
        return;
    }
    push_pt(pat, rs[0], StitchCmd::Jump);
    push_pt(pat, rs[0], StitchCmd::Stitch);
    if params.lock_stitches {
        emit_lock(pat, rs[0], Point::new(rs[1].x - rs[0].x, rs[1].y - rs[0].y));
    }
    for &p in &rs[1..] {
        push_pt(pat, p, StitchCmd::Stitch);
    }
    if params.lock_stitches {
        let last = rs[rs.len() - 1];
        let prev = rs[rs.len() - 2];
        emit_lock(pat, last, Point::new(prev.x - last.x, prev.y - last.y));
    }
    push_pt(pat, rs[rs.len() - 1], StitchCmd::Trim);
}

/// Generates a heavy triple-bean stitch (forward -> back -> forward per step).
pub fn generate_bean(pat: &mut Pattern, pts: &[Point], closed: bool, params: &StitchParams) {
    let rs = resample_polyline(pts, closed, params.stitch_len);
    if rs.len() < 2 {
        return;
    }
    push_pt(pat, rs[0], StitchCmd::Jump);
    push_pt(pat, rs[0], StitchCmd::Stitch);
    if params.lock_stitches {
        emit_lock(pat, rs[0], Point::new(rs[1].x - rs[0].x, rs[1].y - rs[0].y));
    }
    for i in 1..rs.len() {
        let a = rs[i - 1];
        let b = rs[i];
        push_pt(pat, b, StitchCmd::Stitch);
        push_pt(pat, a, StitchCmd::Stitch);
        push_pt(pat, b, StitchCmd::Stitch);
    }
    if params.lock_stitches {
        let last = rs[rs.len() - 1];
        let prev = rs[rs.len() - 2];
        emit_lock(pat, last, Point::new(prev.x - last.x, prev.y - last.y));
    }
    push_pt(pat, rs[rs.len() - 1], StitchCmd::Trim);
}

/// Generates a satin border/column centered along `pts` with smoothed normals,
/// pull compensation, and optional center-run underlay.
pub fn generate_satin(pat: &mut Pattern, pts: &[Point], closed: bool, params: &StitchParams) {
    let density = params.satin_density.max(2.0);
    let half_w = (params.satin_width * 0.5 + params.pull_comp * 0.5).max(3.0);
    let rs = resample_polyline(pts, closed, density);
    if rs.len() < 2 {
        return;
    }

    // Optional center-run underlay stabilizes fabric before zigzag pass.
    // For open curves, sew underlay from end -> start so the zigzag begins at rs[0]
    // with zero jump or stray return chord.
    if params.underlay {
        let ul = resample_polyline(pts, closed, params.stitch_len.max(22.0));
        if ul.len() >= 2 {
            if closed {
                push_pt(pat, ul[0], StitchCmd::Jump);
                push_pt(pat, ul[0], StitchCmd::Stitch);
                for &p in &ul[1..] {
                    push_pt(pat, p, StitchCmd::Stitch);
                }
            } else {
                let last = ul[ul.len() - 1];
                push_pt(pat, last, StitchCmd::Jump);
                push_pt(pat, last, StitchCmd::Stitch);
                for &p in ul.iter().rev().skip(1) {
                    push_pt(pat, p, StitchCmd::Stitch);
                }
            }
        }
    }

    let n = rs.len();
    let mut normals = Vec::with_capacity(n);
    for i in 0..n {
        let prev = if i == 0 {
            if closed && n > 2 { rs[n - 2] } else { rs[0] }
        } else {
            rs[i - 1]
        };
        let next = if i + 1 == n {
            if closed && n > 2 { rs[1] } else { rs[n - 1] }
        } else {
            rs[i + 1]
        };
        let tx = next.x - prev.x;
        let ty = next.y - prev.y;
        let l = (tx * tx + ty * ty).sqrt();
        if l > 1e-4 {
            normals.push(Point::new(-ty / l, tx / l));
        } else {
            normals.push(Point::new(0.0, 1.0));
        }
    }

    let first_p = Point::new(rs[0].x + normals[0].x * half_w, rs[0].y + normals[0].y * half_w);
    if !params.underlay {
        push_pt(pat, first_p, StitchCmd::Jump);
    }
    push_pt(pat, first_p, StitchCmd::Stitch);
    if params.lock_stitches {
        emit_lock(pat, first_p, Point::new(-normals[0].x, -normals[0].y));
    }

    let mut last_p = first_p;
    for i in 1..n {
        let side = if i % 2 == 0 { half_w } else { -half_w };
        let q = Point::new(rs[i].x + normals[i].x * side, rs[i].y + normals[i].y * side);
        push_pt(pat, q, StitchCmd::Stitch);
        last_p = q;
    }

    if params.lock_stitches {
        let ln = normals[n - 1];
        emit_lock(pat, last_p, Point::new(-ln.x, -ln.y));
    }
    push_pt(pat, last_p, StitchCmd::Trim);
}

fn rotate_pt(p: Point, cos_a: f64, sin_a: f64) -> Point {
    Point::new(p.x * cos_a - p.y * sin_a, p.x * sin_a + p.y * cos_a)
}

/// Checks whether a short step between adjacent scanline rows stays inside the
/// even-odd filled region (prevents travel stitches from cutting across narrow holes).
/// Short edge steps nudge inward past `pull_comp * 0.5`; longer horizontal hops test
/// the exact midpoint so narrow holes always trigger a jump+trim.
fn travel_stays_inside(rings: &[Vec<Point>], a: Point, b: Point, inward_dx: f64, rstep: f64) -> bool {
    let dx = if (a.x - b.x).abs() > rstep * 3.0 { 0.0 } else { inward_dx };
    let mid = Point::new((a.x + b.x) * 0.5 + dx, (a.y + b.y) * 0.5);
    let mut inside = false;
    for ring in rings {
        let n = ring.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let p0 = ring[i];
            let p1 = ring[(i + 1) % n];
            if (p0.y > mid.y) != (p1.y > mid.y) {
                let x_int = p0.x + (mid.y - p0.y) * (p1.x - p0.x) / (p1.y - p0.y);
                if mid.x < x_int {
                    inside = !inside;
                }
            }
        }
    }
    inside
}

/// Computes horizontal scanline fill spans `(x0, x1)` for a set of closed rings
/// using the even-odd rule (handles arbitrary concave polygons and holes).
fn scanline_spans(rings: &[Vec<Point>], y_scan: f64) -> Vec<(f64, f64)> {
    let mut xs = Vec::new();
    for ring in rings {
        if ring.len() < 3 {
            continue;
        }
        let n = ring.len();
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            let crosses = (a.y <= y_scan && b.y > y_scan) || (b.y <= y_scan && a.y > y_scan);
            if crosses {
                let t = (y_scan - a.y) / (b.y - a.y);
                xs.push(a.x + t * (b.x - a.x));
            }
        }
    }
    xs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    let mut spans = Vec::with_capacity(xs.len() / 2);
    let mut k = 0;
    while k + 1 < xs.len() {
        let x0 = xs[k];
        let x1 = xs[k + 1];
        if x1 - x0 >= 2.0 {
            spans.push((x0, x1));
        }
        k += 2;
    }
    spans
}

/// Divides a tatami run `(x0, x1)` into evenly distributed stitches strictly inside
/// `[min_len, max_len]` while preserving organic brick stagger on the first stitch
/// (eliminates short end stubs and vertical groove lines simultaneously).
fn distribute_tatami_span(xs: &mut Vec<f64>, x0: f64, x1: f64, slen: f64, stagger: f64, row_idx: usize) {
    let span_w = x1 - x0;
    if span_w <= 0.1 {
        return;
    }
    let min_len = (slen * 0.57).max(16.0);
    let max_cap = if slen > 38.0 { 55.0 } else { 45.0 }; // keep top-pass <= 4.5 mm; allow open underlay
    let max_len = (slen * 1.18).min(max_cap).max(min_len + 2.0);

    if span_w <= max_len {
        xs.push(x1);
        return;
    }

    let n_min = (span_w / max_len).ceil().max(2.0) as usize;
    let mut n = (span_w / slen).round().max(n_min as f64) as usize;
    while n > n_min && span_w / (n as f64) < min_len {
        n -= 1;
    }

    let step = span_w / n as f64;
    let phase = if stagger > 0.0 {
        ((row_idx as f64) * stagger).fract()
    } else {
        0.5
    };

    if n == 2 {
        let slack = (step - min_len).min(max_len - step).max(0.0);
        let d_first = step + (phase - 0.5) * 1.4 * slack;
        xs.push(x0 + d_first);
        xs.push(x1);
        return;
    }

    let rem_min = (n - 1) as f64 * min_len;
    let rem_max = (n - 1) as f64 * max_len;
    let d_lo = min_len.max(span_w - rem_max);
    let d_hi = max_len.min(span_w - rem_min).max(d_lo);
    let target_first = step + (phase - 0.5) * 0.85 * slen;
    let d_first = target_first.clamp(d_lo, d_hi);
    let rem = span_w - d_first;
    xs.push(x0 + d_first);
    for k in 1..=(n - 1) {
        let t = k as f64 / (n - 1) as f64;
        xs.push(x0 + d_first + rem * t);
    }
}

fn emit_tatami_pass(
    pat: &mut Pattern,
    rings_orig: &[Vec<Point>],
    angle_deg: f64,
    row_spacing: f64,
    stitch_len: f64,
    stagger: f64,
    pull_comp: f64,
    lock_stitches: bool,
    auto_split_max: Option<f64>,
) {
    let rad = angle_deg.to_radians();
    let (sin_neg, cos_neg) = (-rad).sin_cos();
    let (sin_pos, cos_pos) = rad.sin_cos();

    let rotated: Vec<Vec<Point>> = rings_orig
        .iter()
        .map(|r| r.iter().map(|&p| rotate_pt(p, cos_neg, sin_neg)).collect())
        .collect();

    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for r in &rotated {
        for p in r {
            if p.y < min_y { min_y = p.y; }
            if p.y > max_y { max_y = p.y; }
        }
    }
    if !min_y.is_finite() || !max_y.is_finite() || max_y - min_y < 2.0 {
        return;
    }

    let rstep = row_spacing.max(2.0);
    let slen = stitch_len.max(8.0);
    let jump_thresh = (rstep * 10.0).max(45.0);

    // Collect rows of spans
    let mut rows: Vec<(f64, Vec<(f64, f64)>)> = Vec::new();
    let mut y = min_y + 0.5;
    while y < max_y {
        let mut spans = scanline_spans(&rotated, y);
        if !spans.is_empty() {
            if pull_comp > 0.0 {
                for sp in &mut spans {
                    sp.0 -= pull_comp * 0.5;
                    sp.1 += pull_comp * 0.5;
                }
            }
            rows.push((y, spans));
        }
        y += rstep;
    }

    // Track visited spans so multi-island / hole regions sew continuously per branch.
    let mut used: Vec<Vec<bool>> = rows.iter().map(|(_, s)| vec![false; s.len()]).collect();
    let mut cur_rot: Option<Point> = None;
    let mut first_in_run = true;
    let mut last_world: Option<Point> = None;
    let mut last_dir = Point::new(1.0, 0.0);

    loop {
        // Find next unused span: prefer nearest on adjacent row without crossing holes.
        let mut pick: Option<(usize, usize, bool)> = None; // (row, span_idx, reverse)
        if let Some(cp) = cur_rot {
            let mut best_d = jump_thresh;
            for r in 0..rows.len() {
                let ry = rows[r].0;
                if (ry - cp.y).abs() > rstep * 1.6 || (ry - cp.y).abs() < 1e-3 {
                    continue;
                }
                for (si, &(x0, x1)) in rows[r].1.iter().enumerate() {
                    if used[r][si] {
                        continue;
                    }
                    let d0 = dist(cp, Point::new(x0, ry));
                    let d1 = dist(cp, Point::new(x1, ry));
                    let nudge = (pull_comp * 0.5).max(0.0) + 0.5;
                    if d0 < best_d && travel_stays_inside(&rotated, cp, Point::new(x0, ry), nudge, rstep) {
                        best_d = d0;
                        pick = Some((r, si, false));
                    }
                    if d1 < best_d && travel_stays_inside(&rotated, cp, Point::new(x1, ry), -nudge, rstep) {
                        best_d = d1;
                        pick = Some((r, si, true));
                    }
                }
            }
        }
        if pick.is_none() {
            // End previous continuous run with lock + trim
            if let Some(lw) = last_world.take() {
                if lock_stitches {
                    emit_lock(pat, lw, last_dir);
                }
                push_pt(pat, lw, StitchCmd::Trim);
            }
            cur_rot = None;
            first_in_run = true;
            'outer: for r in 0..rows.len() {
                for si in 0..rows[r].1.len() {
                    if !used[r][si] {
                        pick = Some((r, si, r % 2 == 1));
                        break 'outer;
                    }
                }
            }
        }

        let Some((r, si, rev)) = pick else {
            break;
        };
        used[r][si] = true;
        let ry = rows[r].0;
        let (x0, x1) = rows[r].1[si];

        // Build interior stitch X positions:
        // - Satin fill (`auto_split_max = Some(max_w)`): pure wall-to-wall endpoints, splitting
        //   only when a span exceeds `max_w` (e.g. 9.0 mm) to prevent snagging loops.
        // - Tatami fill (`auto_split_max = None`): measure the run and divide evenly into
        //   stitches strictly inside the healthy length range (no end stubs!).
        let mut xs = Vec::new();
        xs.push(x0);
        let span_w = x1 - x0;
        if let Some(max_w) = auto_split_max {
            if span_w > max_w {
                let segs = (span_w / max_w).ceil() as usize;
                let step = span_w / segs as f64;
                // Alternating tiny shift prevents a visible crease along the split line.
                let shift = if r % 2 == 0 { -0.14 * step } else { 0.14 * step };
                for k in 1..segs {
                    let gx = x0 + step * k as f64 + shift;
                    if gx > x0 + 3.0 && gx < x1 - 3.0 {
                        xs.push(gx);
                    }
                }
            }
            xs.push(x1);
        } else {
            distribute_tatami_span(&mut xs, x0, x1, slen, stagger, r);
        }
        if rev {
            xs.reverse();
        }

        let pts_world: Vec<Point> = xs
            .iter()
            .map(|&x| rotate_pt(Point::new(x, ry), cos_pos, sin_pos))
            .collect();
        if pts_world.len() < 2 {
            continue;
        }

        if first_in_run {
            push_pt(pat, pts_world[0], StitchCmd::Jump);
            push_pt(pat, pts_world[0], StitchCmd::Stitch);
            if lock_stitches {
                emit_lock(
                    pat,
                    pts_world[0],
                    Point::new(pts_world[1].x - pts_world[0].x, pts_world[1].y - pts_world[0].y),
                );
            }
            first_in_run = false;
        } else {
            push_pt(pat, pts_world[0], StitchCmd::Stitch);
        }

        for &pw in &pts_world[1..] {
            push_pt(pat, pw, StitchCmd::Stitch);
        }

        let end_r = Point::new(xs[xs.len() - 1], ry);
        cur_rot = Some(end_r);
        let n = pts_world.len();
        last_world = Some(pts_world[n - 1]);
        last_dir = Point::new(
            pts_world[n - 2].x - pts_world[n - 1].x,
            pts_world[n - 2].y - pts_world[n - 1].y,
        );
    }

    if let Some(lw) = last_world {
        if lock_stitches {
            emit_lock(pat, lw, last_dir);
        }
        push_pt(pat, lw, StitchCmd::Trim);
    }
}

/// Generates a tatami fill for an outer ring plus zero or more hole rings,
/// with optional perpendicular lattice underlay, brick stagger, pull comp, and lock stitches.
pub fn generate_tatami(
    pat: &mut Pattern,
    rings: &[Vec<Point>],
    params: &StitchParams,
) {
    if rings.is_empty() {
        return;
    }
    if params.underlay {
        emit_tatami_pass(
            pat,
            rings,
            params.angle_deg + 90.0,
            (params.row_spacing * 3.6).max(14.0),
            (params.stitch_len * 1.25).max(36.0),
            0.0,
            0.0,
            false,
            None,
        );
    }
    emit_tatami_pass(
        pat,
        rings,
        params.angle_deg,
        params.row_spacing,
        params.stitch_len,
        params.stagger,
        params.pull_comp,
        params.lock_stitches,
        None,
    );
}

/// Generates a glossy wall-to-wall satin fill for an outer ring plus optional hole rings.
///
/// For narrow, curved, and branching shapes (like letters `y`, `O`, `S`, `L`, rings, and
/// petals), traces the medial axis and casts **perpendicular shortest-span** satin stitches
/// with alternating **short stitches** on outside curves and corners so the outer arc stays
/// dense without crowding the inside. Falls back to auto-split scanline satin fill for wide
/// solid blobs with no column axis.
pub fn generate_satin_fill(
    pat: &mut Pattern,
    rings: &[Vec<Point>],
    params: &StitchParams,
) {
    if rings.is_empty() {
        return;
    }
    if crate::poly_satin::try_generate_poly_satin_fill(pat, rings, params) {
        return;
    }
    if crate::satin_col::try_generate_medial_satin_fill(pat, rings, params) {
        return;
    }
    let density = params.satin_density.max(2.0);
    if params.underlay {
        emit_tatami_pass(
            pat,
            rings,
            params.angle_deg + 90.0,
            (density * 4.5).max(18.0),
            (params.stitch_len * 1.4).max(32.0),
            0.0,
            0.0,
            false,
            None,
        );
    }
    emit_tatami_pass(
        pat,
        rings,
        params.angle_deg,
        density,
        params.stitch_len,
        0.0,
        params.pull_comp,
        params.lock_stitches,
        Some(90.0), // 9.0 mm auto-split threshold
    );
}

/// Generates a classic 3-step appliqué sequence for a closed contour:
/// Placement run -> Stop -> Tack-down run -> Stop -> Satin cover border.
pub fn generate_applique(
    pat: &mut Pattern,
    outer: &[Point],
    thread: Thread,
    params: &StitchParams,
) {
    if outer.len() < 3 {
        return;
    }
    let mut run_p = *params;
    run_p.lock_stitches = true;
    pat.add_thread(thread.clone());
    generate_running(pat, outer, true, &run_p);
    pat.push(outer[0].x.round() as i32, outer[0].y.round() as i32, StitchCmd::Stop);
    pat.push(outer[0].x.round() as i32, outer[0].y.round() as i32, StitchCmd::ColorChange);

    pat.add_thread(thread.clone());
    generate_running(pat, outer, true, &run_p);
    pat.push(outer[0].x.round() as i32, outer[0].y.round() as i32, StitchCmd::Stop);
    pat.push(outer[0].x.round() as i32, outer[0].y.round() as i32, StitchCmd::ColorChange);

    pat.add_thread(thread);
    generate_satin(pat, outer, true, params);
    pat.ensure_end();
}

/// Generates a quick running-stitch basting box around `pat`'s bounding box.
pub fn basting_box(margin: i32, stitch_len: f64, width: i32, height: i32, cx: i32, cy: i32) -> Pattern {
    let mut p = Pattern::new("Basting Box");
    p.add_thread(Thread::new(150, 150, 155, "Basting", "LinStitch", "BST"));
    let x0 = (cx - width / 2 - margin) as f64;
    let y0 = (cy - height / 2 - margin) as f64;
    let x1 = (cx + width / 2 + margin) as f64;
    let y1 = (cy + height / 2 + margin) as f64;
    let rect = [
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ];
    let params = StitchParams {
        stitch_len: stitch_len.max(30.0), // 3.0–6.0 mm easy-to-remove basting
        lock_stitches: true,
        ..Default::default()
    };
    generate_running(&mut p, &rect, true, &params);
    p.ensure_end();
    p
}
