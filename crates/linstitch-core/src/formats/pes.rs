//! Brother / Baby Lock PES (v1 wrapper + standard PEC stitch block) codec.
//!
//! Units: 0.1 mm, +Y down (matches screen space).
//! Reading supports any `#PESxxxx` version by jumping to the PEC block offset at byte 8.

use crate::ops::split_long_deltas;
use crate::palette::{nearest_pec_index, pec_color};
use crate::pattern::{Pattern, StitchCmd};

const PEC_MAX_DELTA: i32 = 2047;

fn decode_signed_7(b: u8) -> i32 {
    if b & 0x40 != 0 {
        (b as i32) - 128
    } else {
        b as i32
    }
}

fn decode_signed_12(hi: u8, lo: u8) -> i32 {
    let raw = (((hi as i32) & 0x0F) << 8) | (lo as i32);
    if raw & 0x800 != 0 {
        raw - 0x1000
    } else {
        raw
    }
}

fn encode_coord(out: &mut Vec<u8>, val: i32, is_jump: bool, is_trim: bool) {
    if !is_jump && !is_trim && (-63..=63).contains(&val) {
        out.push((val & 0x7F) as u8);
    } else {
        let clamped = val.clamp(-PEC_MAX_DELTA, PEC_MAX_DELTA) & 0x0FFF;
        let mut hi = 0x80u8 | ((clamped >> 8) as u8 & 0x0F);
        if is_jump {
            hi |= 0x10;
        }
        if is_trim {
            hi |= 0x20;
        }
        out.push(hi);
        out.push((clamped & 0xFF) as u8);
    }
}

pub fn read(data: &[u8], fallback_name: &str) -> Result<Pattern, String> {
    let pec_off = if data.starts_with(b"#PES") {
        if data.len() < 12 {
            return Err("PES file truncated".into());
        }
        u32::from_le_bytes([data[8], data[9], data[10], data[11]]) as usize
    } else {
        0 // raw .pec file
    };

    if pec_off + 532 > data.len() {
        return Err("PES/PEC block missing or truncated".into());
    }
    let pec = &data[pec_off..];
    let mut name = fallback_name.to_string();
    if let Some(rest) = pec[..20].strip_prefix(b"LA:") {
        let s = String::from_utf8_lossy(rest);
        let trimmed = s.trim_end_matches('\r').trim();
        if !trimmed.is_empty() {
            name = trimmed.to_string();
        }
    }

    let mut pat = Pattern::new(&name);
    let num_colors = pec[48] as usize + 1;
    for c in 0..num_colors {
        if 49 + c < 512 {
            pat.add_thread(pec_color(pec[49 + c]));
        }
    }

    let mut i = 532usize;
    let mut x = 0i32;
    let mut y = 0i32;
    while i < pec.len() {
        let b0 = pec[i];
        i += 1;
        if b0 == 0xFF {
            pat.push(x, y, StitchCmd::End);
            break;
        }
        if b0 == 0xFE {
            if i + 1 < pec.len() && pec[i] == 0xB0 {
                i += 2; // 0xB0 + sequence byte
                pat.push(x, y, StitchCmd::ColorChange);
                continue;
            }
            break;
        }

        let (dx, cmd_x) = if b0 & 0x80 != 0 {
            if i >= pec.len() { break; }
            let lo = pec[i];
            i += 1;
            let cmd = if b0 & 0x10 != 0 {
                StitchCmd::Jump
            } else if b0 & 0x20 != 0 {
                StitchCmd::Trim
            } else {
                StitchCmd::Stitch
            };
            (decode_signed_12(b0, lo), cmd)
        } else {
            (decode_signed_7(b0), StitchCmd::Stitch)
        };

        if i >= pec.len() { break; }
        let c0 = pec[i];
        i += 1;
        let (dy, cmd_y) = if c0 & 0x80 != 0 {
            if i >= pec.len() { break; }
            let lo = pec[i];
            i += 1;
            let cmd = if c0 & 0x10 != 0 {
                StitchCmd::Jump
            } else if c0 & 0x20 != 0 {
                StitchCmd::Trim
            } else {
                StitchCmd::Stitch
            };
            (decode_signed_12(c0, lo), cmd)
        } else {
            (decode_signed_7(c0), StitchCmd::Stitch)
        };

        x += dx;
        y += dy;
        let cmd = if cmd_x == StitchCmd::Jump || cmd_y == StitchCmd::Jump {
            StitchCmd::Jump
        } else if cmd_x == StitchCmd::Trim || cmd_y == StitchCmd::Trim {
            StitchCmd::Trim
        } else {
            StitchCmd::Stitch
        };
        pat.push(x, y, cmd);
    }

    pat.ensure_end();
    pat.pad_threads();
    Ok(pat)
}

pub fn write(pat: &Pattern) -> Result<Vec<u8>, String> {
    let split = split_long_deltas(&pat.stitches, PEC_MAX_DELTA);
    let b = pat.bounds();
    let color_count = pat.count_color_blocks().max(1);

    // Build minimal #PES0001 header pointing directly to PEC block at offset 20.
    let mut out = Vec::new();
    let pec_start = 20u32;
    out.extend_from_slice(b"#PES0001");
    out.extend_from_slice(&pec_start.to_le_bytes());
    out.extend_from_slice(&0x01u16.to_le_bytes()); // scale to fit
    out.extend_from_slice(&0x01u16.to_le_bytes()); // hoop 100x100/generic
    out.extend_from_slice(&0x00u16.to_le_bytes()); // CEmbOne count = 0
    out.extend_from_slice(&0x00u16.to_le_bytes());
    debug_assert_eq!(out.len(), pec_start as usize);

    // Build 512-byte PEC header
    let mut pec_hdr = vec![0x20u8; 512];
    let label: String = pat
        .name
        .chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .take(16)
        .collect();
    let la = format!("LA:{:<16}\r", label);
    pec_hdr[..la.len()].copy_from_slice(la.as_bytes());
    pec_hdr[32] = 0xFF;
    pec_hdr[33] = 0x00;
    pec_hdr[34] = 0x06;
    pec_hdr[35] = 0x26;
    pec_hdr[48] = (color_count.saturating_sub(1).min(255)) as u8;
    for c in 0..color_count.min(460) {
        let t = pat.thread_for_block(c);
        pec_hdr[49 + c] = nearest_pec_index(t.r, t.g, t.b);
    }
    out.extend_from_slice(&pec_hdr);

    // Encode PEC stitch stream first to know its length for the 20-byte stitch header.
    let mut stream = Vec::with_capacity(split.len() * 3 + 4);
    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut color_seq = 0u8;
    for s in split {
        match s.command() {
            StitchCmd::Stitch => {
                encode_coord(&mut stream, s.x - cx, false, false);
                encode_coord(&mut stream, s.y - cy, false, false);
                cx = s.x;
                cy = s.y;
            }
            StitchCmd::Jump => {
                encode_coord(&mut stream, s.x - cx, true, false);
                encode_coord(&mut stream, s.y - cy, true, false);
                cx = s.x;
                cy = s.y;
            }
            StitchCmd::Trim => {
                encode_coord(&mut stream, 0, false, true);
                encode_coord(&mut stream, 0, false, true);
            }
            StitchCmd::ColorChange | StitchCmd::Stop => {
                stream.push(0xFE);
                stream.push(0xB0);
                stream.push(if color_seq % 2 == 0 { 2 } else { 1 });
                color_seq = color_seq.wrapping_add(1);
            }
            StitchCmd::End => break,
        }
    }
    stream.push(0xFF);

    // 20-byte PEC stitch metadata header
    let graphic_offset = (stream.len() + 15) as u32;
    let mut meta = [0u8; 20];
    meta[2] = (graphic_offset & 0xFF) as u8;
    meta[3] = ((graphic_offset >> 8) & 0xFF) as u8;
    meta[4] = ((graphic_offset >> 16) & 0xFF) as u8;
    meta[5] = 0x31;
    meta[6] = 0xFF;
    meta[7] = 0xF0;
    let w = b.width().clamp(0, u16::MAX as i32) as u16;
    let h = b.height().clamp(0, u16::MAX as i32) as u16;
    meta[8..10].copy_from_slice(&w.to_le_bytes());
    meta[10..12].copy_from_slice(&h.to_le_bytes());
    meta[12..14].copy_from_slice(&0x01E0u16.to_le_bytes());
    meta[14..16].copy_from_slice(&0x01B0u16.to_le_bytes());
    out.extend_from_slice(&meta);
    out.extend_from_slice(&stream);
    // Minimal 1-byte graphic terminator pad
    out.push(0x00);
    Ok(out)
}
