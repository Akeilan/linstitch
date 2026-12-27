//! Janome / Elna JEF codec.
//!
//! Little-endian header with thread index table, hoop selector, and 2-byte delta stream
//! (+Y up on machine, inverted vs screen space).

use crate::ops::split_long_deltas;
use crate::palette::{jef_color, nearest_jef_index};
use crate::pattern::{Pattern, StitchCmd};

const JEF_MAX_DELTA: i32 = 127;

fn u32_le(data: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([data[off], data[off + 1], data[off + 2], data[off + 3]])
}

pub fn read(data: &[u8], name: &str) -> Result<Pattern, String> {
    if data.len() < 116 {
        return Err("JEF file shorter than 116-byte header".into());
    }
    let stitch_offset = u32_le(data, 0) as usize;
    let color_count = u32_le(data, 24) as usize;
    if stitch_offset >= data.len() {
        return Err("Invalid JEF stitch offset".into());
    }

    let mut pat = Pattern::new(name);
    for c in 0..color_count {
        let off = 116 + c * 4;
        if off + 4 <= data.len() {
            pat.add_thread(jef_color(u32_le(data, off)));
        }
    }

    let mut x = 0i32;
    let mut y = 0i32;
    let mut i = stitch_offset;
    while i + 1 < data.len() {
        let b0 = data[i];
        let b1 = data[i + 1];
        i += 2;
        if b0 == 0x80 {
            match b1 {
                0x01 => pat.push(x, y, StitchCmd::ColorChange),
                0x02 => {
                    if i + 1 >= data.len() {
                        break;
                    }
                    let dx = data[i] as i8 as i32;
                    let dy = data[i + 1] as i8 as i32;
                    i += 2;
                    x += dx;
                    y -= dy;
                    pat.push(x, y, StitchCmd::Jump);
                }
                0x10 => {
                    pat.push(x, y, StitchCmd::End);
                    break;
                }
                _ => {}
            }
        } else {
            let dx = b0 as i8 as i32;
            let dy = b1 as i8 as i32;
            x += dx;
            y -= dy;
            pat.push(x, y, StitchCmd::Stitch);
        }
    }

    pat.ensure_end();
    pat.pad_threads();
    Ok(pat)
}

fn choose_hoop(w: i32, h: i32) -> u32 {
    if w <= 500 && h <= 500 {
        1 // 50x50
    } else if w <= 1100 && h <= 1100 {
        0 // 110x110
    } else if w <= 1260 && h <= 1100 {
        3 // 126x110
    } else if w <= 1400 && h <= 2000 {
        2 // 140x200
    } else {
        4 // 200x200
    }
}

pub fn write(pat: &Pattern) -> Result<Vec<u8>, String> {
    let split = split_long_deltas(&pat.stitches, JEF_MAX_DELTA);
    let b = pat.bounds();
    let w = b.width();
    let h = b.height();
    let color_count = pat.count_color_blocks().max(1);
    let stitch_offset = 116 + color_count * 8;

    let mut body = Vec::with_capacity(split.len() * 2 + 2);
    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut point_count = 0u32;

    for s in split {
        let dx = (s.x - cx).clamp(-JEF_MAX_DELTA, JEF_MAX_DELTA);
        let dy = -(s.y - cy).clamp(-JEF_MAX_DELTA, JEF_MAX_DELTA);
        match s.command() {
            StitchCmd::Stitch => {
                let b0 = if dx == -128 { (-127i8) as u8 } else { dx as i8 as u8 };
                body.push(b0);
                body.push(dy as i8 as u8);
                cx = s.x;
                cy = s.y;
                point_count += 1;
            }
            StitchCmd::Jump => {
                body.extend_from_slice(&[0x80, 0x02, dx as i8 as u8, dy as i8 as u8]);
                cx = s.x;
                cy = s.y;
                point_count += 2;
            }
            StitchCmd::Trim => {
                body.extend_from_slice(&[0x80, 0x02, 0x00, 0x00]);
                point_count += 2;
            }
            StitchCmd::ColorChange | StitchCmd::Stop => {
                body.extend_from_slice(&[0x80, 0x01]);
                point_count += 1;
            }
            StitchCmd::End => break,
        }
    }
    body.extend_from_slice(&[0x80, 0x10]);
    point_count += 1;

    let mut out = Vec::with_capacity(stitch_offset + body.len());
    out.extend_from_slice(&(stitch_offset as u32).to_le_bytes());
    out.extend_from_slice(&0x14u32.to_le_bytes()); // flags
    out.extend_from_slice(b"20261227120000\0\0"); // 16-byte timestamp
    out.extend_from_slice(&(color_count as u32).to_le_bytes()); // offset 24
    out.extend_from_slice(&point_count.to_le_bytes()); // offset 28
    out.extend_from_slice(&choose_hoop(w, h).to_le_bytes()); // offset 32

    // Design extents from center (left, top, right, bottom)
    let hw = (w / 2).max(0) as u32;
    let hh = (h / 2).max(0) as u32;
    out.extend_from_slice(&hw.to_le_bytes());
    out.extend_from_slice(&hh.to_le_bytes());
    out.extend_from_slice(&hw.to_le_bytes());
    out.extend_from_slice(&hh.to_le_bytes());

    // 4 hoop distance records (unused = -1)
    for _ in 0..16 {
        out.extend_from_slice(&(-1i32).to_le_bytes());
    }
    debug_assert_eq!(out.len(), 116);

    // Color indices
    for c in 0..color_count {
        let t = pat.thread_for_block(c);
        out.extend_from_slice(&nearest_jef_index(t.r, t.g, t.b).to_le_bytes());
    }
    // Thread type table (0x0D = standard embroidery thread)
    for _ in 0..color_count {
        out.extend_from_slice(&0x0Du32.to_le_bytes());
    }
    out.extend_from_slice(&body);
    Ok(out)
}
