//! Clean-room medial-axis (skeleton) Satin Fill generator.
//!
//! For narrow, curved, and branching shapes (like letters `y`, `O`, `S`, `L`, swooshes,
//! rings, and petals), computes the topological skeleton via rasterized Zhang-Suen
//! thinning, traces smooth branches, and casts perpendicular normal rays back to the
//! exact original vector boundary so satin stitches always span the **shortest distance**.
//!
//! Around tight curves and outside corners, alternating **short stitches** fill the
//! expanded outer arc while preventing thread pile-up / birdnesting on the crowded
//! inner side. Shapes that collapse to a wide solid blob (no meaningful column axis)
//! return `false` so the caller can fall back to auto-split scanline fill.

use crate::digitize::{emit_lock, Point, StitchParams};
use crate::pattern::{Pattern, StitchCmd};

fn dist(a: Point, b: Point) -> f64 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt()
}

fn push_pt(pat: &mut Pattern, p: Point, cmd: StitchCmd) {
    pat.push(p.x.round() as i32, p.y.round() as i32, cmd);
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

/// Computes the nearest positive ray-segment intersection distance `t > 1e-4`
/// from `origin` along unit direction `dir` against all ring edges.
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

struct Grid {
    w: usize,
    h: usize,
    cell: f64,
    min_x: f64,
    min_y: f64,
    data: Vec<u8>, // 0 = outside, 1 = inside / skeleton
}

impl Grid {
    #[inline]
    fn idx(&self, x: usize, y: usize) -> usize {
        y * self.w + x
    }
    #[inline]
    fn get(&self, x: usize, y: usize) -> u8 {
        self.data[self.idx(x, y)]
    }
    #[inline]
    fn to_world(&self, x: usize, y: usize) -> Point {
        Point::new(
            self.min_x + (x as f64 + 0.5) * self.cell,
            self.min_y + (y as f64 + 0.5) * self.cell,
        )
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
    // Keep grid crisp (~120 px across major axis) while staying very fast (< 2 ms).
    let cell = (span / 120.0).clamp(1.2, 6.0);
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
        // Scanline fill per row for speed
        let mut xs = Vec::new();
        for ring in rings {
            let n = ring.len();
            if n < 3 {
                continue;
            }
            for i in 0..n {
                let a = ring[i];
                let b = ring[(i + 1) % n];
                if (a.y <= wy && b.y > wy) || (b.y <= wy && a.y > wy) {
                    let t = (wy - a.y) / (b.y - a.y);
                    xs.push(a.x + t * (b.x - a.x));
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

/// Computes an approximate Chamfer distance transform (in grid cells) for spur pruning
/// and wide-blob fallback detection.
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
            if dt[idx] == 0.0 {
                continue;
            }
            let v = (dt[idx - 1] + 1.0)
                .min(dt[idx - g.w] + 1.0)
                .min(dt[idx - g.w - 1] + diag)
                .min(dt[idx - g.w + 1] + diag);
            if v < dt[idx] {
                dt[idx] = v;
            }
        }
    }
    for y in (1..g.h - 1).rev() {
        for x in (1..g.w - 1).rev() {
            let idx = y * g.w + x;
            if dt[idx] == 0.0 {
                continue;
            }
            let v = dt[idx]
                .min(dt[idx + 1] + 1.0)
                .min(dt[idx + g.w] + 1.0)
                .min(dt[idx + g.w + 1] + diag)
                .min(dt[idx + g.w - 1] + diag);
            dt[idx] = v;
        }
    }
    dt
}

/// Zhang-Suen morphological thinning into a 1-pixel topological skeleton.
fn zhang_suen_thin(g: &mut Grid) {
    let w = g.w;
    let h = g.h;
    let mut changed = true;
    let mut iter = 0;
    let mut remove = Vec::new();
    while changed && iter < 200 {
        changed = false;
        iter += 1;
        for step in 0..2 {
            remove.clear();
            for y in 1..h - 1 {
                for x in 1..w - 1 {
                    let idx = y * w + x;
                    if g.data[idx] == 0 {
                        continue;
                    }
                    let p2 = g.data[(y - 1) * w + x];
                    let p3 = g.data[(y - 1) * w + x + 1];
                    let p4 = g.data[y * w + x + 1];
                    let p5 = g.data[(y + 1) * w + x + 1];
                    let p6 = g.data[(y + 1) * w + x];
                    let p7 = g.data[(y + 1) * w + x - 1];
                    let p8 = g.data[y * w + x - 1];
                    let p9 = g.data[(y - 1) * w + x - 1];

                    let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                    if !(2..=6).contains(&b) {
                        continue;
                    }
                    let ring = [p2, p3, p4, p5, p6, p7, p8, p9, p2];
                    let mut a = 0u8;
                    for k in 0..8 {
                        if ring[k] == 0 && ring[k + 1] == 1 {
                            a += 1;
                        }
                    }
                    if a != 1 {
                        continue;
                    }
                    let cond = if step == 0 {
                        p2 * p4 * p6 == 0 && p4 * p6 * p8 == 0
                    } else {
                        p2 * p4 * p8 == 0 && p2 * p6 * p8 == 0
                    };
                    if cond {
                        remove.push(idx);
                    }
                }
            }
            if !remove.is_empty() {
                changed = true;
                for &idx in &remove {
                    g.data[idx] = 0;
                }
            }
        }
    }
}

/// Removes redundant 8-connected L-corner / staircase pixels left behind by Zhang-Suen
/// thinning and iteratively simplifies until no redundant corner remains.
fn prune_skeleton_corners(g: &mut Grid) {
    let w = g.w;
    let h = g.h;
    for _pass in 0..8 {
        let mut changed = false;
        for y in 1..h - 1 {
            for x in 1..w - 1 {
                let idx = y * w + x;
                if g.data[idx] == 0 {
                    continue;
                }
                let p2 = g.data[(y - 1) * w + x];     // N
                let p3 = g.data[(y - 1) * w + x + 1]; // NE
                let p4 = g.data[y * w + x + 1];       // E
                let p5 = g.data[(y + 1) * w + x + 1]; // SE
                let p6 = g.data[(y + 1) * w + x];     // S
                let p7 = g.data[(y + 1) * w + x - 1]; // SW
                let p8 = g.data[y * w + x - 1];       // W
                let p9 = g.data[(y - 1) * w + x - 1]; // NW

                let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                if b < 2 {
                    continue;
                }
                // Remove orthogonal L-corners AND redundant 3-pixel cliques where removing
                // `idx` keeps all remaining 8-neighbors in a single connected component.
                let is_l_corner = (p2 == 1 && p4 == 1 && p7 == 0)
                    || (p4 == 1 && p6 == 1 && p9 == 0)
                    || (p6 == 1 && p8 == 1 && p3 == 0)
                    || (p8 == 1 && p2 == 1 && p5 == 0);
                if !is_l_corner && b < 3 {
                    continue;
                }
                let ring = [p2, p3, p4, p5, p6, p7, p8, p9, p2];
                let mut trans = 0u8;
                for k in 0..8 {
                    if ring[k] == 0 && ring[k + 1] == 1 {
                        trans += 1;
                    }
                }
                // Safe to remove iff remaining neighbors stay connected (trans == 1) and
                // we never erase a true endpoint (b == 1). For b >= 3, require that at least
                // two neighbors are orthogonally adjacent so genuine Y-junctions stay intact!
                let has_ortho_adj = (p2 & p4) | (p4 & p6) | (p6 & p8) | (p8 & p2);
                if trans == 1 && has_ortho_adj == 1 {
                    g.data[idx] = 0;
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
}

/// Computes effective 8-connected neighbor list, ignoring diagonal edges bypassed by an
/// adjacent pair of orthogonal pixels (prevents tiny fake 3-way cliques along curved rings).
fn neighbors(g: &Grid, x: usize, y: usize) -> Vec<(usize, usize)> {
    let p = |dx: isize, dy: isize| -> bool {
        let nx = x as isize + dx;
        let ny = y as isize + dy;
        nx >= 0 && ny >= 0 && (nx as usize) < g.w && (ny as usize) < g.h
            && g.get(nx as usize, ny as usize) != 0
    };
    let n = p(0, -1);
    let s = p(0, 1);
    let e = p(1, 0);
    let w = p(-1, 0);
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
    /// Approximate half-width at start / end (for spur pruning & junction overlap).
    radius_start: f64,
    radius_end: f64,
}

fn trace_skeleton_branches(g: &Grid, dt: &[f32]) -> Vec<Branch> {
    let mut degree = vec![0usize; g.w * g.h];
    let mut pixels = Vec::new();
    for y in 1..g.h - 1 {
        for x in 1..g.w - 1 {
            if g.get(x, y) != 0 {
                let d = neighbors(g, x, y).len();
                degree[g.idx(x, y)] = d;
                pixels.push((x, y));
            }
        }
    }
    if pixels.is_empty() {
        return Vec::new();
    }

    // Track visited undirected edges so every pixel-edge of the skeleton is traced exactly once.
    let mut used_edges = std::collections::HashSet::<(usize, usize)>::new();
    let edge_key = |a: usize, b: usize| if a < b { (a, b) } else { (b, a) };

    let mut branches = Vec::new();

    // First pass: trace starting from endpoints (deg == 1) and junctions (deg >= 3).
    let mut seeds: Vec<(usize, usize)> = pixels
        .iter()
        .copied()
        .filter(|&(x, y)| {
            let d = degree[g.idx(x, y)];
            d == 1 || d >= 3
        })
        .collect();
    // Prefer endpoints first so open arms trace cleanly.
    seeds.sort_by_key(|&(x, y)| degree[g.idx(x, y)]);

    for (sx, sy) in seeds {
        let sidx = g.idx(sx, sy);
        for (nx, ny) in neighbors(g, sx, sy) {
            let nidx = g.idx(nx, ny);
            let ek = edge_key(sidx, nidx);
            if used_edges.contains(&ek) {
                continue;
            }
            used_edges.insert(ek);
            let mut path = vec![(sx, sy), (nx, ny)];
            let mut prev = (sx, sy);
            let mut cur = (nx, ny);
            while degree[g.idx(cur.0, cur.1)] == 2 {
                let cidx = g.idx(cur.0, cur.1);
                let next = neighbors(g, cur.0, cur.1)
                    .into_iter()
                    .find(|&p| p != prev && !used_edges.contains(&edge_key(cidx, g.idx(p.0, p.1))));
                let Some(np) = next else {
                    break;
                };
                used_edges.insert(edge_key(cidx, g.idx(np.0, np.1)));
                path.push(np);
                prev = cur;
                cur = np;
            }
            let end_idx = g.idx(cur.0, cur.1);
            let closed = path.len() >= 4 && cur == (sx, sy);
            let pts: Vec<Point> = path.iter().map(|&(x, y)| g.to_world(x, y)).collect();
            branches.push(Branch {
                pts,
                closed,
                start_at_junction: degree[sidx] >= 3,
                end_at_junction: degree[end_idx] >= 3,
                radius_start: dt[sidx] as f64 * g.cell,
                radius_end: dt[end_idx] as f64 * g.cell,
            });
        }
    }

    // Second pass: trace any pure closed loops (e.g. letter `O` or frame around a hole).
    for &(sx, sy) in &pixels {
        let sidx = g.idx(sx, sy);
        if degree[sidx] != 2 {
            continue;
        }
        let nbs = neighbors(g, sx, sy);
        let Some(&(nx, ny)) = nbs.iter().find(|&&(ax, ay)| !used_edges.contains(&edge_key(sidx, g.idx(ax, ay)))) else {
            continue;
        };
        let nidx = g.idx(nx, ny);
        used_edges.insert(edge_key(sidx, nidx));
        let mut path = vec![(sx, sy), (nx, ny)];
        let mut prev = (sx, sy);
        let mut cur = (nx, ny);
        while cur != (sx, sy) {
            let cidx = g.idx(cur.0, cur.1);
            let next = neighbors(g, cur.0, cur.1)
                .into_iter()
                .find(|&p| p != prev && !used_edges.contains(&edge_key(cidx, g.idx(p.0, p.1))));
            let Some(np) = next else {
                break;
            };
            used_edges.insert(edge_key(cidx, g.idx(np.0, np.1)));
            path.push(np);
            prev = cur;
            cur = np;
        }
        let closed = path.len() >= 4 && cur == (sx, sy);
        if closed {
            path.pop();
        }
        let pts: Vec<Point> = path.iter().map(|&(x, y)| g.to_world(x, y)).collect();
        branches.push(Branch {
            pts,
            closed,
            start_at_junction: false,
            end_at_junction: false,
            radius_start: dt[sidx] as f64 * g.cell,
            radius_end: dt[sidx] as f64 * g.cell,
        });
    }

    // Prune short raster-corner spurs connected to a junction at only one end.
    // Keep threshold moderate (0.85 * radius) so short bars like `E`'s middle bar survive!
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

/// Joins consecutive open branches that share an endpoint smoothly (e.g., after a tiny
/// raster spur was pruned away at a curved bend), turning a split ring back into 1 smooth loop.
fn merge_open_branches(mut branches: Vec<Branch>, tol: f64) -> Vec<Branch> {
    let mut merged = true;
    while merged {
        merged = false;
        'outer: for i in 0..branches.len() {
            if branches[i].closed || branches[i].pts.len() < 2 {
                continue;
            }
            for j in (i + 1)..branches.len() {
                if branches[j].closed || branches[j].pts.len() < 2 {
                    continue;
                }
                let a0 = branches[i].pts[0];
                let a1 = branches[i].pts[branches[i].pts.len() - 1];
                let b0 = branches[j].pts[0];
                let b1 = branches[j].pts[branches[j].pts.len() - 1];

                // Count how many endpoints in ALL branches touch a candidate point so we
                // never merge across a genuine 3-way fork like `y`!
                let degree_at = |p: Point| -> usize {
                    branches
                        .iter()
                        .filter(|b| !b.closed && b.pts.len() >= 2)
                        .map(|b| {
                            (dist(b.pts[0], p) <= tol) as usize
                                + (dist(b.pts[b.pts.len() - 1], p) <= tol) as usize
                        })
                        .sum()
                };

                let join = if dist(a1, b0) <= tol && degree_at(a1) == 2 {
                    Some((false, false))
                } else if dist(a1, b1) <= tol && degree_at(a1) == 2 {
                    Some((false, true))
                } else if dist(a0, b1) <= tol && degree_at(a0) == 2 {
                    Some((true, true))
                } else if dist(a0, b0) <= tol && degree_at(a0) == 2 {
                    Some((true, false))
                } else {
                    None
                };
                if let Some((rev_a, rev_b)) = join {
                    let mut b = branches.remove(j);
                    if rev_a {
                        branches[i].pts.reverse();
                    }
                    if rev_b {
                        b.pts.reverse();
                    }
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

/// Smooths a skeleton polyline via Laplacian averaging while keeping open endpoints anchored.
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

/// Resamples a polyline evenly by arc length.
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
        out.push(Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t));
    }
    out
}

/// Extends an open branch slightly past a junction/endpoint so branching letters (e.g. `y`)
/// overlap cleanly without leaving gaps at the fork or open caps.
fn extend_branch_ends(b: &Branch, rings: &[Vec<Point>], max_step: f64) -> Vec<Point> {
    let mut pts = b.pts.clone();
    if b.closed || pts.len() < 2 {
        return pts;
    }
    let extend_one = |end_pt: Point, prev_pt: Point, cap: f64, inset: f64| -> Option<Point> {
        let dx = end_pt.x - prev_pt.x;
        let dy = end_pt.y - prev_pt.y;
        let l = (dx * dx + dy * dy).sqrt();
        if l < 1e-4 {
            return None;
        }
        let dir = Point::new(dx / l, dy / l);
        let hit = ray_hit_nearest(rings, end_pt, dir)?;
        let ext = hit.min(cap) - inset;
        if ext > 0.25 {
            Some(Point::new(end_pt.x + dir.x * ext, end_pt.y + dir.y * ext))
        } else {
            None
        }
    };
    // Junction ends extend ~0.90× local radius so T/Y/L/E bars join solidly without
    // pushing one arm halfway down the perpendicular stem; open flat stem caps stop cleanly
    // right at the edge (0.15 inset).
    let (cap_start, in_start) = if b.start_at_junction {
        (b.radius_start * 0.90, 0.2)
    } else {
        (max_step * 1.6, 0.15)
    };
    if let Some(p) = extend_one(pts[0], pts[1], cap_start, in_start) {
        pts.insert(0, p);
    }
    let n = pts.len();
    let (cap_end, in_end) = if b.end_at_junction {
        (b.radius_end * 0.90, 0.2)
    } else {
        (max_step * 1.6, 0.15)
    };
    if let Some(p) = extend_one(pts[n - 1], pts[n - 2], cap_end, in_end) {
        pts.push(p);
    }
    pts
}

fn lerp(a: Point, b: Point, t: f64) -> Point {
    Point::new(a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t)
}

/// Emits one satin stitch across `(left, right)`, auto-splitting with alternating offset
/// if the cross-section exceeds `max_split` (9.0 mm).
fn emit_rung_points(out: &mut Vec<Point>, from_pt: Point, to_pt: Point, row_idx: usize, max_split: f64) {
    let span = dist(from_pt, to_pt);
    out.push(from_pt);
    if span > max_split {
        let segs = (span / max_split).ceil() as usize;
        let shift = if row_idx % 2 == 0 { -0.14 } else { 0.14 };
        for k in 1..segs {
            let t = (k as f64 / segs as f64 + shift / segs as f64).clamp(0.08, 0.92);
            out.push(lerp(from_pt, to_pt, t));
        }
    }
    out.push(to_pt);
}

/// Attempts to fill `rings` with **shortest-span perpendicular Satin Fill** along the
/// shape's medial axis, using alternating **short stitches** on curves and corners.
///
/// Returns `false` if the shape has no meaningful column axis (e.g. a large solid disc/square)
/// so the caller can fall back cleanly to scanline satin fill.
pub fn try_generate_medial_satin_fill(
    pat: &mut Pattern,
    rings: &[Vec<Point>],
    params: &StitchParams,
) -> bool {
    let Some(mut grid) = rasterize(rings) else {
        return false;
    };
    let dt = distance_transform(&grid);
    let max_dt = dt.iter().copied().fold(0.0f32, f32::max) as f64;
    let max_radius = max_dt * grid.cell;

    zhang_suen_thin(&mut grid);
    prune_skeleton_corners(&mut grid);
    let mut branches = merge_open_branches(
        trace_skeleton_branches(&grid, &dt),
        grid.cell * 1.6,
    );
    if branches.is_empty() {
        return false;
    }

    // If the entire skeleton is tiny compared to the object's thickness (e.g., a fat circle
    // or square with no hole), a perpendicular medial-axis column doesn't make sense.
    let total_len: f64 = branches
        .iter()
        .map(|b| b.pts.windows(2).map(|w| dist(w[0], w[1])).sum::<f64>())
        .sum();
    if max_radius > 55.0 && total_len < max_radius * 2.2 {
        return false;
    }

    let density = params.satin_density.max(2.2);
    // Sample nearest Chamfer distance at any world point (in 0.1 mm units).
    let local_radius = |p: Point| -> f64 {
        let gx = ((p.x - grid.min_x) / grid.cell).floor() as isize;
        let gy = ((p.y - grid.min_y) / grid.cell).floor() as isize;
        if gx >= 0 && gy >= 0 && (gx as usize) < grid.w && (gy as usize) < grid.h {
            (dt[gy as usize * grid.w + gx as usize] as f64 * grid.cell).max(density)
        } else {
            max_radius
        }
    };

    // Order branches longest-first for tidy sewing.
    branches.sort_by(|a, b| {
        let la: f64 = a.pts.windows(2).map(|w| dist(w[0], w[1])).sum();
        let lb: f64 = b.pts.windows(2).map(|w| dist(w[0], w[1])).sum();
        lb.partial_cmp(&la).unwrap_or(std::cmp::Ordering::Equal)
    });

    let pull_half = (params.pull_comp * 0.5).max(0.0);
    let max_split = 90.0; // 9.0 mm auto-split for snag safety
    let sample_step = (density * 0.45).max(1.2); // fine stations so curves fan densely

    let mut emitted_any = false;
    for branch in &branches {
        let ext = extend_branch_ends(branch, rings, max_radius.max(density * 2.0));
        let smooth = smooth_polyline(&ext, branch.closed, 3);
        let rs = resample_even(&smooth, branch.closed, sample_step);
        let n = rs.len();
        if n < 2 {
            continue;
        }

        // Compute left/right perpendicular boundary hits at every station along the centerline.
        let mut stations: Vec<(Point, Point, Point)> = Vec::with_capacity(n); // (center, left, right)
        let max_ray = (max_radius * 2.2).max(25.0);
        for i in 0..n {
            let c = rs[i];
            if !point_in_rings(rings, c) {
                continue;
            }
            let prev = if i == 0 {
                if branch.closed { rs[n - 1] } else { rs[0] }
            } else {
                rs[i - 1]
            };
            let next = if i + 1 == n {
                if branch.closed { rs[0] } else { rs[n - 1] }
            } else {
                rs[i + 1]
            };
            let tx = next.x - prev.x;
            let ty = next.y - prev.y;
            let tl = (tx * tx + ty * ty).sqrt();
            if tl < 1e-4 {
                continue;
            }
            let nx = -ty / tl;
            let ny = tx / tl;
            let loc_r = local_radius(c);
            let ray_cap = (loc_r * 1.65).max(density * 2.2).min(max_ray);
            let d_pos = ray_hit_nearest(rings, c, Point::new(nx, ny)).unwrap_or(0.0).min(ray_cap);
            let d_neg = ray_hit_nearest(rings, c, Point::new(-nx, -ny)).unwrap_or(0.0).min(ray_cap);
            if d_pos + d_neg < 1.5 {
                continue;
            }
            let left = Point::new(c.x + nx * (d_pos + pull_half), c.y + ny * (d_pos + pull_half));
            let right = Point::new(c.x - nx * (d_neg + pull_half), c.y - ny * (d_neg + pull_half));
            stations.push((c, left, right));
        }

        if stations.len() < 2 {
            continue;
        }

        // Build perpendicular satin path with **adaptive multi-short-stitch corner/curve fanning**:
        // - Always step smoothly along the OUTER edge at ~`density` spacing so outer corners
        //   and curves stay 100% solid with zero gaps.
        // - Track accumulated inner-edge travel `inner_acc`; only drop a stitch all the way into
        //   the inner edge once it advances >= `density * 0.68`. Until then, tuck short stitches
        //   alternating at `50%` / `68%` from the outer edge—filling sharp 90° corners (`L`, `E`)
        //   and tight curves (`O`, `Y`) seamlessly without piling thread on the inside!
        let mut cover: Vec<Point> = Vec::with_capacity(stations.len() * 4);
        let mut prev_l = stations[0].1;
        let mut prev_r = stations[0].2;
        let mut at_left = false; // rung 0 goes L0 -> R0, ending on right
        let mut rung_idx = 0usize;
        let mut short_seq = 0usize;
        let mut last_full_l = stations[0].1;
        let mut last_full_r = stations[0].2;

        emit_rung_points(&mut cover, prev_l, prev_r, rung_idx, max_split);
        rung_idx += 1;

        let end_iter = if branch.closed { stations.len() + 1 } else { stations.len() };
        for s_i in 1..end_iter {
            let (_c, l, r) = stations[s_i % stations.len()];
            let dl = dist(prev_l, l);
            let dr = dist(prev_r, r);
            let d_max = dl.max(dr);
            let is_last = s_i + 1 >= end_iter;

            if d_max < density * 0.85 && !is_last {
                continue;
            }

            let inner_l_adv = dist(last_full_l, l);
            let inner_r_adv = dist(last_full_r, r);

            if at_left {
                // Currently at LEFT; next destination is RIGHT.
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
                emit_rung_points(&mut cover, l, dest, rung_idx, max_split);
                prev_l = l;
                prev_r = r;
                last_full_l = l;
                at_left = false;
            } else {
                // Currently at RIGHT; next destination is LEFT.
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
                emit_rung_points(&mut cover, r, dest, rung_idx, max_split);
                prev_l = l;
                prev_r = r;
                last_full_r = r;
                at_left = true;
            }
            rung_idx += 1;
        }

        if cover.len() < 3 {
            continue;
        }

        // Optional center-run underlay (reversed on open branches so cover starts with 0 jump).
        if params.underlay {
            let ul_step = params.stitch_len.max(22.0);
            let ul = resample_even(&smooth, branch.closed, ul_step);
            if ul.len() >= 2 {
                if branch.closed {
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
            }
        }

        if !params.underlay {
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
        emitted_any = true;
    }

    emitted_any
}
