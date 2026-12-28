use linstitch_core::formats::{decode, encode, Format};
use linstitch_core::ops::{color_sort_safe, merge_into, remove_zero_stitches};
use linstitch_core::pattern::{Pattern, StitchCmd, Thread};
use linstitch_core::sample::{compass_rose, solarpunk_leaf};
use linstitch_core::transform::{center_origin, flip_h, rotate_deg, scale_pattern};

#[test]
fn roundtrip_all_five_formats() {
    let orig = compass_rose();
    let orig_stats = orig.stats(650.0);
    let orig_b = orig.bounds();

    for fmt in [Format::Dst, Format::Exp, Format::Jef, Format::Pes, Format::Vp3] {
        let bytes = encode(&orig, fmt).expect("encode failed");
        assert!(!bytes.is_empty(), "{:?} encoded empty", fmt);
        let decoded = decode(&bytes, fmt, "rt").expect("decode failed");
        let st = decoded.stats(650.0);
        let b = decoded.bounds();

        assert_eq!(
            st.color_blocks, orig_stats.color_blocks,
            "{:?} color_blocks mismatch",
            fmt
        );
        assert!(
            (b.width() - orig_b.width()).abs() <= 2 && (b.height() - orig_b.height()).abs() <= 2,
            "{:?} bounds mismatch: {:?} vs {:?}",
            fmt,
            b,
            orig_b
        );
        assert!(
            (st.stitch_count as isize - orig_stats.stitch_count as isize).abs() <= 5,
            "{:?} stitch_count mismatch: {} vs {}",
            fmt,
            st.stitch_count,
            orig_stats.stitch_count
        );
    }
}

#[test]
fn vp3_preserves_exact_rgb_and_names() {
    let orig = solarpunk_leaf();
    let bytes = encode(&orig, Format::Vp3).unwrap();
    let dec = decode(&bytes, Format::Vp3, "leaf").unwrap();
    assert_eq!(dec.threads.len(), orig.threads.len());
    for (a, b) in orig.threads.iter().zip(dec.threads.iter()) {
        assert_eq!((a.r, a.g, a.b), (b.r, b.g, b.b));
        assert_eq!(a.name, b.name);
    }
}

#[test]
fn scale_up_subdivides_long_stitches() {
    let mut p = Pattern::new("line");
    p.push(0, 0, StitchCmd::Stitch);
    p.push(60, 0, StitchCmd::Stitch); // 6.0 mm stitch
    p.ensure_end();

    scale_pattern(&mut p, 2.5, 1.0, true, 5, 70); // 15.0 mm -> should subdivide
    let st = p.stats(650.0);
    assert!(st.stitch_count >= 4, "expected subdivision, got {}", st.stitch_count);
    assert_eq!(p.bounds().width(), 150);
}

#[test]
fn scale_down_prunes_micro_stitches() {
    let mut p = Pattern::new("dense");
    for i in 0..=20 {
        p.push(i * 10, 0, StitchCmd::Stitch);
    }
    p.ensure_end();
    let before = p.stats(650.0).stitch_count;
    scale_pattern(&mut p, 0.25, 0.25, true, 5, 70);
    let after = p.stats(650.0).stitch_count;
    assert!(after < before, "expected micro-stitch pruning: {} vs {}", after, before);
    assert!(after >= 2);
}

#[test]
fn color_sort_respects_overlap() {
    // Disjoint red blocks separated by green should merge (1 change eliminated).
    let mut p = Pattern::new("disjoint");
    p.add_thread(Thread::rgb(255, 0, 0));
    p.add_thread(Thread::rgb(0, 255, 0));
    p.add_thread(Thread::rgb(255, 0, 0));
    p.push(0, 0, StitchCmd::Stitch);
    p.push(50, 0, StitchCmd::Stitch);
    p.push(50, 0, StitchCmd::ColorChange);
    p.push(200, 200, StitchCmd::Jump);
    p.push(200, 200, StitchCmd::Stitch);
    p.push(250, 200, StitchCmd::Stitch);
    p.push(250, 200, StitchCmd::ColorChange);
    p.push(400, 0, StitchCmd::Jump);
    p.push(400, 0, StitchCmd::Stitch);
    p.push(450, 0, StitchCmd::Stitch);
    p.ensure_end();
    assert_eq!(color_sort_safe(&mut p), 1);
    assert_eq!(p.count_color_blocks(), 2);

    // Overlapping red-green-red must NOT reorder.
    let mut q = Pattern::new("overlap");
    q.add_thread(Thread::rgb(255, 0, 0));
    q.add_thread(Thread::rgb(0, 255, 0));
    q.add_thread(Thread::rgb(255, 0, 0));
    q.push(0, 0, StitchCmd::Stitch);
    q.push(100, 100, StitchCmd::Stitch);
    q.push(100, 100, StitchCmd::ColorChange);
    q.push(20, 20, StitchCmd::Stitch);
    q.push(80, 80, StitchCmd::Stitch);
    q.push(80, 80, StitchCmd::ColorChange);
    q.push(10, 10, StitchCmd::Stitch);
    q.push(90, 90, StitchCmd::Stitch);
    q.ensure_end();
    assert_eq!(color_sort_safe(&mut q), 0);
    assert_eq!(q.count_color_blocks(), 3);
}

#[test]
fn merge_and_transforms_work() {
    let mut a = compass_rose();
    let mut b = solarpunk_leaf();
    let blocks_a = a.count_color_blocks();
    let blocks_b = b.count_color_blocks();
    rotate_deg(&mut b, 90.0);
    flip_h(&mut b);
    center_origin(&mut b);
    merge_into(&mut a, &b);
    assert_eq!(a.count_color_blocks(), blocks_a + blocks_b);

    a.push(0, 0, StitchCmd::Stitch);
    a.push(0, 0, StitchCmd::Stitch);
    assert!(remove_zero_stitches(&mut a) >= 1);
}

#[test]
fn merge_same_color_layers_avoids_extra_color_changes() {
    let mut a = Pattern::new("base");
    a.add_thread(Thread::rgb(37, 68, 114));
    a.push(0, 0, StitchCmd::Stitch);
    a.push(100, 0, StitchCmd::Stitch);
    a.ensure_end();

    for x in [200, 300, 400] {
        let mut s = Pattern::new("star");
        s.add_thread(Thread::rgb(255, 255, 255));
        s.push(x, 0, StitchCmd::Stitch);
        s.push(x + 10, 10, StitchCmd::Stitch);
        s.ensure_end();
        merge_into(&mut a, &s);
    }

    assert_eq!(a.count_color_blocks(), 2, "expected 1 color change (blue -> white), got {}", a.count_color_blocks());
    assert_eq!(a.threads.len(), 2);
}

#[test]
fn dst_trim_emits_three_consecutive_jumps() {
    let mut p = Pattern::new("trim_test");
    p.add_thread(Thread::rgb(255, 255, 255));
    p.push(0, 0, StitchCmd::Stitch);
    p.push(20, 0, StitchCmd::Stitch);
    p.push(20, 0, StitchCmd::Trim);
    p.push(100, 0, StitchCmd::Jump);
    p.push(100, 0, StitchCmd::Stitch);
    p.push(120, 0, StitchCmd::Stitch);
    p.ensure_end();

    let bytes = encode(&p, Format::Dst).unwrap();
    let body = &bytes[512..];
    let trim_seq = [0x00, 0x00, 0x83, 0x00, 0x00, 0x83, 0x00, 0x00, 0x83];
    assert!(
        body.windows(trim_seq.len()).any(|w| w == trim_seq),
        "expected 3 consecutive 00 00 83 trim records in DST body"
    );
}
