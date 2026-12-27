//! Melco / Bernina EXP codec.
//!
//! Raw signed 2-byte `(dx, dy)` stream in 0.1 mm units with `0x80` escape commands.
//! +Y up on machine (inverted vs screen space).

use crate::ops::split_long_deltas;
use crate::pattern::{Pattern, StitchCmd};

const EXP_MAX_DELTA: i32 = 127;

pub fn read(data: &[u8], name: &str) -> Result<Pattern, String> {
    let mut pat = Pattern::new(name);
    let mut x = 0i32;
    let mut y = 0i32;
    let mut i = 0usize;

    while i + 1 < data.len() {
        let b0 = data[i];
        let b1 = data[i + 1];
        i += 2;
        if b0 == 0x80 {
            match b1 {
                0x01 => {
                    pat.push(x, y, StitchCmd::ColorChange);
                    if i + 1 < data.len() {
                        i += 2; // skip 2 padding/offset bytes
                    }
                }
                0x02 | 0x04 => {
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
                0x80 => {
                    pat.push(x, y, StitchCmd::End);
                    break;
                }
                _ => {
                    if i + 1 < data.len() {
                        i += 2;
                    }
                }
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

pub fn write(pat: &Pattern) -> Result<Vec<u8>, String> {
    let split = split_long_deltas(&pat.stitches, EXP_MAX_DELTA);
    let mut out = Vec::with_capacity(split.len() * 2 + 4);
    let mut cx = 0i32;
    let mut cy = 0i32;

    for s in split {
        let dx = (s.x - cx).clamp(-EXP_MAX_DELTA, EXP_MAX_DELTA);
        let dy = -(s.y - cy).clamp(-EXP_MAX_DELTA, EXP_MAX_DELTA);
        match s.command() {
            StitchCmd::Stitch => {
                // Avoid colliding with the 0x80 escape prefix.
                let b0 = if dx == -128 { (-127i8) as u8 } else { dx as i8 as u8 };
                out.push(b0);
                out.push(dy as i8 as u8);
                cx = s.x;
                cy = s.y;
            }
            StitchCmd::Jump => {
                out.extend_from_slice(&[0x80, 0x04, dx as i8 as u8, dy as i8 as u8]);
                cx = s.x;
                cy = s.y;
            }
            StitchCmd::Trim => {
                out.extend_from_slice(&[0x80, 0x02, 0x00, 0x00]);
            }
            StitchCmd::ColorChange | StitchCmd::Stop => {
                out.extend_from_slice(&[0x80, 0x01, 0x00, 0x00]);
            }
            StitchCmd::End => {
                out.extend_from_slice(&[0x80, 0x80, 0x07, 0x00]);
                return Ok(out);
            }
        }
    }
    out.extend_from_slice(&[0x80, 0x80, 0x07, 0x00]);
    Ok(out)
}
