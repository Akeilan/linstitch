//! Stitch post-processing operations: merge, safe color-sort, jump split, cleanup.

use crate::pattern::{Bounds, Pattern, Stitch, StitchCmd, Thread};

#[derive(Clone)]
struct ColorBlock {
    thread: Thread,
    stitches: Vec<Stitch>,
    bounds: Option<Bounds>,
}

fn block_bounds(stitches: &[Stitch]) -> Option<Bounds> {
    let mut b: Option<Bounds> = None;
    for s in stitches {
        if s.command() == StitchCmd::Stitch {
            b = Some(match b {
                None => Bounds {
                    min_x: s.x,
                    min_y: s.y,
                    max_x: s.x,
                    max_y: s.y,
                },
                Some(mut cur) => {
                    if s.x < cur.min_x {
                        cur.min_x = s.x;
                    }
                    if s.y < cur.min_y {
                        cur.min_y = s.y;
                    }
                    if s.x > cur.max_x {
                        cur.max_x = s.x;
                    }
                    if s.y > cur.max_y {
                        cur.max_y = s.y;
                    }
                    cur
                }
            });
        }
    }
    b
}

fn split_blocks(pat: &Pattern) -> Vec<ColorBlock> {
    let mut blocks = Vec::new();
    let mut cur: Vec<Stitch> = Vec::new();
    let mut idx = 0usize;

    for &s in &pat.stitches {
        match s.command() {
            StitchCmd::ColorChange => {
                if !cur.is_empty() {
                    let bounds = block_bounds(&cur);
                    blocks.push(ColorBlock {
                        thread: pat.thread_for_block(idx),
                        stitches: std::mem::take(&mut cur),
                        bounds,
                    });
                    idx += 1;
                }
            }
            StitchCmd::End => {}
            _ => cur.push(s),
        }
    }
    if !cur.is_empty() {
        let bounds = block_bounds(&cur);
        blocks.push(ColorBlock {
            thread: pat.thread_for_block(idx),
            stitches: cur,
            bounds,
        });
    }
    blocks
}

/// Safely color-sorts a pattern: merges non-adjacent blocks that share the
/// exact same RGB thread color **only** when moving them forward does not cross
/// any spatially overlapping intervening block (preserving layering order).
/// Returns how many color changes were eliminated.
pub fn color_sort_safe(pat: &mut Pattern) -> usize {
    let mut blocks = split_blocks(pat);
    if blocks.len() <= 2 {
        return 0;
    }
    let before = blocks.len();
    let mut i = 0usize;
    while i < blocks.len() {
        let rgb = (blocks[i].thread.r, blocks[i].thread.g, blocks[i].thread.b);
        let mut j = i + 1;
        while j < blocks.len() {
            let same = (blocks[j].thread.r, blocks[j].thread.g, blocks[j].thread.b) == rgb;
            if !same {
                j += 1;
                continue;
            }
            // Check spatial overlap with all intervening blocks (i+1 .. j).
            let can_move = match blocks[j].bounds {
                None => true,
                Some(bj) => blocks[(i + 1)..j]
                    .iter()
                    .all(|mid| mid.bounds.map(|bm| !bm.intersects(&bj)).unwrap_or(true)),
            };
            if can_move {
                let mut moved = blocks.remove(j);
                // Insert trim+jump between merged segments if needed.
                if let (Some(&prev), Some(&first)) = (blocks[i].stitches.last(), moved.stitches.first())
                {
                    if prev.x != first.x || prev.y != first.y {
                        blocks[i].stitches.push(Stitch::new(prev.x, prev.y, StitchCmd::Trim));
                        blocks[i].stitches.push(Stitch::new(first.x, first.y, StitchCmd::Jump));
                    }
                }
                blocks[i].stitches.append(&mut moved.stitches);
                blocks[i].bounds = block_bounds(&blocks[i].stitches);
                // Do not increment j: next block shifted into j.
            } else {
                j += 1;
            }
        }
        i += 1;
    }

    let after = blocks.len();
    if after == before {
        return 0;
    }

    pat.threads.clear();
    pat.stitches.clear();
    for (k, blk) in blocks.into_iter().enumerate() {
        if k > 0 {
            let (x, y) = pat.stitches.last().map(|s| (s.x, s.y)).unwrap_or((0, 0));
            pat.push(x, y, StitchCmd::ColorChange);
        }
        pat.threads.push(blk.thread);
        pat.stitches.extend(blk.stitches);
    }
    pat.ensure_end();
    before - after
}

/// Removes consecutive duplicate needle-down stitches at identical `(x, y)`.
pub fn remove_zero_stitches(pat: &mut Pattern) -> usize {
    let mut out = Vec::with_capacity(pat.stitches.len());
    let mut last: Option<(i32, i32)> = None;
    let mut removed = 0usize;
    for &s in &pat.stitches {
        match s.command() {
            StitchCmd::Stitch => {
                if last == Some((s.x, s.y)) {
                    removed += 1;
                    continue;
                }
                last = Some((s.x, s.y));
                out.push(s);
            }
            _ => {
                if s.command() != StitchCmd::Jump {
                    last = None;
                }
                out.push(s);
            }
        }
    }
    pat.stitches = out;
    removed
}

/// Merges `other` onto `pat`. Emits a `ColorChange` separator only when the
/// incoming block has a different RGB thread color from `pat`'s last block;
/// consecutive layers of the same color get a clean `Trim` (and `Jump` if
/// needed) so viewers/machines never invent extra color stops.
pub fn merge_into(pat: &mut Pattern, other: &Pattern) {
    if other.stitches.is_empty() {
        return;
    }
    pat.pad_threads();
    while pat.stitches.last().map(|s| s.command()) == Some(StitchCmd::End) {
        pat.stitches.pop();
    }
    let other_blocks = other.count_color_blocks();
    let other_first_thread = other.thread_for_block(0);
    let same_first_color = if !pat.stitches.is_empty() {
        let last_idx = pat.count_color_blocks().saturating_sub(1);
        let prev_t = pat.thread_for_block(last_idx);
        (prev_t.r, prev_t.g, prev_t.b)
            == (other_first_thread.r, other_first_thread.g, other_first_thread.b)
    } else {
        false
    };

    let first_non_end = other
        .stitches
        .iter()
        .find(|s| s.command() != StitchCmd::End)
        .copied();

    if !pat.stitches.is_empty() {
        while pat.stitches.last().map(|s| s.command()) == Some(StitchCmd::Trim) {
            pat.stitches.pop();
        }
        let (x, y) = pat.stitches.last().map(|s| (s.x, s.y)).unwrap_or((0, 0));
        if same_first_color {
            pat.push(x, y, StitchCmd::Trim);
            if let Some(fs) = first_non_end {
                if fs.command() == StitchCmd::Stitch && (fs.x != x || fs.y != y) {
                    pat.push(fs.x, fs.y, StitchCmd::Jump);
                }
            }
        } else {
            pat.push(x, y, StitchCmd::Trim);
            pat.push(x, y, StitchCmd::ColorChange);
        }
    }

    let start_block = if same_first_color { 1 } else { 0 };
    for i in start_block..other_blocks {
        pat.threads.push(other.thread_for_block(i));
    }
    for &s in &other.stitches {
        if s.command() != StitchCmd::End {
            pat.stitches.push(s);
        }
    }
    pat.ensure_end();
}

/// Splits any jump or stitch step whose `|dx|` or `|dy|` exceeds `max_delta`
/// into intermediate `Jump` commands.
pub fn split_long_deltas(stitches: &[Stitch], max_delta: i32) -> Vec<Stitch> {
    let lim = max_delta.max(1);
    let mut out = Vec::with_capacity(stitches.len());
    let mut cx = 0i32;
    let mut cy = 0i32;
    for &s in stitches {
        match s.command() {
            StitchCmd::Stitch | StitchCmd::Jump => {
                let dx = s.x - cx;
                let dy = s.y - cy;
                let steps = ((dx.abs().max(dy.abs()) + lim - 1) / lim).max(1);
                if steps > 1 {
                    let mid_cmd = if s.command() == StitchCmd::Stitch {
                        StitchCmd::Stitch
                    } else {
                        StitchCmd::Jump
                    };
                    for k in 1..steps {
                        let ix = cx + ((dx as i64 * k as i64) / steps as i64) as i32;
                        let iy = cy + ((dy as i64 * k as i64) / steps as i64) as i32;
                        out.push(Stitch::new(ix, iy, mid_cmd));
                    }
                }
                out.push(s);
                cx = s.x;
                cy = s.y;
            }
            _ => {
                out.push(s);
            }
        }
    }
    out
}
