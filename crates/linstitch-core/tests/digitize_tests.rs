use linstitch_core::digitize::{
    basting_box, generate_applique, generate_bean, generate_running, generate_satin,
    generate_satin_fill, generate_tatami, Point, StitchParams,
};
use linstitch_core::satin_col::generate_centerline_stroke;
use linstitch_core::pattern::{Pattern, StitchCmd, Thread};

fn rect(x0: f64, y0: f64, x1: f64, y1: f64) -> Vec<Point> {
    vec![
        Point::new(x0, y0),
        Point::new(x1, y0),
        Point::new(x1, y1),
        Point::new(x0, y1),
    ]
}

#[test]
fn running_and_bean_with_locks() {
    let line = [Point::new(0.0, 0.0), Point::new(200.0, 0.0)];
    let sp = StitchParams {
        stitch_len: 25.0,
        lock_stitches: true,
        ..Default::default()
    };

    let mut run = Pattern::new("run");
    generate_running(&mut run, &line, false, &sp);
    let mut bean = Pattern::new("bean");
    generate_bean(&mut bean, &line, false, &sp);

    let r_st = run.stats(650.0).stitch_count;
    let b_st = bean.stats(650.0).stitch_count;
    assert!(r_st >= 12, "expected running + lock stitches, got {}", r_st);
    assert!(b_st >= r_st + 16, "expected bean to add 2 extra passes per segment, got {} vs {}", b_st, r_st);
}

#[test]
fn satin_border_produces_dense_zigzags() {
    let mut p = Pattern::new("satin");
    let sp = StitchParams {
        satin_width: 30.0,
        satin_density: 4.0,
        underlay: true,
        lock_stitches: true,
        ..Default::default()
    };
    generate_satin(&mut p, &rect(-100.0, -100.0, 100.0, 100.0), true, &sp);
    let st = p.stats(650.0);
    assert!(st.stitch_count > 180, "expected dense satin, got {}", st.stitch_count);
    assert!(p.bounds().width() >= 220, "expected pull comp + satin width");
}

#[test]
fn tatami_fill_respects_hole_and_angle() {
    let outer = rect(-200.0, -200.0, 200.0, 200.0);
    let hole = rect(-80.0, -80.0, 80.0, 80.0);
    let mut p = Pattern::new("donut");
    let sp = StitchParams {
        angle_deg: 35.0,
        row_spacing: 6.0,
        stitch_len: 30.0,
        stagger: 0.33,
        pull_comp: 0.0,
        underlay: false,
        lock_stitches: true,
        ..Default::default()
    };
    generate_tatami(&mut p, &[outer, hole], &sp);
    let st = p.stats(650.0);
    assert!(st.stitch_count > 300, "expected tatami fill, got {}", st.stitch_count);
    assert!(st.trim_count <= 8, "expected continuous serpentine tatami with few trims, got {}", st.trim_count);

    // Ensure no top-fill stitch point lands strictly inside the hole.
    let inside = p.stitches.iter().filter(|s| {
        s.command() == StitchCmd::Stitch && s.x.abs() < 75 && s.y.abs() < 75
    }).count();
    assert_eq!(inside, 0, "found {} stitches inside hole!", inside);
}

#[test]
fn applique_inserts_two_stops() {
    let mut p = Pattern::new("app");
    generate_applique(&mut p, &rect(-100.0, -100.0, 100.0, 100.0), Thread::rgb(220, 40, 60), &StitchParams::default());
    let stops = p.stitches.iter().filter(|s| s.command() == StitchCmd::Stop).count();
    assert_eq!(stops, 2);
}

#[test]
fn basting_box_frames_design() {
    let b = basting_box(50, 40.0, 400, 300, 0, 0);
    assert_eq!(b.bounds().width(), 500);
    assert_eq!(b.bounds().height(), 400);
}

#[test]
fn tatami_does_not_jump_across_narrow_hole() {
    let outer = rect(-100.0, -100.0, 100.0, 100.0);
    let narrow_hole = rect(-12.0, -60.0, 12.0, 60.0); // 2.4 mm wide (< jump_thresh 4.5 mm)
    let mut p = Pattern::new("slit");
    let sp = StitchParams {
        angle_deg: 0.0,
        row_spacing: 5.0,
        stitch_len: 30.0,
        pull_comp: 0.0,
        underlay: false,
        lock_stitches: false,
        ..Default::default()
    };
    generate_tatami(&mut p, &[outer, narrow_hole], &sp);
    // Check no Stitch->Stitch segment crosses x=0 inside the hole's Y band.
    let mut prev: Option<(i32, i32)> = None;
    let mut crossings = 0;
    for s in &p.stitches {
        match s.command() {
            StitchCmd::Stitch => {
                if let Some((px, py)) = prev {
                    let crosses_x0 = (px < -10 && s.x > 10) || (px > 10 && s.x < -10);
                    let in_y = py.abs() < 55 && s.y.abs() < 55;
                    if crosses_x0 && in_y {
                        crossings += 1;
                    }
                }
                prev = Some((s.x, s.y));
            }
            _ => prev = None,
        }
    }
    assert_eq!(crossings, 0, "found {} stitch segments crossing narrow hole!", crossings);
}

#[test]
fn satin_fill_spans_wall_to_wall_and_autosplits_wide() {
    let narrow = rect(-30.0, -100.0, 30.0, 100.0); // 6 mm wide x 20 mm tall
    let sp = StitchParams {
        angle_deg: 0.0,
        satin_density: 5.0,
        stitch_len: 20.0,
        pull_comp: 0.0,
        underlay: false,
        lock_stitches: false,
        ..Default::default()
    };
    let mut satin = Pattern::new("satin_col");
    generate_satin_fill(&mut satin, &[narrow.clone()], &sp);
    let mut tatami = Pattern::new("tatami_col");
    generate_tatami(&mut tatami, &[narrow], &StitchParams { row_spacing: 5.0, ..sp });

    let s_cnt = satin.stats(650.0).stitch_count;
    let t_cnt = tatami.stats(650.0).stitch_count;
    assert!(s_cnt < t_cnt, "expected wall-to-wall satin ({}) to use fewer stitches than tatami ({})", s_cnt, t_cnt);
    assert!(satin.stats(650.0).trim_count <= 2, "expected continuous satin column");

    // Wide 20 mm block must auto-split so no segment exceeds 9.5 mm (95 units).
    let wide = rect(-100.0, -50.0, 100.0, 50.0);
    let mut pw = Pattern::new("satin_wide");
    generate_satin_fill(&mut pw, &[wide], &sp);
    let mut max_seg = 0.0f64;
    let mut prev: Option<(i32, i32)> = None;
    for st in &pw.stitches {
        if st.command() == StitchCmd::Stitch {
            if let Some((px, py)) = prev {
                let d = (((st.x - px) as f64).powi(2) + ((st.y - py) as f64).powi(2)).sqrt();
                if d > max_seg {
                    max_seg = d;
                }
            }
            prev = Some((st.x, st.y));
        } else {
            prev = None;
        }
    }
    assert!(max_seg <= 95.0, "expected auto-split <= 9.5 mm, got {:.1} mm", max_seg / 10.0);
}

#[test]
fn satin_fill_on_ring_is_one_continuous_loop() {
    let n = 48;
    let ring = |r: f64| -> Vec<Point> {
        (0..n)
            .map(|k| {
                let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
                Point::new(r * a.cos(), r * a.sin())
            })
            .collect()
    };
    let mut p = Pattern::new("letter_o");
    generate_satin_fill(
        &mut p,
        &[ring(120.0), ring(60.0)],
        &StitchParams {
            satin_density: 4.2,
            pull_comp: 0.0,
            underlay: true,
            lock_stitches: true,
            ..Default::default()
        },
    );
    let st = p.stats(650.0);
    assert_eq!(st.trim_count, 1, "expected 1 continuous loop for ring O, got {} trims", st.trim_count);
    assert!(st.stitch_count > 180, "expected dense satin ring, got {}", st.stitch_count);
    // Ensure zero stitch points land inside the hole (r < 55 units = 5.5 mm).
    let hole_hits = p
        .stitches
        .iter()
        .filter(|s| s.command() == StitchCmd::Stitch && ((s.x as f64).hypot(s.y as f64)) < 55.0)
        .count();
    assert_eq!(hole_hits, 0, "found {} stitches inside O hole!", hole_hits);
}

#[test]
fn satin_fill_bisector_miters_letter_e_and_l() {
    // Letter E with tapered perspective top/bottom bars
    let letter_e = vec![
        Point::new(0.0, 0.0),
        Point::new(260.0, 60.0),
        Point::new(260.0, 150.0),
        Point::new(100.0, 120.0),
        Point::new(100.0, 200.0),
        Point::new(220.0, 200.0),
        Point::new(220.0, 290.0),
        Point::new(100.0, 290.0),
        Point::new(100.0, 370.0),
        Point::new(260.0, 340.0),
        Point::new(260.0, 430.0),
        Point::new(0.0, 500.0),
    ];
    let mut pe = Pattern::new("E");
    generate_satin_fill(&mut pe, &[letter_e], &StitchParams { satin_density: 4.2, pull_comp: 2.0, ..Default::default() });
    let se = pe.stats(650.0);
    assert_eq!(se.trim_count, 5, "expected E to split into 5 bisector-mitered segments, got {}", se.trim_count);

    // Letter L with slanted foot
    let letter_l = vec![
        Point::new(0.0, 30.0),
        Point::new(100.0, 0.0),
        Point::new(100.0, 360.0),
        Point::new(300.0, 410.0),
        Point::new(300.0, 500.0),
        Point::new(0.0, 430.0),
    ];
    let mut pl = Pattern::new("L");
    generate_satin_fill(&mut pl, &[letter_l], &StitchParams { satin_density: 4.2, pull_comp: 2.0, ..Default::default() });
    let sl = pl.stats(650.0);
    assert_eq!(sl.trim_count, 2, "expected L to split into 2 bisector-mitered segments, got {}", sl.trim_count);
}

#[test]
fn tatami_balances_short_end_stitches() {
    // 45° rotated rectangle creates every possible fractional row-end phase.
    let mut p = Pattern::new("tatami_ends");
    let rect_shape = rect(-180.0, -140.0, 180.0, 140.0);
    let sp = StitchParams {
        angle_deg: 35.0,
        row_spacing: 4.5,
        stitch_len: 28.0, // 2.8 mm target -> min_end = 1.18 mm, max_stretch = 3.5 mm
        stagger: 0.33,
        pull_comp: 0.0,
        underlay: false,
        lock_stitches: false,
        ..Default::default()
    };
    generate_tatami(&mut p, &[rect_shape], &sp);

    let mut short_hits = 0usize;
    let mut max_seg = 0.0f64;
    let mut prev: Option<(i32, i32)> = None;
    for s in &p.stitches {
        if s.command() == StitchCmd::Stitch {
            if let Some((px, py)) = prev {
                let d = (((s.x - px) as f64).powi(2) + ((s.y - py) as f64).powi(2)).sqrt();
                // Ignore tiny row-to-row travel transitions (~4.5..7.8 units) and very tip spans.
                if d > 8.5 {
                    if d < 10.0 {
                        short_hits += 1;
                    }
                    if d > max_seg {
                        max_seg = d;
                    }
                }
            }
            prev = Some((s.x, s.y));
        } else {
            prev = None;
        }
    }
    assert_eq!(short_hits, 0, "found {} short (< 1.0 mm) tatami stitches!", short_hits);
    assert!(max_seg <= 36.5, "expected max balanced tatami stitch <= 3.65 mm, got {:.2} mm", max_seg / 10.0);

    // Check every row-to-row along-stitch length at default 3.5 mm stays strictly >= 1.9 mm.
    let mut p35 = Pattern::new("tatami_range");
    let sp35 = StitchParams {
        angle_deg: 35.0,
        row_spacing: 3.6,
        stitch_len: 35.0,
        stagger: 0.33,
        pull_comp: 0.0,
        underlay: false,
        lock_stitches: true,
        ..Default::default()
    };
    generate_tatami(&mut p35, &[rect(-220.0, -150.0, 220.0, 150.0)], &sp35);
    let mut short_body = 0usize;
    let mut bind_hits = 0usize;
    let mut recent: Vec<(i32, i32)> = Vec::new();
    let mut prev35: Option<(i32, i32)> = None;
    for s in &p35.stitches {
        if s.command() == StitchCmd::Stitch {
            let hits = recent.iter().filter(|&&(px, py)| ((s.x - px) as f64).hypot((s.y - py) as f64) <= 5.5).count();
            if hits >= 3 {
                bind_hits += 1;
            }
            recent.push((s.x, s.y));
            if recent.len() > 8 {
                recent.remove(0);
            }
            if let Some((px, py)) = prev35 {
                let d = ((s.x - px) as f64).hypot((s.y - py) as f64);
                if d > 9.5 && d < 18.5 {
                    short_body += 1;
                }
            }
            prev35 = Some((s.x, s.y));
        } else {
            prev35 = None;
            recent.clear();
        }
    }
    assert!(short_body <= 2, "found {} short (0.95..1.85 mm) tatami stitches (only <=2 corner tips allowed)!", short_body);
    assert!(bind_hits <= 1, "found {} needle-binding clusters (>=4 drops in 0.55 mm)!", bind_hits);
}

#[test]
fn centerline_traces_thin_stroke_cleanly() {
    let thin_bar = rect(-100.0, -5.0, 100.0, 5.0); // 20 mm x 1.0 mm hairline
    let mut run = Pattern::new("cl_run");
    let ok = generate_centerline_stroke(&mut run, &[thin_bar.clone()], &StitchParams::default(), false);
    assert!(ok);
    let sr = run.stats(650.0);
    assert_eq!(sr.trim_count, 1, "expected 1 continuous centerline stroke, got {}", sr.trim_count);
    // Must stay near y=0 (centerline, not tracing both edges of the 1 mm box!).
    let max_y = run.stitches.iter().filter(|s| s.command() == StitchCmd::Stitch).map(|s| s.y.abs()).max().unwrap_or(0);
    assert!(max_y <= 3, "expected centerline near y=0, got max |y|={}", max_y);

    let mut bean = Pattern::new("cl_bean");
    assert!(generate_centerline_stroke(&mut bean, &[thin_bar], &StitchParams::default(), true));
    assert!(bean.stats(650.0).stitch_count > sr.stitch_count * 2, "expected triple-bean to triple passes");
}

#[test]
fn centerline_emits_crisp_mini_dot_for_tiny_circle() {
    let n = 12;
    let dot: Vec<Point> = (0..n)
        .map(|k| {
            let a = 2.0 * std::f64::consts::PI * k as f64 / n as f64;
            Point::new(5.0 * a.cos(), 5.0 * a.sin()) // 1.0 x 1.0 mm dot
        })
        .collect();
    let mut pat = Pattern::new("star_dot");
    let ok = generate_centerline_stroke(&mut pat, &[dot], &StitchParams::default(), false);
    assert!(ok, "expected tiny dot fallback to emit stitches");
    let st = pat.stats(650.0);
    assert_eq!(st.trim_count, 1, "expected 1 trim for mini dot, got {}", st.trim_count);
    assert_eq!(st.stitch_count, 4, "expected crisp 4-stitch + cross for 1.0 mm dot, got {}", st.stitch_count);
}
