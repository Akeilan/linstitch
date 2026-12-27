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

/// Recursively decomposes a simple positive-area polygon at its concave vertices into crisp
/// convex (or near-convex) bars/quads using:
/// 1) **Collinear edge-extension cuts** (cleanly separates `E`'s bars from its vertical spine!).
/// 2) **Reflex-to-reflex cuts** (cleanly separates `Y`'s neck / `H`/`T`/`I` bars!).
/// 3) **Corner-miter cuts** (clean 45° picture-frame seam on `L`, `V`, brackets!).
fn decompose_at_reflex(poly: &[Point], internal_in: &[bool], depth: usize, out: &mut Vec<SubBar>) {
    let n = poly.len();
    if n < 4 || depth > 14 {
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

    // **Single reflex vertex** (classic `L`, `V`, `7`!): prefer a clean **miter cut** to the
    // nearest opposite outer vertex along the interior angle bisector!
    let single_reflex = reflex.len() == 1;

    for &rv in &reflex {
        let p = poly[rv];
        let prev_v = poly[(rv + n - 1) % n];
        let next_v = poly[(rv + 1) % n];
        let skip = adj_edges(n, rv);

        // 1) **Extension cuts** along incoming edge `(prev_v -> p)` and outgoing `(next_v -> p)`.
        let d_in = normalize(sub(p, prev_v));
        let d_out = normalize(sub(p, next_v));
        for &dir in &[d_in, d_out] {
            if let Some((t, ei, hp)) = ray_hit_poly(poly, p, dir, &skip) {
                // Snap to vertex if hit is very close to an endpoint of `ei`.
                let ea = poly[ei];
                let eb = poly[(ei + 1) % n];
                let snap_v = if dist(hp, ea) < 4.5 {
                    Some(ei)
                } else if dist(hp, eb) < 4.5 {
                    Some((ei + 1) % n)
                } else {
                    None
                };
                let target_pt = snap_v.map(|v| poly[v]).unwrap_or(hp);
                if !is_valid_internal_cut(poly, p, target_pt, &skip) {
                    continue;
                }
                let mut sc = t / perim;
                // HUGE bonus for hitting another reflex vertex (e.g., `E`'s collinear spine line!!).
                if let Some(sv) = snap_v {
                    if is_reflex(poly, sv) {
                        sc *= 0.25;
                    } else {
                        sc *= 0.72;
                    }
                } else {
                    sc *= 0.65; // extension cuts are generally much cleaner than arbitrary chords
                }
                consider(CutCandidate { from_v: rv, to_edge: ei, to_v: snap_v, to_pt: target_pt, score: sc });
            }
        }

        // 2) **Reflex-to-reflex shortest chord** (cleanly cuts `Y` neck, `H`, `K`, `X`, `E`).
        for &ov in &reflex {
            if ov == rv || (ov + 1) % n == rv || (rv + 1) % n == ov {
                continue;
            }
            let q = poly[ov];
            let d = dist(p, q);
            if d > perim * 0.45 {
                continue;
            }
            if !is_valid_internal_cut(poly, p, q, &[skip[0], skip[1], (ov + n - 1) % n, ov]) {
                continue;
            }
            // Prefer chords aligned with an incoming edge of `rv` or `ov`
            let sc = (d / perim) * 0.48;
            consider(CutCandidate { from_v: rv, to_edge: ov, to_v: Some(ov), to_pt: q, score: sc });
        }

        // 3) **Bisector miter cut** (especially gorgeous on single-elbow `L` / `V` corners!).
        if single_reflex {
            let bis = normalize(add(d_in, d_out));
            if let Some((t, ei, hp)) = ray_hit_poly(poly, p, bis, &skip) {
                let ea = poly[ei];
                let eb = poly[(ei + 1) % n];
                let snap_v = if dist(hp, ea) < 6.0 {
                    Some(ei)
                } else if dist(hp, eb) < 6.0 {
                    Some((ei + 1) % n)
                } else {
                    None
                };
                let target_pt = snap_v.map(|v| poly[v]).unwrap_or(hp);
                if is_valid_internal_cut(poly, p, target_pt, &skip) {
                    let sc = (t / perim) * 0.35; // beat orthogonal extension on pure 2-bar `L`!
                    consider(CutCandidate { from_v: rv, to_edge: ei, to_v: snap_v, to_pt: target_pt, score: sc });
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

    // Mark the newly created seam edge on both halves as `internal` (for subtle overlap).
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
                // Inherit internal flag if this edge matches an original internal edge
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

    // Choose the bar's **dominant stroke direction `u`** via length-squared-weighted edge
    // orientation (so the two long parallel rails dominate over short end caps).
    // For short protruding stubs (like `E`'s middle bar where edges nearly form a square so
    // `2*angle` cancels toward zero!), lock `u` strictly perpendicular to the internal seam!
    let (mut s_cos2, mut s_sin2, mut sum_l2) = (0.0, 0.0, 0.0);
    for i in 0..n {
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
    let axis_strength = (s_cos2 * s_cos2 + s_sin2 * s_sin2).sqrt() / sum_l2.max(1e-6);
    let axis_ang = 0.5 * s_sin2.atan2(s_cos2);
    let mut u = Point::new(axis_ang.cos(), axis_ang.sin());
    let mut v = Point::new(-u.y, u.x);

    let seam_indices: Vec<usize> = (0..n)
        .filter(|&i| bar.internal_edges.get(i).copied().unwrap_or(false))
        .collect();
    // Only override on genuinely near-square / ambiguous bars (e.g. `E`'s middle bar),
    // never on long mitered legs like `L`'s vertical stem!
    if seam_indices.len() == 1 && axis_strength < 0.45 {
        let si = seam_indices[0];
        let sa = poly[si];
        let sb = poly[(si + 1) % n];
        let seam_dir = normalize(sub(sb, sa));
        let seam_perp = Point::new(-seam_dir.y, seam_dir.x);
        u = seam_perp;
        v = seam_dir;
    }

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
        if k == 0 && start_internal {
            tu = u0;
        } else if k == n_stations && end_internal {
            tu = u1;
        }
        let lo = add(mul(u, tu), mul(v, vmin - pull_half));
        let hi = add(mul(u, tu), mul(v, vmax + pull_half));
        left_pts.push(lo);
        right_pts.push(hi);
    }

    if left_pts.len() < 2 {
        return None;
    }
    Some((left_pts, right_pts, u, v))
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
    let density = params.satin_density.max(2.2);
    let max_split = 90.0; // 9.0 mm auto-split for snag safety

    let mut cover: Vec<Point> = Vec::with_capacity(n * 3);
    let mut prev_l = left[0];
    let mut prev_r = right[0];
    let mut last_full_l = left[0];
    let mut last_full_r = right[0];
    let mut at_left = false;
    let mut rung_idx = 0usize;
    let mut short_seq = 0usize;

    let push_rung = |out: &mut Vec<Point>, a: Point, b: Point, idx: usize| {
        let span = dist(a, b);
        out.push(a);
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

    push_rung(&mut cover, prev_l, prev_r, rung_idx);
    rung_idx += 1;

    for i in 1..n {
        let l = left[i];
        let r = right[i];
        let is_last = i + 1 == n;
        let dl = dist(prev_l, l);
        let dr = dist(prev_r, r);
        if dl.max(dr) < density * 0.85 && !is_last {
            continue;
        }
        let inner_l_adv = dist(last_full_l, l);
        let inner_r_adv = dist(last_full_r, r);

        if at_left {
            let need_short = !is_last && dl >= density * 0.85 && inner_r_adv < density * 0.68;
            let dest = if need_short {
                let frac = if short_seq % 2 == 0 { 0.50 } else { 0.68 };
                short_seq += 1;
                lerp(l, r, frac)
            } else {
                short_seq = 0;
                last_full_r = r;
                r
            };
            push_rung(&mut cover, l, dest, rung_idx);
            prev_l = l;
            prev_r = r;
            last_full_l = l;
            at_left = false;
        } else {
            let need_short = !is_last && dr >= density * 0.85 && inner_l_adv < density * 0.68;
            let dest = if need_short {
                let frac = if short_seq % 2 == 0 { 0.50 } else { 0.68 };
                short_seq += 1;
                lerp(r, l, frac)
            } else {
                short_seq = 0;
                last_full_l = l;
                l
            };
            push_rung(&mut cover, r, dest, rung_idx);
            prev_l = l;
            prev_r = r;
            last_full_r = r;
            at_left = true;
        }
        rung_idx += 1;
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
    let seam_overlap = 2.8; // 0.28 mm tuck across internal seams prevents pull gaps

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

    // Sew smaller secondary bars FIRST, largest dominant stem(s) LAST cleanly on top!
    extracted.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    for (_, l, r) in &extracted {
        emit_rail_pair(pat, l, r, params);
    }
    true
}
