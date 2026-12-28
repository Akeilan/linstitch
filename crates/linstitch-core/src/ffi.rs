//! Clean C ABI bindings (`extern "C"`) for loading `liblinstitch_core.so` from Python `ctypes`.

use crate::digitize::{
    basting_box, generate_applique, generate_bean, generate_running, generate_satin,
    generate_satin_fill, generate_tatami, Point, StitchParams,
};
use crate::satin_col::generate_centerline_stroke;
use crate::formats::{read_file, write_file};
use crate::ops::{color_sort_safe, merge_into, remove_zero_stitches};
use crate::pattern::{Pattern, PatternStats, Stitch, StitchCmd, Thread};
use crate::sample::{compass_rose, solarpunk_leaf};
use crate::transform::{center_origin, flip_h, flip_v, rotate_deg, scale_pattern, translate};
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_double, c_int};
use std::path::Path;

#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct CStats {
    pub stitch_count: usize,
    pub jump_count: usize,
    pub trim_count: usize,
    pub color_changes: usize,
    pub color_blocks: usize,
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub est_seconds: f64,
}

impl From<PatternStats> for CStats {
    fn from(s: PatternStats) -> Self {
        Self {
            stitch_count: s.stitch_count,
            jump_count: s.jump_count,
            trim_count: s.trim_count,
            color_changes: s.color_changes,
            color_blocks: s.color_blocks,
            min_x: s.min_x,
            min_y: s.min_y,
            max_x: s.max_x,
            max_y: s.max_y,
            est_seconds: s.est_seconds,
        }
    }
}

unsafe fn str_from_c<'a>(p: *const c_char) -> Option<&'a str> {
    if p.is_null() {
        return None;
    }
    CStr::from_ptr(p).to_str().ok()
}

fn copy_cstr(s: &str, out: *mut c_char, cap: usize) {
    if out.is_null() || cap == 0 {
        return;
    }
    let bytes = s.as_bytes();
    let n = bytes.len().min(cap - 1);
    unsafe {
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), out as *mut u8, n);
        *out.add(n) = 0;
    }
}

thread_local! {
    static LAST_ERR: std::cell::RefCell<Option<CString>> = const { std::cell::RefCell::new(None) };
}

fn set_err(msg: String) {
    LAST_ERR.with(|e| {
        *e.borrow_mut() = CString::new(msg.replace('\0', " ")).ok();
    });
}

#[no_mangle]
pub extern "C" fn ls_last_error() -> *const c_char {
    LAST_ERR.with(|e| {
        e.borrow()
            .as_ref()
            .map(|c| c.as_ptr())
            .unwrap_or(std::ptr::null())
    })
}

#[no_mangle]
pub extern "C" fn ls_pattern_new(name: *const c_char) -> *mut Pattern {
    let nm = unsafe { str_from_c(name) }.unwrap_or("Untitled");
    Box::into_raw(Box::new(Pattern::new(nm)))
}

#[no_mangle]
pub extern "C" fn ls_pattern_sample(kind: c_int) -> *mut Pattern {
    let p = match kind {
        1 => solarpunk_leaf(),
        _ => compass_rose(),
    };
    Box::into_raw(Box::new(p))
}

#[no_mangle]
pub extern "C" fn ls_pattern_clone(ptr: *const Pattern) -> *mut Pattern {
    if ptr.is_null() {
        return std::ptr::null_mut();
    }
    let p = unsafe { &*ptr };
    Box::into_raw(Box::new(p.clone()))
}

#[no_mangle]
pub extern "C" fn ls_pattern_free(ptr: *mut Pattern) {
    if !ptr.is_null() {
        unsafe {
            drop(Box::from_raw(ptr));
        }
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_load(path: *const c_char) -> *mut Pattern {
    let Some(ps) = (unsafe { str_from_c(path) }) else {
        set_err("Invalid path".into());
        return std::ptr::null_mut();
    };
    match read_file(Path::new(ps)) {
        Ok(p) => Box::into_raw(Box::new(p)),
        Err(e) => {
            set_err(e);
            std::ptr::null_mut()
        }
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_save(ptr: *const Pattern, path: *const c_char) -> c_int {
    if ptr.is_null() {
        set_err("Null pattern".into());
        return -1;
    }
    let Some(ps) = (unsafe { str_from_c(path) }) else {
        set_err("Invalid path".into());
        return -1;
    };
    let pat = unsafe { &*ptr };
    match write_file(pat, Path::new(ps)) {
        Ok(()) => 0,
        Err(e) => {
            set_err(e);
            -1
        }
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_get_name(ptr: *const Pattern, out: *mut c_char, cap: usize) {
    if ptr.is_null() {
        copy_cstr("", out, cap);
        return;
    }
    copy_cstr(&unsafe { &*ptr }.name, out, cap);
}

#[no_mangle]
pub extern "C" fn ls_pattern_set_name(ptr: *mut Pattern, name: *const c_char) {
    if ptr.is_null() {
        return;
    }
    if let Some(nm) = unsafe { str_from_c(name) } {
        unsafe { &mut *ptr }.name = nm.to_string();
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_stats(ptr: *const Pattern, spm: c_double) -> CStats {
    if ptr.is_null() {
        return CStats::default();
    }
    unsafe { &*ptr }.stats(spm).into()
}

#[no_mangle]
pub extern "C" fn ls_pattern_stitch_count(ptr: *const Pattern) -> usize {
    if ptr.is_null() {
        return 0;
    }
    unsafe { &*ptr }.stitches.len()
}

#[no_mangle]
pub extern "C" fn ls_pattern_copy_stitches(ptr: *const Pattern, out: *mut Stitch, cap: usize) -> usize {
    if ptr.is_null() || out.is_null() || cap == 0 {
        return 0;
    }
    let pat = unsafe { &*ptr };
    let n = pat.stitches.len().min(cap);
    unsafe {
        std::ptr::copy_nonoverlapping(pat.stitches.as_ptr(), out, n);
    }
    n
}

#[no_mangle]
pub extern "C" fn ls_pattern_set_stitches(ptr: *mut Pattern, data: *const Stitch, len: usize) {
    if ptr.is_null() {
        return;
    }
    let pat = unsafe { &mut *ptr };
    pat.stitches.clear();
    if !data.is_null() && len > 0 {
        let slice = unsafe { std::slice::from_raw_parts(data, len) };
        pat.stitches.extend_from_slice(slice);
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_push_stitch(ptr: *mut Pattern, x: i32, y: i32, cmd: u8) {
    if ptr.is_null() {
        return;
    }
    unsafe { &mut *ptr }.push(x, y, StitchCmd::from_u8(cmd));
}

#[no_mangle]
pub extern "C" fn ls_pattern_thread_count(ptr: *const Pattern) -> usize {
    if ptr.is_null() {
        return 0;
    }
    let pat = unsafe { &*ptr };
    pat.threads.len().max(pat.count_color_blocks())
}

#[no_mangle]
pub extern "C" fn ls_pattern_get_thread(
    ptr: *const Pattern,
    idx: usize,
    r: *mut u8,
    g: *mut u8,
    b: *mut u8,
    name_out: *mut c_char,
    name_cap: usize,
    brand_out: *mut c_char,
    brand_cap: usize,
    code_out: *mut c_char,
    code_cap: usize,
) {
    if ptr.is_null() {
        return;
    }
    let t = unsafe { &*ptr }.thread_for_block(idx);
    unsafe {
        if !r.is_null() { *r = t.r; }
        if !g.is_null() { *g = t.g; }
        if !b.is_null() { *b = t.b; }
    }
    copy_cstr(&t.name, name_out, name_cap);
    copy_cstr(&t.brand, brand_out, brand_cap);
    copy_cstr(&t.code, code_out, code_cap);
}

#[no_mangle]
pub extern "C" fn ls_pattern_set_thread(
    ptr: *mut Pattern,
    idx: usize,
    r: u8,
    g: u8,
    b: u8,
    name: *const c_char,
    brand: *const c_char,
    code: *const c_char,
) {
    if ptr.is_null() {
        return;
    }
    let pat = unsafe { &mut *ptr };
    while pat.threads.len() <= idx {
        let i = pat.threads.len();
        pat.threads.push(crate::palette::default_cycle_color(i));
    }
    let nm = unsafe { str_from_c(name) }.unwrap_or("");
    let br = unsafe { str_from_c(brand) }.unwrap_or("Generic");
    let cd = unsafe { str_from_c(code) }.unwrap_or("");
    pat.threads[idx] = Thread::new(r, g, b, nm, br, cd);
}

#[no_mangle]
pub extern "C" fn ls_pattern_clear_threads(ptr: *mut Pattern) {
    if !ptr.is_null() {
        unsafe { &mut *ptr }.threads.clear();
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_translate(ptr: *mut Pattern, dx: i32, dy: i32) {
    if !ptr.is_null() {
        translate(unsafe { &mut *ptr }, dx, dy);
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_center(ptr: *mut Pattern) {
    if !ptr.is_null() {
        center_origin(unsafe { &mut *ptr });
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_rotate(ptr: *mut Pattern, deg: c_double) {
    if !ptr.is_null() {
        rotate_deg(unsafe { &mut *ptr }, deg);
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_flip_h(ptr: *mut Pattern) {
    if !ptr.is_null() {
        flip_h(unsafe { &mut *ptr });
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_flip_v(ptr: *mut Pattern) {
    if !ptr.is_null() {
        flip_v(unsafe { &mut *ptr });
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_scale(
    ptr: *mut Pattern,
    sx: c_double,
    sy: c_double,
    recalc: c_int,
    min_len: i32,
    max_len: i32,
) {
    if !ptr.is_null() {
        scale_pattern(unsafe { &mut *ptr }, sx, sy, recalc != 0, min_len, max_len);
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_merge(dst: *mut Pattern, src: *const Pattern) {
    if !dst.is_null() && !src.is_null() {
        merge_into(unsafe { &mut *dst }, unsafe { &*src });
    }
}

#[no_mangle]
pub extern "C" fn ls_pattern_color_sort(ptr: *mut Pattern) -> usize {
    if ptr.is_null() {
        return 0;
    }
    color_sort_safe(unsafe { &mut *ptr })
}

#[no_mangle]
pub extern "C" fn ls_pattern_remove_zero_stitches(ptr: *mut Pattern) -> usize {
    if ptr.is_null() {
        return 0;
    }
    remove_zero_stitches(unsafe { &mut *ptr })
}

// ---- v0.2 Digitizing / Stitch Generator C ABI ----

#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct CStitchParams {
    pub stitch_len: f64,
    pub row_spacing: f64,
    pub angle_deg: f64,
    pub stagger: f64,
    pub satin_width: f64,
    pub satin_density: f64,
    pub pull_comp: f64,
    pub underlay: c_int,
    pub lock_stitches: c_int,
}

impl From<CStitchParams> for StitchParams {
    fn from(c: CStitchParams) -> Self {
        Self {
            stitch_len: c.stitch_len,
            row_spacing: c.row_spacing,
            angle_deg: c.angle_deg,
            stagger: c.stagger,
            satin_width: c.satin_width,
            satin_density: c.satin_density,
            pull_comp: c.pull_comp,
            underlay: c.underlay != 0,
            lock_stitches: c.lock_stitches != 0,
        }
    }
}

unsafe fn read_points(xs: *const f64, ys: *const f64, len: usize) -> Vec<Point> {
    if xs.is_null() || ys.is_null() || len == 0 {
        return Vec::new();
    }
    let sx = std::slice::from_raw_parts(xs, len);
    let sy = std::slice::from_raw_parts(ys, len);
    (0..len).map(|i| Point::new(sx[i], sy[i])).collect()
}

/// mode: 0 = running, 1 = triple-bean, 2 = satin
#[no_mangle]
pub extern "C" fn ls_gen_stroke(
    ptr: *mut Pattern,
    xs: *const f64,
    ys: *const f64,
    len: usize,
    closed: c_int,
    mode: c_int,
    params: CStitchParams,
) {
    if ptr.is_null() || len < 2 {
        return;
    }
    let pat = unsafe { &mut *ptr };
    let pts = unsafe { read_points(xs, ys, len) };
    let sp: StitchParams = params.into();
    match mode {
        1 => generate_bean(pat, &pts, closed != 0, &sp),
        2 => generate_satin(pat, &pts, closed != 0, &sp),
        _ => generate_running(pat, &pts, closed != 0, &sp),
    }
    pat.ensure_end();
}

/// Generates a tatami fill across `ring_count` closed rings (outer + optional holes).
/// `ring_lens` holds vertex count of each ring; `xs`/`ys` are concatenated flat arrays.
#[no_mangle]
pub extern "C" fn ls_gen_tatami(
    ptr: *mut Pattern,
    xs: *const f64,
    ys: *const f64,
    ring_lens: *const usize,
    ring_count: usize,
    params: CStitchParams,
) {
    if ptr.is_null() || xs.is_null() || ys.is_null() || ring_lens.is_null() || ring_count == 0 {
        return;
    }
    let pat = unsafe { &mut *ptr };
    let lens = unsafe { std::slice::from_raw_parts(ring_lens, ring_count) };
    let Some(total) = lens.iter().try_fold(0usize, |acc, &rl| acc.checked_add(rl)) else {
        return;
    };
    let all = unsafe { read_points(xs, ys, total) };
    let mut rings = Vec::with_capacity(ring_count);
    let mut off = 0usize;
    for &rl in lens {
        if rl >= 3 {
            rings.push(all[off..off + rl].to_vec());
        }
        off += rl;
    }
    generate_tatami(pat, &rings, &params.into());
    pat.ensure_end();
}

/// Generates a wall-to-wall satin fill (with 9.0 mm auto-split) across `ring_count` closed rings.
#[no_mangle]
pub extern "C" fn ls_gen_satin_fill(
    ptr: *mut Pattern,
    xs: *const f64,
    ys: *const f64,
    ring_lens: *const usize,
    ring_count: usize,
    params: CStitchParams,
) {
    if ptr.is_null() || xs.is_null() || ys.is_null() || ring_lens.is_null() || ring_count == 0 {
        return;
    }
    let pat = unsafe { &mut *ptr };
    let lens = unsafe { std::slice::from_raw_parts(ring_lens, ring_count) };
    let Some(total) = lens.iter().try_fold(0usize, |acc, &rl| acc.checked_add(rl)) else {
        return;
    };
    let all = unsafe { read_points(xs, ys, total) };
    let mut rings = Vec::with_capacity(ring_count);
    let mut off = 0usize;
    for &rl in lens {
        if rl >= 3 {
            rings.push(all[off..off + rl].to_vec());
        }
        off += rl;
    }
    generate_satin_fill(pat, &rings, &params.into());
    pat.ensure_end();
}

/// Generates a crisp centerline Running (`triple_bean = 0`) or Triple-Bean (`triple_bean = 1`)
/// stitch down the skeleton of fine ink lines or small lettering.
#[no_mangle]
pub extern "C" fn ls_gen_centerline(
    ptr: *mut Pattern,
    xs: *const f64,
    ys: *const f64,
    ring_lens: *const usize,
    ring_count: usize,
    triple_bean: c_int,
    params: CStitchParams,
) {
    if ptr.is_null() || xs.is_null() || ys.is_null() || ring_lens.is_null() || ring_count == 0 {
        return;
    }
    let pat = unsafe { &mut *ptr };
    let lens = unsafe { std::slice::from_raw_parts(ring_lens, ring_count) };
    let Some(total) = lens.iter().try_fold(0usize, |acc, &rl| acc.checked_add(rl)) else {
        return;
    };
    let all = unsafe { read_points(xs, ys, total) };
    let mut rings = Vec::with_capacity(ring_count);
    let mut off = 0usize;
    for &rl in lens {
        if rl >= 3 {
            rings.push(all[off..off + rl].to_vec());
        }
        off += rl;
    }
    generate_centerline_stroke(pat, &rings, &params.into(), triple_bean != 0);
    pat.ensure_end();
}

#[no_mangle]
pub extern "C" fn ls_gen_applique(
    ptr: *mut Pattern,
    xs: *const f64,
    ys: *const f64,
    len: usize,
    r: u8,
    g: u8,
    b: u8,
    params: CStitchParams,
) {
    if ptr.is_null() || len < 3 {
        return;
    }
    let pat = unsafe { &mut *ptr };
    let pts = unsafe { read_points(xs, ys, len) };
    generate_applique(pat, &pts, Thread::new(r, g, b, "Appliqué", "LinStitch", "APP"), &params.into());
}

#[no_mangle]
pub extern "C" fn ls_gen_basting_box(
    margin: i32,
    stitch_len: f64,
    width: i32,
    height: i32,
    cx: i32,
    cy: i32,
) -> *mut Pattern {
    Box::into_raw(Box::new(basting_box(margin, stitch_len, width, height, cx, cy)))
}
