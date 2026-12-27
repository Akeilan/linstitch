//! Geometric transforms with density-aware stitch recalculation.

use crate::pattern::{Pattern, Stitch, StitchCmd};

pub fn translate(pat: &mut Pattern, dx: i32, dy: i32) {
    if dx == 0 && dy == 0 {
        return;
    }
    for s in &mut pat.stitches {
        s.x += dx;
        s.y += dy;
    }
}

pub fn center_origin(pat: &mut Pattern) {
    let b = pat.bounds();
    let (cx, cy) = b.center();
    translate(pat, -cx.round() as i32, -cy.round() as i32);
}

pub fn rotate_deg(pat: &mut Pattern, deg: f64) {
    if deg.abs() < 1e-6 {
        return;
    }
    let b = pat.bounds();
    let (cx, cy) = b.center();
    let rad = deg.to_radians();
    let (sin, cos) = rad.sin_cos();
    for s in &mut pat.stitches {
        let rx = s.x as f64 - cx;
        let ry = s.y as f64 - cy;
        s.x = (cx + rx * cos - ry * sin).round() as i32;
        s.y = (cy + rx * sin + ry * cos).round() as i32;
    }
}

pub fn flip_h(pat: &mut Pattern) {
    let b = pat.bounds();
    let (cx, _) = b.center();
    for s in &mut pat.stitches {
        s.x = (2.0 * cx - s.x as f64).round() as i32;
    }
}

pub fn flip_v(pat: &mut Pattern) {
    let b = pat.bounds();
    let (_, cy) = b.center();
    for s in &mut pat.stitches {
        s.y = (2.0 * cy - s.y as f64).round() as i32;
    }
}

/// Scales a pattern around its center.
///
/// When `recalc` is true:
/// - **Subdivides** consecutive `Stitch -> Stitch` segments longer than `max_len`
///   (default `70` = `7.0 mm`) into even machine-safe stitches.
/// - **Prunes** consecutive `Stitch -> Stitch` segments shorter than `min_len`
///   (default `5` = `0.5 mm`), while preserving corners (> ~40 deg) and endpoints
///   so curves stay smooth without needle piling / birdnesting.
pub fn scale_pattern(
    pat: &mut Pattern,
    sx: f64,
    sy: f64,
    recalc: bool,
    min_len: i32,
    max_len: i32,
) {
    if sx.abs() < 1e-6 || sy.abs() < 1e-6 {
        return;
    }
    let b = pat.bounds();
    let (cx, cy) = b.center();
    let scaled: Vec<Stitch> = pat
        .stitches
        .iter()
        .map(|s| {
            let nx = (cx + (s.x as f64 - cx) * sx).round() as i32;
            let ny = (cy + (s.y as f64 - cy) * sy).round() as i32;
            Stitch::new(nx, ny, s.command())
        })
        .collect();

    if !recalc {
        pat.stitches = scaled;
        return;
    }

    let min_l = min_len.max(1) as f64;
    let max_l = max_len.max(15) as f64;
    let mut out = Vec::with_capacity(scaled.len());
    let mut last_stitch: Option<(i32, i32)> = None;

    for i in 0..scaled.len() {
        let cur = scaled[i];
        match cur.command() {
            StitchCmd::Stitch => {
                if let Some((lx, ly)) = last_stitch {
                    let dx = (cur.x - lx) as f64;
                    let dy = (cur.y - ly) as f64;
                    let dist = (dx * dx + dy * dy).sqrt();

                    // Check if next stitch forms a sharp corner we must keep.
                    let is_corner_or_end = match scaled.get(i + 1) {
                        Some(nxt) if nxt.command() == StitchCmd::Stitch => {
                            let dx2 = (nxt.x - cur.x) as f64;
                            let dy2 = (nxt.y - cur.y) as f64;
                            let d2 = (dx2 * dx2 + dy2 * dy2).sqrt();
                            if dist > 0.1 && d2 > 0.1 {
                                let cos_a = (dx * dx2 + dy * dy2) / (dist * d2);
                                cos_a < 0.76 // ~40 degrees
                            } else {
                                false
                            }
                        }
                        _ => true,
                    };

                    if dist < min_l && !is_corner_or_end {
                        // Skip redundant micro-stitch to avoid thread pile-up.
                        continue;
                    }
                    if dist > max_l {
                        // Subdivide long segment into even machine-safe stitches.
                        let steps = (dist / max_l).ceil() as usize;
                        for k in 1..steps {
                            let t = k as f64 / steps as f64;
                            let ix = (lx as f64 + dx * t).round() as i32;
                            let iy = (ly as f64 + dy * t).round() as i32;
                            out.push(Stitch::new(ix, iy, StitchCmd::Stitch));
                        }
                    }
                }
                out.push(cur);
                last_stitch = Some((cur.x, cur.y));
            }
            _ => {
                last_stitch = None;
                out.push(cur);
            }
        }
    }

    pat.stitches = out;
}
