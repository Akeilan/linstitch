//! Clean-room procedural demo embroidery patterns for immediate preview & testing.

use crate::pattern::{Pattern, StitchCmd, Thread};
use std::f64::consts::PI;

fn running_line(pat: &mut Pattern, x0: f64, y0: f64, x1: f64, y1: f64, step: f64, first_jump: bool) {
    let dx = x1 - x0;
    let dy = y1 - y0;
    let len = (dx * dx + dy * dy).sqrt();
    let n = (len / step).ceil().max(1.0) as usize;
    if first_jump {
        pat.push(x0.round() as i32, y0.round() as i32, StitchCmd::Jump);
    }
    for i in 0..=n {
        if !first_jump && i == 0 {
            continue;
        }
        let t = i as f64 / n as f64;
        pat.push(
            (x0 + dx * t).round() as i32,
            (y0 + dy * t).round() as i32,
            StitchCmd::Stitch,
        );
    }
}

/// Builds a crisp 8-point geometric compass rose (~76 x 76 mm).
pub fn compass_rose() -> Pattern {
    let mut p = Pattern::new("Compass Rose");
    // Block 0: Deep navy outer ring
    p.add_thread(Thread::new(26, 48, 102, "Navy", "LinStitch", "LS-NVY"));
    let r_out = 360.0;
    let r_in = 330.0;
    let segs = 96;
    for i in 0..=segs {
        let a = 2.0 * PI * i as f64 / segs as f64;
        let x = (r_out * a.cos()).round() as i32;
        let y = (r_out * a.sin()).round() as i32;
        p.push(x, y, if i == 0 { StitchCmd::Jump } else { StitchCmd::Stitch });
    }
    // Satin ring zigzag
    for i in 0..=segs {
        let a = 2.0 * PI * i as f64 / segs as f64;
        let r = if i % 2 == 0 { r_out } else { r_in };
        p.push((r * a.cos()).round() as i32, (r * a.sin()).round() as i32, StitchCmd::Stitch);
    }
    p.push(0, 0, StitchCmd::Trim);
    p.push(0, 0, StitchCmd::ColorChange);

    // Block 1: Teal secondary star points
    p.add_thread(Thread::new(34, 158, 152, "Teal", "LinStitch", "LS-TL"));
    for k in 0..4 {
        let base = (k as f64) * PI * 0.5 + PI * 0.25;
        let tip_x = 270.0 * base.cos();
        let tip_y = 270.0 * base.sin();
        let l_x = 85.0 * (base - 0.35).cos();
        let l_y = 85.0 * (base - 0.35).sin();
        let r_x = 85.0 * (base + 0.35).cos();
        let r_y = 85.0 * (base + 0.35).sin();
        // Fill triangle with satin rungs
        let steps = 16;
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let ax = l_x + (tip_x - l_x) * t;
            let ay = l_y + (tip_y - l_y) * t;
            let bx = r_x + (tip_x - r_x) * t;
            let by = r_y + (tip_y - r_y) * t;
            if s % 2 == 0 {
                p.push(ax.round() as i32, ay.round() as i32, if s == 0 { StitchCmd::Jump } else { StitchCmd::Stitch });
                p.push(bx.round() as i32, by.round() as i32, StitchCmd::Stitch);
            } else {
                p.push(bx.round() as i32, by.round() as i32, StitchCmd::Stitch);
                p.push(ax.round() as i32, ay.round() as i32, StitchCmd::Stitch);
            }
        }
        p.push(tip_x.round() as i32, tip_y.round() as i32, StitchCmd::Trim);
    }
    p.push(0, 0, StitchCmd::ColorChange);

    // Block 2: Sunburst gold primary star points + center hub
    p.add_thread(Thread::new(236, 178, 48, "Sunburst Gold", "LinStitch", "LS-GLD"));
    for k in 0..4 {
        let base = (k as f64) * PI * 0.5;
        let tip_x = 345.0 * base.cos();
        let tip_y = 345.0 * base.sin();
        let l_x = 95.0 * (base - 0.32).cos();
        let l_y = 95.0 * (base - 0.32).sin();
        let r_x = 95.0 * (base + 0.32).cos();
        let r_y = 95.0 * (base + 0.32).sin();
        let steps = 22;
        for s in 0..=steps {
            let t = s as f64 / steps as f64;
            let ax = l_x + (tip_x - l_x) * t;
            let ay = l_y + (tip_y - l_y) * t;
            let bx = r_x + (tip_x - r_x) * t;
            let by = r_y + (tip_y - r_y) * t;
            if s % 2 == 0 {
                p.push(ax.round() as i32, ay.round() as i32, if s == 0 { StitchCmd::Jump } else { StitchCmd::Stitch });
                p.push(bx.round() as i32, by.round() as i32, StitchCmd::Stitch);
            } else {
                p.push(bx.round() as i32, by.round() as i32, StitchCmd::Stitch);
                p.push(ax.round() as i32, ay.round() as i32, StitchCmd::Stitch);
            }
        }
        p.push(tip_x.round() as i32, tip_y.round() as i32, StitchCmd::Trim);
    }
    running_line(&mut p, -50.0, 0.0, 50.0, 0.0, 22.0, true);
    running_line(&mut p, 0.0, -50.0, 0.0, 50.0, 22.0, true);
    p.ensure_end();
    p
}

/// Builds a layered Solarpunk leaf motif (~64 x 86 mm) with tatami fill, satin edge, and veins.
pub fn solarpunk_leaf() -> Pattern {
    let mut p = Pattern::new("Solarpunk Leaf");
    let half_h = 340.0;
    let half_w = 240.0;

    // Block 0: Meadow green horizontal tatami fill
    p.add_thread(Thread::new(58, 168, 102, "Meadow Green", "LinStitch", "LS-GRN"));
    let row_step = 18.0; // 1.8 mm row spacing for clean visual texture
    let mut y = -half_h + 15.0;
    let mut row = 0usize;
    while y < half_h - 15.0 {
        let u = (y + half_h) / (2.0 * half_h); // 0 bottom -> 1 top
        let width = half_w * (u * PI).sin().powf(0.85) * (0.88 + 0.24 * (1.0 - u));
        if width > 10.0 {
            let x0 = if row % 2 == 0 { -width } else { width };
            let x1 = -x0;
            running_line(&mut p, x0, y, x1, y, 28.0, row == 0);
            row += 1;
        }
        y += row_step;
    }
    p.push(0, 0, StitchCmd::Trim);
    p.push(0, 0, StitchCmd::ColorChange);

    // Block 1: Deep forest satin border
    p.add_thread(Thread::new(22, 92, 58, "Forest Green", "LinStitch", "LS-FOR"));
    let outline_steps = 84;
    for i in 0..=outline_steps {
        let t = i as f64 / outline_steps as f64;
        let angle = t * 2.0 * PI;
        let u = 0.5 - 0.5 * angle.cos();
        let w = half_w * (u * PI).sin().powf(0.85) * (0.88 + 0.24 * (1.0 - u));
        let side = if angle.sin() >= 0.0 { 1.0 } else { -1.0 };
        let px = side * w;
        let py = -half_h + u * (2.0 * half_h);
        p.push(px.round() as i32, py.round() as i32, if i == 0 { StitchCmd::Jump } else { StitchCmd::Stitch });
    }
    // Thickened satin pass
    for i in 0..=outline_steps {
        let t = i as f64 / outline_steps as f64;
        let angle = t * 2.0 * PI;
        let u = 0.5 - 0.5 * angle.cos();
        let w = (half_w * (u * PI).sin().powf(0.85) * (0.88 + 0.24 * (1.0 - u)) + 16.0).max(0.0);
        let side = if angle.sin() >= 0.0 { 1.0 } else { -1.0 };
        let px = side * w;
        let py = -half_h + u * (2.0 * half_h);
        p.push(px.round() as i32, py.round() as i32, StitchCmd::Stitch);
    }
    p.push(0, 0, StitchCmd::Trim);
    p.push(0, 0, StitchCmd::ColorChange);

    // Block 2: Gold center stem + veins
    p.add_thread(Thread::new(236, 192, 68, "Solar Gold", "LinStitch", "LS-SLR"));
    running_line(&mut p, 0.0, 420.0, 0.0, -310.0, 22.0, true);
    for k in 0..5 {
        let vy = 220.0 - (k as f64) * 105.0;
        let reach = 135.0 - (k as f64) * 16.0;
        running_line(&mut p, 0.0, vy, -reach, vy - 55.0, 20.0, true);
        running_line(&mut p, 0.0, vy, reach, vy - 55.0, 20.0, true);
    }
    p.ensure_end();
    p
}
