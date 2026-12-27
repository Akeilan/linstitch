//! Clean-room Pfaff / Husqvarna Viking VP3 codec.
//!
//! Big-endian container starting with `%vsm%\0`. Embeds full 24-bit RGB thread colors.
//! Units: 0.1 mm, +Y down (matches screen space).

use crate::pattern::{Pattern, StitchCmd, Thread};

fn put_str(out: &mut Vec<u8>, s: &str) {
    let bytes = s.as_bytes();
    out.extend_from_slice(&(bytes.len().min(u16::MAX as usize) as u16).to_be_bytes());
    out.extend_from_slice(&bytes[..bytes.len().min(u16::MAX as usize)]);
}

fn read_str(data: &[u8], off: &mut usize) -> Result<String, String> {
    if *off + 2 > data.len() {
        return Err("Unexpected EOF reading VP3 string length".into());
    }
    let len = u16::from_be_bytes([data[*off], data[*off + 1]]) as usize;
    *off += 2;
    if *off + len > data.len() {
        return Err("Unexpected EOF reading VP3 string body".into());
    }
    let s = String::from_utf8_lossy(&data[*off..*off + len]).to_string();
    *off += len;
    Ok(s)
}

fn read_i32_be(data: &[u8], off: &mut usize) -> Result<i32, String> {
    if *off + 4 > data.len() {
        return Err("Unexpected EOF reading VP3 i32".into());
    }
    let v = i32::from_be_bytes([data[*off], data[*off + 1], data[*off + 2], data[*off + 3]]);
    *off += 4;
    Ok(v)
}

fn read_u32_be(data: &[u8], off: &mut usize) -> Result<u32, String> {
    if *off + 4 > data.len() {
        return Err("Unexpected EOF reading VP3 u32".into());
    }
    let v = u32::from_be_bytes([data[*off], data[*off + 1], data[*off + 2], data[*off + 3]]);
    *off += 4;
    Ok(v)
}

pub fn read(data: &[u8], fallback_name: &str) -> Result<Pattern, String> {
    if data.len() < 12 || !data.starts_with(b"%vsm%\0") {
        return Err("Not a valid VP3 file (missing %vsm% magic)".into());
    }
    let mut off = 6usize;
    let prod = read_str(data, &mut off)?;
    let name = if prod.trim().is_empty() {
        fallback_name.to_string()
    } else {
        prod.trim().to_string()
    };

    // Expect design header tag 0x00 0x02 0x00
    if off + 3 > data.len() || &data[off..off + 3] != [0x00, 0x02, 0x00] {
        return Err("Unsupported VP3 design header".into());
    }
    off += 3;
    let _design_len = read_u32_be(data, &mut off)?;
    let _notes = read_str(data, &mut off)?;
    let _min_x = read_i32_be(data, &mut off)?;
    let _min_y = read_i32_be(data, &mut off)?;
    let _max_x = read_i32_be(data, &mut off)?;
    let _max_y = read_i32_be(data, &mut off)?;
    let block_count = read_u32_be(data, &mut off)? as usize;

    let mut pat = Pattern::new(&name);
    let mut cx = 0i32;
    let mut cy = 0i32;

    for bi in 0..block_count {
        if off + 3 > data.len() || &data[off..off + 3] != [0x00, 0x01, 0x00] {
            break;
        }
        off += 3;
        let blk_len = read_u32_be(data, &mut off)? as usize;
        let blk_end = (off + blk_len).min(data.len());
        if bi > 0 {
            pat.push(cx, cy, StitchCmd::ColorChange);
        }

        if off + 3 > blk_end {
            break;
        }
        let r = data[off];
        let g = data[off + 1];
        let b = data[off + 2];
        off += 3;
        let brand = read_str(data, &mut off)?;
        let code = read_str(data, &mut off)?;
        let tname = read_str(data, &mut off)?;
        pat.add_thread(Thread::new(r, g, b, &tname, &brand, &code));

        while off < blk_end {
            let b0 = data[off];
            off += 1;
            if b0 == 0x80 {
                if off >= blk_end {
                    break;
                }
                let code = data[off];
                off += 1;
                match code {
                    0x01 => {
                        if off + 4 > blk_end {
                            break;
                        }
                        let dx = i16::from_be_bytes([data[off], data[off + 1]]) as i32;
                        let dy = i16::from_be_bytes([data[off + 2], data[off + 3]]) as i32;
                        off += 4;
                        cx += dx;
                        cy += dy;
                        pat.push(cx, cy, StitchCmd::Jump);
                    }
                    0x02 => {
                        pat.push(cx, cy, StitchCmd::Trim);
                    }
                    0x03 => break,
                    _ => break,
                }
            } else {
                if off >= blk_end {
                    break;
                }
                let dy = data[off] as i8 as i32;
                off += 1;
                let dx = b0 as i8 as i32;
                cx += dx;
                cy += dy;
                pat.push(cx, cy, StitchCmd::Stitch);
            }
        }
        off = blk_end;
    }

    pat.ensure_end();
    pat.pad_threads();
    Ok(pat)
}

pub fn write(pat: &Pattern) -> Result<Vec<u8>, String> {
    let b = pat.bounds();
    let mut blocks: Vec<(Thread, Vec<u8>)> = Vec::new();
    let mut cur_stream = Vec::new();
    let mut cx = 0i32;
    let mut cy = 0i32;
    let mut idx = 0usize;

    let encode_step = |out: &mut Vec<u8>, dx: i32, dy: i32, force_jump: bool| {
        if !force_jump && (-127..=127).contains(&dx) && (-128..=127).contains(&dy) {
            out.push(dx as i8 as u8);
            out.push(dy as i8 as u8);
        } else {
            let mut rem_x = dx;
            let mut rem_y = dy;
            while rem_x != 0 || rem_y != 0 {
                let sx = rem_x.clamp(-32767, 32767) as i16;
                let sy = rem_y.clamp(-32767, 32767) as i16;
                out.push(0x80);
                out.push(0x01);
                out.extend_from_slice(&sx.to_be_bytes());
                out.extend_from_slice(&sy.to_be_bytes());
                rem_x -= sx as i32;
                rem_y -= sy as i32;
            }
        }
    };

    for s in &pat.stitches {
        match s.command() {
            StitchCmd::Stitch => {
                let dx = s.x - cx;
                let dy = s.y - cy;
                if (-127..=127).contains(&dx) && (-128..=127).contains(&dy) {
                    encode_step(&mut cur_stream, dx, dy, false);
                } else {
                    encode_step(&mut cur_stream, dx, dy, true);
                }
                cx = s.x;
                cy = s.y;
            }
            StitchCmd::Jump => {
                encode_step(&mut cur_stream, s.x - cx, s.y - cy, true);
                cx = s.x;
                cy = s.y;
            }
            StitchCmd::Trim => {
                cur_stream.extend_from_slice(&[0x80, 0x02]);
            }
            StitchCmd::ColorChange | StitchCmd::Stop => {
                cur_stream.extend_from_slice(&[0x80, 0x03]);
                blocks.push((pat.thread_for_block(idx), std::mem::take(&mut cur_stream)));
                idx += 1;
            }
            StitchCmd::End => break,
        }
    }
    if !cur_stream.is_empty() || blocks.is_empty() {
        cur_stream.extend_from_slice(&[0x80, 0x03]);
        blocks.push((pat.thread_for_block(idx), cur_stream));
    }

    // Serialize design payload
    let mut design = Vec::new();
    put_str(&mut design, "Created by LinStitch");
    design.extend_from_slice(&b.min_x.to_be_bytes());
    design.extend_from_slice(&b.min_y.to_be_bytes());
    design.extend_from_slice(&b.max_x.to_be_bytes());
    design.extend_from_slice(&b.max_y.to_be_bytes());
    design.extend_from_slice(&(blocks.len() as u32).to_be_bytes());

    for (t, stream) in blocks {
        let mut blk = Vec::with_capacity(stream.len() + 64);
        blk.push(t.r);
        blk.push(t.g);
        blk.push(t.b);
        put_str(&mut blk, &t.brand);
        put_str(&mut blk, &t.code);
        put_str(&mut blk, &t.name);
        blk.extend_from_slice(&stream);
        design.extend_from_slice(&[0x00, 0x01, 0x00]);
        design.extend_from_slice(&(blk.len() as u32).to_be_bytes());
        design.extend_from_slice(&blk);
    }

    let mut out = Vec::with_capacity(design.len() + 64);
    out.extend_from_slice(b"%vsm%\0");
    put_str(&mut out, &pat.name);
    out.extend_from_slice(&[0x00, 0x02, 0x00]);
    out.extend_from_slice(&(design.len() as u32).to_be_bytes());
    out.extend_from_slice(&design);
    Ok(out)
}
