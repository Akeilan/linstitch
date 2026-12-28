//! Tajima DST codec (512-byte ASCII header + 3-byte balanced-ternary stitch records).
//!
//! Units: 0.1 mm, max delta ±121 per record, +Y up on machine (inverted vs screen space).

use crate::ops::split_long_deltas;
use crate::pattern::{Pattern, StitchCmd};

const DST_HEADER_LEN: usize = 512;
const DST_MAX_DELTA: i32 = 121;

fn decode_dx(b0: u8, b1: u8, b2: u8) -> i32 {
    let mut x = 0i32;
    if b0 & 0x01 != 0 { x += 1; }
    if b0 & 0x02 != 0 { x -= 1; }
    if b0 & 0x04 != 0 { x += 9; }
    if b0 & 0x08 != 0 { x -= 9; }
    if b1 & 0x01 != 0 { x += 3; }
    if b1 & 0x02 != 0 { x -= 3; }
    if b1 & 0x04 != 0 { x += 27; }
    if b1 & 0x08 != 0 { x -= 27; }
    if b2 & 0x04 != 0 { x += 81; }
    if b2 & 0x08 != 0 { x -= 81; }
    x
}

fn decode_dy(b0: u8, b1: u8, b2: u8) -> i32 {
    let mut y = 0i32;
    if b0 & 0x80 != 0 { y += 1; }
    if b0 & 0x40 != 0 { y -= 1; }
    if b0 & 0x20 != 0 { y += 9; }
    if b0 & 0x10 != 0 { y -= 9; }
    if b1 & 0x80 != 0 { y += 3; }
    if b1 & 0x40 != 0 { y -= 3; }
    if b1 & 0x20 != 0 { y += 27; }
    if b1 & 0x10 != 0 { y -= 27; }
    if b2 & 0x20 != 0 { y += 81; }
    if b2 & 0x10 != 0 { y -= 81; }
    y
}

fn encode_record(mut dx: i32, mut dy: i32, flags: u8) -> [u8; 3] {
    let mut b0 = 0u8;
    let mut b1 = 0u8;
    let mut b2 = flags;

    // Encode X using balanced ternary digits (1, 3, 9, 27, 81).
    if dx > 40 { b2 |= 0x04; dx -= 81; } else if dx < -40 { b2 |= 0x08; dx += 81; }
    if dx > 13 { b1 |= 0x04; dx -= 27; } else if dx < -13 { b1 |= 0x08; dx += 27; }
    if dx > 4  { b0 |= 0x04; dx -= 9;  } else if dx < -4  { b0 |= 0x08; dx += 9;  }
    if dx > 1  { b1 |= 0x01; dx -= 3;  } else if dx < -1  { b1 |= 0x02; dx += 3;  }
    if dx > 0  { b0 |= 0x01;           } else if dx < 0   { b0 |= 0x02;           }

    // Encode Y using balanced ternary digits (1, 3, 9, 27, 81).
    if dy > 40 { b2 |= 0x20; dy -= 81; } else if dy < -40 { b2 |= 0x10; dy += 81; }
    if dy > 13 { b1 |= 0x20; dy -= 27; } else if dy < -13 { b1 |= 0x10; dy += 27; }
    if dy > 4  { b0 |= 0x20; dy -= 9;  } else if dy < -4  { b0 |= 0x10; dy += 9;  }
    if dy > 1  { b1 |= 0x80; dy -= 3;  } else if dy < -1  { b1 |= 0x40; dy += 3;  }
    if dy > 0  { b0 |= 0x80;           } else if dy < 0   { b0 |= 0x40;           }

    [b0, b1, b2]
}

pub fn read(data: &[u8], fallback_name: &str) -> Result<Pattern, String> {
    if data.len() < DST_HEADER_LEN {
        return Err("DST file shorter than 512-byte header".into());
    }
    let header = String::from_utf8_lossy(&data[..DST_HEADER_LEN]);
    let mut name = fallback_name.to_string();
    for line in header.split('\r') {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("LA:") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() {
                name = trimmed.to_string();
            }
        }
    }

    let mut pat = Pattern::new(&name);
    let mut x = 0i32;
    let mut y = 0i32;
    let body = &data[DST_HEADER_LEN..];

    for chunk in body.chunks_exact(3) {
        let (b0, b1, b2) = (chunk[0], chunk[1], chunk[2]);
        let dx = decode_dx(b0, b1, b2);
        let dy = decode_dy(b0, b1, b2);
        x += dx;
        y -= dy; // Machine +Y up -> screen +Y down

        if b2 & 0xF3 == 0xF3 {
            pat.push(x, y, StitchCmd::End);
            break;
        }
        let is_color = b2 & 0xC3 == 0xC3;
        let is_jump = b2 & 0x83 == 0x83;
        if is_color {
            pat.push(x, y, StitchCmd::ColorChange);
        } else if is_jump {
            pat.push(x, y, StitchCmd::Jump);
        } else {
            pat.push(x, y, StitchCmd::Stitch);
        }
    }
    pat.ensure_end();
    pat.pad_threads();
    Ok(pat)
}

pub fn write(pat: &Pattern) -> Result<Vec<u8>, String> {
    let split = split_long_deltas(&pat.stitches, DST_MAX_DELTA);
    let stats = pat.stats(650.0);
    let label: String = pat
        .name
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(16)
        .collect();

    let hdr = format!(
        "LA:{:<16}\rST:{:>7}\rCO:{:>3}\r+X:{:>5}\r-X:{:>5}\r+Y:{:>5}\r-Y:{:>5}\rAX:+{:>5}\rAY:+{:>5}\rMX:+{:>5}\rMY:+{:>5}\rPD:******\r",
        label,
        stats.stitch_count.min(9_999_999),
        stats.color_changes.min(999),
        stats.max_x.max(0).min(99_999),
        (-stats.min_x).max(0).min(99_999),
        (-stats.min_y).max(0).min(99_999),
        stats.max_y.max(0).min(99_999),
        0,
        0,
        0,
        0
    );

    let mut out = vec![b' '; DST_HEADER_LEN];
    let hb = hdr.as_bytes();
    let n = hb.len().min(DST_HEADER_LEN - 1);
    out[..n].copy_from_slice(&hb[..n]);
    out[DST_HEADER_LEN - 1] = 0x1A;

    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut last_was_trim = false;
    let mut i = 0usize;
    while i < split.len() {
        let s = split[i];
        let dx = (s.x - cx).clamp(-DST_MAX_DELTA, DST_MAX_DELTA);
        let dy = -(s.y - cy).clamp(-DST_MAX_DELTA, DST_MAX_DELTA); // Screen +Y down -> machine +Y up
        match s.command() {
            StitchCmd::Stitch => {
                out.extend_from_slice(&encode_record(dx, dy, 0x03));
                cx = s.x;
                cy = s.y;
                last_was_trim = false;
            }
            StitchCmd::Jump => {
                out.extend_from_slice(&encode_record(dx, dy, 0x83));
                cx = s.x;
                cy = s.y;
                last_was_trim = false;
            }
            StitchCmd::Trim => {
                // Skip redundant trims immediately before another trim, color change, or end.
                let next_cmd = split.get(i + 1).map(|n| n.command());
                let redundant = last_was_trim
                    || matches!(
                        next_cmd,
                        None | Some(StitchCmd::Trim)
                            | Some(StitchCmd::ColorChange)
                            | Some(StitchCmd::Stop)
                            | Some(StitchCmd::End)
                    );
                if !redundant {
                    // Standard Tajima/Brother DST trim sequence: 3 consecutive zero-motion JUMPs.
                    let trim_rec = encode_record(0, 0, 0x83);
                    out.extend_from_slice(&trim_rec);
                    out.extend_from_slice(&trim_rec);
                    out.extend_from_slice(&trim_rec);
                    last_was_trim = true;
                }
            }
            StitchCmd::ColorChange | StitchCmd::Stop => {
                out.extend_from_slice(&encode_record(0, 0, 0xC3));
                last_was_trim = false;
            }
            StitchCmd::End => {
                out.extend_from_slice(&[0x00, 0x00, 0xF3]);
                return Ok(out);
            }
        }
        i += 1;
    }
    out.extend_from_slice(&[0x00, 0x00, 0xF3]);
    Ok(out)
}
