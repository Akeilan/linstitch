//! Clean-room **structural polygon-cut Satin Fill** engine.
//!
//! For sharp-edged vector/lettering polygons (`L`, `E`, `Y`, `T`, `F`, `H`, `V`, arrows, …),
//! a raster morphological skeleton loses straight edges and creates noisy corners and
//! sideways bar glitches. Instead, this module works **directly on the exact polygon**:
//!
//! 1. Lightly simplifies staircase vertices (RDP) so straight edges become crisp single segments.
//! 2. Recursively splits the polygon at **concave (reflex) vertices** using the cleanest
//!    internal cut:
//!    - **Reflex-to-reflex collinear cuts** (e.g. extending `E`'s spine straight through its
//!      inner wall to cleanly slice off Top / Middle / Bottom bars!).
//!    - **Shortest edge-extension cuts** (orthogonal T/L joints) or **reflex-to-outer-corner
//!      miter cuts** (clean picture-frame diagonal seam on `L`, `V`, brackets!).
//! 3. Maps every resulting quad/strip to its **longest opposite edge pair** as two clean
//!    rails (parallel satin rungs, never sideways!), tucking internal seam ends slightly
//!    (`0.25–0.35 mm`) under the dominant stem for zero pull gaps and **exact** edge fill.
//! 4. Returns `false` for shapes with holes or smooth curves so the ring matcher / medial-axis
//!    fallback handles `O`, ovals, `S`, and lowercase `y` seamlessly.

use crate::digitize::{emit_lock, Point, StitchParams};
use crate::pattern::{Pattern, StitchCmd};

fn dist(a: Point, b: Point) -> f64 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt()
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

fn sub(a: Point, b: Point) -> Point {
    Point::new(a.x - b.x, a.y - b.y)
}

fn add(a: Point, b: Point) -> Point {
    Point::new(a.x + b.x, a.y + b.y)
}

fn mul(a: Point, s: f64) -> Point {
    Point::new(a.x * s, a.y * s)
}

fn cross(a: Point, b: Point) -> f64 {
    a.x * b.y - a.y * b.x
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

fn signed_area(pts: &[Point]) -> f64 {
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

fn poly_perim(pts: &[Point]) -> f64 {
    (0..pts.len()).map(|i| dist(pts[i], pts[(i + 1) % pts.len()])).sum()
}

fn point_in_poly(p: Point, poly: &[Point]) -> bool {
    let mut inside = false;
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        if (a.y > p.y) != (b.y > p.y) {
            let x_int = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
            if p.x < x_int {
                inside = !inside;
            }
        }
    }
    inside
}

fn perp_dist(p: Point, a: Point, b: Point) -> f64 {
    let ab = sub(b, a);
    let l2 = dot(ab, ab);
    if l2 < 1e-8 {
        return dist(p, a);
    }
    let t = (dot(sub(p, a), ab) / l2).clamp(0.0, 1.0);
    dist(p, add(a, mul(ab, t)))
}

fn rdp_open(pts: &[Point], eps: f64) -> Vec<Point> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut keep = vec![false; pts.len()];
    keep[0] = true;
    keep[pts.len() - 1] = true;
    let mut stack = vec![(0usize, pts.len() - 1)];
    while let Some((lo, hi)) = stack.pop() {
        if hi <= lo + 1 {
            continue;
        }
        let mut best_d = -1.0;
        let mut best_i = lo;
        for i in (lo + 1)..hi {
            let d = perp_dist(pts[i], pts[lo], pts[hi]);
            if d > best_d {
                best_d = d;
                best_i = i;
            }
        }
        if best_d > eps {
            keep[best_i] = true;
            stack.push((lo, best_i));
            stack.push((best_i, hi));
        }
    }
    pts.iter().enumerate().filter_map(|(i, &p)| keep[i].then_some(p)).collect()
}

fn simplify_closed(pts: &[Point], eps: f64) -> Vec<Point> {
    if pts.len() < 4 {
        return pts.to_vec();
    }
    let p0 = pts[0];
    let far = (1..pts.len())
        .max_by(|&i, &j| dist(pts[i], p0).partial_cmp(&dist(pts[j], p0)).unwrap_or(std::cmp::Ordering::Equal))
        .unwrap_or(1);
    let a = rdp_open(&pts[..=far], eps);
    let mut tail = pts[far..].to_vec();
    tail.push(pts[0]);
    let b = rdp_open(&tail, eps);
    let mut out = a[..a.len() - 1].to_vec();
    out.extend_from_slice(&b[..b.len() - 1]);
    // Collapse near-duplicate adjacent vertices
    let mut clean: Vec<Point> = Vec::with_capacity(out.len());
    for p in out {
        if clean.last().map(|&q| dist(p, q) > 0.6).unwrap_or(true) {
            clean.push(p);
        }
    }
    if clean.len() >= 3 && dist(clean[0], *clean.last().unwrap()) <= 0.6 {
        clean.pop();
    }
    clean
}

/// Checks if vertex `i` in a **positive-area** (CCW in standard Y-up; CW in screen Y-down)
/// polygon is strictly concave (reflex).
fn is_reflex(poly: &[Point], i: usize) -> bool {
    let n = poly.len();
    let prev = poly[(i + n - 1) % n];
    let cur = poly[i];
    let next = poly[(i + 1) % n];
    // For positive signed_area (shoelace > 0), interior is on the LEFT of each directed edge,
    // so a negative cross product `(cur - prev) x (next - cur) < 0` means a reflex corner.
    cross(sub(cur, prev), sub(next, cur)) < -1e-3
}

/// Interior turn sharpness: returns `true` if `i` is a genuine reflex corner (not tiny noise).
fn reflex_severity(poly: &[Point], i: usize) -> f64 {
    let n = poly.len();
    let prev = poly[(i + n - 1) % n];
    let cur = poly[i];
    let next = poly[(i + 1) % n];
    let v1 = normalize(sub(cur, prev));
    let v2 = normalize(sub(next, cur));
    let cr = cross(v1, v2);
    if cr >= -0.22 {
        return 0.0; // less than ~13° bend — ignore minor tracing wobble
    }
    -cr
}

fn seg_intersect_strict(a: Point, b: Point, c: Point, d: Point) -> bool {
    let r = sub(b, a);
    let s = sub(d, c);
    let den = cross(r, s);
    if den.abs() < 1e-7 {
        return false;
    }
    let ac = sub(c, a);
    let t = cross(ac, s) / den;
    let u = cross(ac, r) / den;
    (1e-4..=1.0 - 1e-4).contains(&t) && (1e-4..=1.0 - 1e-4).contains(&u)
}

/// Returns `true` if the open segment `(p, q)` lies strictly inside `poly` with no crossings.
fn is_valid_internal_cut(poly: &[Point], p: Point, q: Point, skip_edges: &[usize]) -> bool {
    let len = dist(p, q);
    if len < 2.0 {
        return false;
    }
    // Sample multiple points along the cut to guarantee it stays strictly inside `poly`.
    for &t in &[0.15, 0.35, 0.5, 0.65, 0.85] {
        if !point_in_poly(lerp(p, q, t), poly) {
            return false;
        }
    }
    let n = poly.len();
    for ei in 0..n {
        if skip_edges.contains(&ei) {
            continue;
        }
        let a = poly[ei];
        let b = poly[(ei + 1) % n];
        if seg_intersect_strict(p, q, a, b) {
            return false;
        }
    }
    true
}

/// Casts a ray from `origin` along unit `dir` against edges of `poly`, returning the
/// nearest hit `(t, edge_idx, hit_point)`.
fn ray_hit_poly(poly: &[Point], origin: Point, dir: Point, skip_edges: &[usize]) -> Option<(f64, usize, Point)> {
    let n = poly.len();
    let mut best: Option<(f64, usize, Point)> = None;
    for ei in 0..n {
        if skip_edges.contains(&ei) {
            continue;
        }
        let a = poly[ei];
        let b = poly[(ei + 1) % n];
        let s = sub(b, a);
        let den = cross(dir, s);
        if den.abs() < 1e-7 {
            continue;
        }
        let ao = sub(a, origin);
        let t = cross(ao, s) / den;
        let u = cross(ao, dir) / den;
        if t > 0.5 && (-1e-5..=1.0 + 1e-5).contains(&u) {
            let hp = add(origin, mul(dir, t));
            match best {
                None => best = Some((t, ei, hp)),
                Some((bt, _, _)) if t < bt => best = Some((t, ei, hp)),
                _ => {}
            }
        }
    }
    best
}

/// Inserts a point on `edge_idx` (or reuses an endpoint if close) and splits `poly` into 2 sub-polygons.
#[derive(Clone)]
struct CutCandidate {
    from_v: usize,
    to_edge: usize,
    to_v: Option<usize>,
    to_pt: Point,
    score: f64,
}

fn split_polygon(poly: &[Point], cut: &CutCandidate) -> Option<(Vec<Point>, Vec<Point>)> {
    let n = poly.len();
    if n < 4 {
        return None;
    }
    let from = cut.from_v;
    let mut p_work = poly.to_vec();
    let to_idx = if let Some(v) = cut.to_v {
        v
    } else {
        // Insert cut.to_pt right after cut.to_edge
        let ins = cut.to_edge + 1;
        p_work.insert(ins, cut.to_pt);
        ins
    };
    let from_adj = if cut.to_v.is_none() && from > cut.to_edge { from + 1 } else { from };
    let m = p_work.len();
    if from_adj == to_idx || (from_adj + 1) % m == to_idx || (to_idx + 1) % m == from_adj {
        return None;
    }

    let mut sub1 = Vec::new();
    let mut i = from_adj;
    loop {
        sub1.push(p_work[i]);
        if i == to_idx { break; }
        i = (i + 1) % m;
    }
    let mut sub2 = Vec::new();
    let mut j = to_idx;
    loop {
        sub2.push(p_work[j]);
        if j == from_adj { break; }
        j = (j + 1) % m;
    }
    if sub1.len() < 3 || sub2.len() < 3 {
        return None;
    }
    if signed_area(&sub1) < 0.0 { sub1.reverse(); }
    if signed_area(&sub2) < 0.0 { sub2.reverse(); }
    Some((sub1, sub2))
}

/// Counts edges touched by a single vertex `v` (used to skip adjacent edges in ray checks).
fn adj_edges(n: usize, v: usize) -> [usize; 2] {
    [(v + n - 1) % n, v]
}

#[derive(Clone, Debug)]
struct SubBar {
    poly: Vec<Point>,
    /// Which edges of `poly` are **internal cut seams** (tuck slightly inside for zero pull gap!).
    internal_edges: Vec<bool>,
}

/// Recursively decomposes a simple positive-area polygon using **pure bisector-miter
/// segmentation** at every concave (reflex) vertex:
/// - Shoots the interior angle bisector from each reflex corner to the opposite wall.
/// - Snaps hits near existing outer corners (clean picture-frame miter on `L`, `E` top/bottom!).
/// - Prefers reflex-to-reflex cuts when the bisector nearly aligns with another reflex corner.
/// - Falls back to shortest edge extension only if the bisector ray fails.
fn decompose_at_reflex(poly: &[Point], internal_in: &[bool], depth: usize, out: &mut Vec<SubBar>) {
    let n = poly.len();
    if n < 4 || depth > 16 {
        out.push(SubBar { poly: poly.to_vec(), internal_edges: internal_in.to_vec() });
        return;
    }
    let reflex: Vec<usize> = (0..n).filter(|&i| reflex_severity(poly, i) > 0.0).collect();
    if reflex.is_empty() {
        out.push(SubBar { poly: poly.to_vec(), internal_edges: internal_in.to_vec() });
        return;
    }

    let perim = poly_perim(poly).max(1.0);
    let mut best: Option<CutCandidate> = None;
    let mut consider = |cand: CutCandidate| {
        if best.as_ref().map(|b| cand.score < b.score).unwrap_or(true) {
            best = Some(cand);
        }
    };

    // Collect **pure bisector hits** for all reflex vertices first so two consecutive
    // reflex corners aiming near the same wall point (like `E`'s middle chevron!) snap
    // cleanly to ONE shared vertex instead of creating a tiny sliver wedge!
    let mut bis_hits: Vec<(usize, f64, usize, Option<usize>, Point)> = Vec::new();
    for &rv in &reflex {
        let p = poly[rv];
        let prev_v = poly[(rv + n - 1) % n];
        let next_v = poly[(rv + 1) % n];
        let skip = adj_edges(n, rv);
        let d_in = normalize(sub(p, prev_v));
        let d_out = normalize(sub(p, next_v));
        let bis = normalize(add(d_in, d_out));
        if dot(bis, bis) < 0.1 {
            continue;
        }
        if let Some((t, ei, hp)) = ray_hit_poly(poly, p, bis, &skip) {
            let ea = poly[ei];
            let eb = poly[(ei + 1) % n];
            let snap_v = if dist(hp, ea) < 7.0 {
                Some(ei)
            } else if dist(hp, eb) < 7.0 {
                Some((ei + 1) % n)
            } else {
                None
            };
            let target_pt = snap_v.map(|v| poly[v]).unwrap_or(hp);
            if is_valid_internal_cut(poly, p, target_pt, &skip) {
                bis_hits.push((rv, t, ei, snap_v, target_pt));
            }
        }
    }

    // Snap pairs of bisector hits landing on the same outer edge within 14 units (1.4 mm)
    // to their exact midpoint (creates the crisp shared point on `E`'s left spine!).
    for i in 0..bis_hits.len() {
        if bis_hits[i].3.is_some() {
            continue;
        }
        for j in (i + 1)..bis_hits.len() {
            if bis_hits[j].3.is_some() || bis_hits[i].2 != bis_hits[j].2 {
                continue;
            }
            if dist(bis_hits[i].4, bis_hits[j].4) <= 16.0 {
                let mid = lerp(bis_hits[i].4, bis_hits[j].4, 0.5);
                if is_valid_internal_cut(poly, poly[bis_hits[i].0], mid, &adj_edges(n, bis_hits[i].0))
                    && is_valid_internal_cut(poly, poly[bis_hits[j].0], mid, &adj_edges(n, bis_hits[j].0))
                {
                    bis_hits[i].4 = mid;
                    bis_hits[j].4 = mid;
                }
            }
        }
    }

    for (rv, t, ei, snap_v, target_pt) in bis_hits {
        let mut sc = t / perim;
        // Prefer shortest clean bisectors, with a slight bonus for hitting a real corner vertex.
        if let Some(sv) = snap_v {
            sc *= if is_reflex(poly, sv) { 0.70 } else { 0.85 };
        }
        consider(CutCandidate { from_v: rv, to_edge: ei, to_v: snap_v, to_pt: target_pt, score: sc });
    }
    drop(consider);

    // Safety fallback: if no bisector ray was valid, try edge extensions.
    if best.is_none() {
        for &rv in &reflex {
            let p = poly[rv];
            let prev_v = poly[(rv + n - 1) % n];
            let next_v = poly[(rv + 1) % n];
            let skip = adj_edges(n, rv);
            for &dir in &[normalize(sub(p, prev_v)), normalize(sub(p, next_v))] {
                if let Some((t, ei, hp)) = ray_hit_poly(poly, p, dir, &skip) {
                    let ea = poly[ei];
                    let eb = poly[(ei + 1) % n];
                    let snap_v = if dist(hp, ea) < 5.0 {
                        Some(ei)
                    } else if dist(hp, eb) < 5.0 {
                        Some((ei + 1) % n)
                    } else {
                        None
                    };
                    let target_pt = snap_v.map(|v| poly[v]).unwrap_or(hp);
                    if is_valid_internal_cut(poly, p, target_pt, &skip) {
                        let cand = CutCandidate { from_v: rv, to_edge: ei, to_v: snap_v, to_pt: target_pt, score: t / perim };
                        if best.as_ref().map(|b| cand.score < b.score).unwrap_or(true) {
                            best = Some(cand);
                        }
                    }
                }
            }
        }
    }

    let Some(cut) = best else {
        out.push(SubBar { poly: poly.to_vec(), internal_edges: internal_in.to_vec() });
        return;
    };
    let Some((sub1, sub2)) = split_polygon(poly, &cut) else {
        out.push(SubBar { poly: poly.to_vec(), internal_edges: internal_in.to_vec() });
        return;
    };

    // Mark the newly created seam edge on both halves as `internal`.
    let mark_seam = |sub_p: &[Point], p_a: Point, p_b: Point| -> Vec<bool> {
        let mut flags = vec![false; sub_p.len()];
        for i in 0..sub_p.len() {
            let ea = sub_p[i];
            let eb = sub_p[(i + 1) % sub_p.len()];
            let is_new = (dist(ea, p_a) < 0.8 && dist(eb, p_b) < 0.8)
                || (dist(ea, p_b) < 0.8 && dist(eb, p_a) < 0.8);
            if is_new {
                flags[i] = true;
            } else {
                let mid = lerp(ea, eb, 0.5);
                for k in 0..poly.len() {
                    if internal_in.get(k).copied().unwrap_or(false)
                        && perp_dist(mid, poly[k], poly[(k + 1) % poly.len()]) < 0.8
                    {
                        flags[i] = true;
                        break;
                    }
                }
            }
        }
        flags
    };

    let f1 = mark_seam(&sub1, poly[cut.from_v], cut.to_pt);
    let f2 = mark_seam(&sub2, poly[cut.from_v], cut.to_pt);
    decompose_at_reflex(&sub1, &f1, depth + 1, out);
    decompose_at_reflex(&sub2, &f2, depth + 1, out);
}

/// Checks if a single convex/near-convex polygon `bar` looks like a clean 2-rail strip,
/// finds its **dominant rail pair** (longest opposite sides!), and returns `(rail_l, rail_r)`
/// chains ordered start -> end so satin stitches run **strictly perpendicular / parallel**
/// across the bar!
fn extract_bar_rails(
    bar: &SubBar,
    pull_half: f64,
    seam_overlap: f64,
) -> Option<(Vec<Point>, Vec<Point>, Point, Point)> {
    let poly = &bar.poly;
    let n = poly.len();
    if n < 3 {
        return None;
    }

    // Choose the bar's **dominant stroke direction `u`** strictly from its **OUTER boundary
    // edges** (ignoring diagonal internal red miter seams so the stitch direction always runs
    // perpendicular to the letter's real outer walls—matching the user's blue-arrow rule!).
    let (mut s_cos2, mut s_sin2, mut sum_l2) = (0.0, 0.0, 0.0);
    for i in 0..n {
        if bar.internal_edges.get(i).copied().unwrap_or(false) {
            continue;
        }
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let dx = b.x - a.x;
        let dy = b.y - a.y;
        let l2 = dx * dx + dy * dy;
        let ang = dy.atan2(dx);
        s_cos2 += l2 * (2.0 * ang).cos();
        s_sin2 += l2 * (2.0 * ang).sin();
        sum_l2 += l2;
    }
    if sum_l2 < 1e-4 {
        // Fallback if all edges are internal (rare interior wedge)
        for i in 0..n {
            let a = poly[i];
            let b = poly[(i + 1) % n];
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let l2 = dx * dx + dy * dy;
            let ang = dy.atan2(dx);
            s_cos2 += l2 * (2.0 * ang).cos();
            s_sin2 += l2 * (2.0 * ang).sin();
        }
    }
    let axis_ang = 0.5 * s_sin2.atan2(s_cos2);
    let u = Point::new(axis_ang.cos(), axis_ang.sin());
    let v = Point::new(-u.y, u.x);

    // Project all vertices onto `(u, v)`.
    let proj: Vec<(f64, f64)> = poly.iter().map(|&p| (dot(p, u), dot(p, v))).collect();
    let u_min = proj.iter().map(|q| q.0).fold(f64::INFINITY, f64::min);
    let u_max = proj.iter().map(|q| q.0).fold(f64::NEG_INFINITY, f64::max);
    let v_min = proj.iter().map(|q| q.1).fold(f64::INFINITY, f64::min);
    let v_max = proj.iter().map(|q| q.1).fold(f64::NEG_INFINITY, f64::max);
    let span_u = u_max - u_min;
    let span_v = v_max - v_min;
    if span_u < 2.0 || span_v < 2.0 {
        return None;
    }

    // Check whether either **end cap** of this bar is an internal seam so we tuck ONLY
    // internal seams slightly under the neighbor (`+seam_overlap`), keeping outer edges exact!
    let mut start_internal = false;
    let mut end_internal = false;
    for i in 0..n {
        if !bar.internal_edges.get(i).copied().unwrap_or(false) {
            continue;
        }
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let seam_dir = normalize(sub(b, a));
        // Only tuck internal seams that are roughly perpendicular to the bar (T/E/Y cap joints);
        // never extend diagonal miter seams past the corner!
        if dot(seam_dir, u).abs() > 0.40 {
            continue;
        }
        let eu_mid = 0.5 * (proj[i].0 + proj[(i + 1) % n].0);
        if (eu_mid - u_min).abs() < span_u * 0.25 {
            start_internal = true;
        }
        if (eu_mid - u_max).abs() < span_u * 0.25 {
            end_internal = true;
        }
    }

    let u0 = u_min - if start_internal { seam_overlap } else { 0.0 };
    let u1 = u_max + if end_internal { seam_overlap } else { 0.0 };

    // Intersect perpendicular cross-scanline at `t` along `u` with `poly` to get exact
    // `(low_v, high_v)` rail hits—handles trapezoids, mitered 45° corners, AND tapered bars!
    let n_stations = ((u1 - u0) / 1.8).ceil().max(4.0) as usize;
    let mut left_pts = Vec::with_capacity(n_stations + 1);
    let mut right_pts = Vec::with_capacity(n_stations + 1);

    for k in 0..=n_stations {
        let mut tu = u0 + (u1 - u0) * (k as f64 / n_stations as f64);
        // Clamp internal seam extension cleanly to the actual polygon end slice for ray hits
        let tu_q = tu.clamp(u_min + 0.08, u_max - 0.08);
        let mut vs = Vec::new();
        for i in 0..n {
            let (ua, va) = proj[i];
            let (ub, vb) = proj[(i + 1) % n];
            if (ua <= tu_q && ub > tu_q) || (ub <= tu_q && ua > tu_q) {
                let s = (tu_q - ua) / (ub - ua);
                vs.push(va + s * (vb - va));
            }
        }
        if vs.len() < 2 {
            continue;
        }
        vs.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        let vmin = vs[0];
        let vmax = vs[vs.len() - 1];
        if vmax - vmin < 0.8 {
            continue;
        }
        // Needle-safe chevron tip handling: prevent collapsing multiple stitches onto a
        // razor-sharp single needle hole (< 0.55 mm wide) by fanning slightly.
        let mut lo_v = vmin - pull_half;
        let mut hi_v = vmax + pull_half;
        let is_internal_tip = (tu <= u_min + 0.8 && start_internal) || (tu >= u_max - 0.8 && end_internal);
        if is_internal_tip && (hi_v - lo_v) < 5.5 {
            let mid_v = 0.5 * (lo_v + hi_v);
            lo_v = mid_v - 2.75;
            hi_v = mid_v + 2.75;
        }
        if k == 0 && start_internal {
            tu = u0;
        } else if k == n_stations && end_internal {
            tu = u1;
        }
        let lo = add(mul(u, tu), mul(v, lo_v));
        let hi = add(mul(u, tu), mul(v, hi_v));
        left_pts.push(lo);
        right_pts.push(hi);
    }

    if left_pts.len() < 2 {
        return None;
    }
    Some((left_pts, right_pts, u, v))
}

fn cumulative_arc_len(pts: &[Point]) -> Vec<f64> {
    let mut cum = Vec::with_capacity(pts.len());
    cum.push(0.0);
    for i in 1..pts.len() {
        cum.push(cum[i - 1] + dist(pts[i - 1], pts[i]));
    }
    cum
}

fn sample_arc(pts: &[Point], cum: &[f64], s: f64) -> Point {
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
    lerp(pts[lo], pts[hi], ((st - cum[lo]) / seg).clamp(0.0, 1.0))
}

fn emit_rail_pair(
    pat: &mut Pattern,
    left: &[Point],
    right: &[Point],
    params: &StitchParams,
) {
    let n = left.len().min(right.len());
    if n < 2 {
        return;
    }
    let density = params.satin_density.max(2.2); // exact pass-to-pass zigzag spacing (0.1 mm)
    let max_split = 90.0; // 9.0 mm auto-split for snag safety

    let cum_l = cumulative_arc_len(&left[..n]);
    let cum_r = cumulative_arc_len(&right[..n]);
    let len_l = *cum_l.last().unwrap_or(&0.0);
    let len_r = *cum_r.last().unwrap_or(&0.0);
    let max_len = len_l.max(len_r);
    if max_len < 1.0 {
        return;
    }

    // **True continuous zigzag satin** (`L(0) -> R(d/2) -> L(d) -> R(3d/2) -> ...`):
    // Industry-standard `satin_density = 0.40 mm` is the **same-rail pitch** (distance
    // between consecutive holes on the *same* side, matching flat `40 wt` thread width),
    // so each diagonal half-pass advances `density * 0.5` (`0.20 mm`)—giving 100% opaque,
    // silky coverage with zero sawtooth gaps and zero square-wave edge side-steps!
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

    let min_same_side_step = density * 0.55; // only tuck short when inner rail truly compresses (< 0.22 mm)
    let mut last_full_sl = 0.0f64;
    let mut last_full_sr = 0.0f64;
    let mut short_seq = 0usize;
    let mut prev_pt = sample_arc(&left[..n], &cum_l, 0.0);
    cover.push(prev_pt);

    for k in 1..=n_passes {
        let t = k as f64 / n_passes as f64;
        let sl = t * len_l;
        let sr = t * len_r;
        let pl = sample_arc(&left[..n], &cum_l, sl);
        let pr = sample_arc(&right[..n], &cum_r, sr);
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

    // Center-run underlay runs end -> start so cover begins seamlessly at cover[0] with zero jump.
    let mut did_ul = false;
    if params.underlay {
        let mut center = Vec::with_capacity(n);
        for i in 0..n {
            center.push(lerp(left[i], right[i], 0.5));
        }
        if center.len() >= 2 {
            let ul_step = params.stitch_len.max(22.0);
            let mut ul = vec![center[center.len() - 1]];
            let mut acc = 0.0;
            for k in (0..center.len() - 1).rev() {
                acc += dist(center[k + 1], center[k]);
                if acc >= ul_step || k == 0 {
                    ul.push(center[k]);
                    acc = 0.0;
                }
            }
            if ul.len() >= 2 {
                push_pt(pat, ul[0], StitchCmd::Jump);
                push_pt(pat, ul[0], StitchCmd::Stitch);
                for &p in &ul[1..] {
                    push_pt(pat, p, StitchCmd::Stitch);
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
        emit_lock(pat, cover[0], sub(cover[1], cover[0]));
    }
    for &p in &cover[1..] {
        push_pt(pat, p, StitchCmd::Stitch);
    }
    let last = cover[cover.len() - 1];
    let prev = cover[cover.len() - 2];
    if params.lock_stitches {
        emit_lock(pat, last, sub(prev, last));
    }
    push_pt(pat, last, StitchCmd::Trim);
}

/// Attempts structural **concave-cut polygon decomposition** into crisp two-rail satin bars.
/// Best suited for simple block/perspective/serif letters (`L`, `E`, `Y`, `T`, `H`, `F`, `V`, …).
///
/// Returns `false` if the shape has holes, is a smooth curve/disc, or fails sanity checks so
/// the caller can fall back to the direct ring matcher or medial-axis satin engine.
pub fn try_generate_poly_satin_fill(
    pat: &mut Pattern,
    rings: &[Vec<Point>],
    params: &StitchParams,
) -> bool {
    if rings.len() != 1 || rings[0].len() < 4 {
        return false;
    }
    let mut poly = rings[0].clone();
    if signed_area(&poly) < 0.0 {
        poly.reverse();
    }
    let area = signed_area(&poly);
    let perim = poly_perim(&poly);
    if area < 20.0 || perim < 15.0 {
        return false;
    }
    // Check if the polygon is compact/circular (like a solid disc or fat square): let scanline
    // satin fill handle it rather than slicing a circle into arbitrary wedges!
    let isoperimetric = 4.0 * std::f64::consts::PI * area / (perim * perim);
    // Simplify 1-px raster staircases cleanly so `L`~6, `E`~12, `Y`~9 vertices!
    let simplified = simplify_closed(&poly, (perim * 0.015).clamp(6.0, 10.5));
    if simplified.len() < 4 || simplified.len() > 36 {
        return false;
    }
    let mut clean = simplified;
    if signed_area(&clean) < 0.0 {
        clean.reverse();
    }
    // Remove tiny edge spikes/bumps left by diagonal pixel corners (length < 8 units = 0.8 mm
    // whose turn angle is nearly flat) before checking reflex count.
    let reflex_count = (0..clean.len()).filter(|&i| reflex_severity(&clean, i) > 0.0).count();
    if reflex_count == 0 && isoperimetric > 0.62 {
        return false;
    }
    if reflex_count > 10 {
        return false;
    }

    // Note: if `reflex_count == 0`, skip miter/extension and directly emit the quad!
    let mut bars: Vec<SubBar> = Vec::new();
    let init_flags = vec![false; clean.len()];
    decompose_at_reflex(&clean, &init_flags, 0, &mut bars);
    if bars.is_empty() || bars.len() > 12 {
        return false;
    }

    let pull_half = (params.pull_comp * 0.5).max(0.0);
    let seam_overlap = 2.2; // 0.22 mm miter registration overlap across internal seams

    let mut extracted = Vec::new();
    for b in &bars {
        let b_area = signed_area(&b.poly).abs();
        if b_area < 8.0 {
            continue;
        }
        if let Some((l, r, _u, _v)) = extract_bar_rails(b, pull_half, seam_overlap) {
            extracted.push((b_area, l, r));
        }
    }
    if extracted.is_empty() {
        return false;
    }

    // Sequence adjacent bars top-to-bottom / nearest-neighbor so the machine flows smoothly
    // around `E` and `L` instead of hopping back and forth!
    let mut order: Vec<(Vec<Point>, Vec<Point>)> = Vec::with_capacity(extracted.len());
    let mut remaining: Vec<(f64, Vec<Point>, Vec<Point>)> = extracted;
    // Start with the smallest/top-left-most segment
    remaining.sort_by(|a, b| {
        let cy_a = a.1[0].y;
        let cy_b = b.1[0].y;
        cy_a.partial_cmp(&cy_b).unwrap_or(std::cmp::Ordering::Equal)
    });
    let (_, first_l, first_r) = remaining.remove(0);
    let mut cur_end = lerp(*first_l.last().unwrap(), *first_r.last().unwrap(), 0.5);
    order.push((first_l, first_r));
    while !remaining.is_empty() {
        let (best_i, rev) = (0..remaining.len())
            .flat_map(|i| {
                let s = lerp(remaining[i].1[0], remaining[i].2[0], 0.5);
                let e = lerp(*remaining[i].1.last().unwrap(), *remaining[i].2.last().unwrap(), 0.5);
                [(i, false, dist(cur_end, s)), (i, true, dist(cur_end, e))]
            })
            .min_by(|a, b| a.2.partial_cmp(&b.2).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, r, _)| (i, r))
            .unwrap();
        let (_, mut l, mut r) = remaining.remove(best_i);
        if rev {
            l.reverse();
            r.reverse();
        }
        cur_end = lerp(*l.last().unwrap(), *r.last().unwrap(), 0.5);
        order.push((l, r));
    }

    for (l, r) in &order {
        emit_rail_pair(pat, l, r, params);
    }
    true
}
