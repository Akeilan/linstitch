//! Core embroidery stitch intermediate representation.
//!
//! Coordinates are integer tenths of a millimeter (`0.1 mm`):
//! 10 units = 1 mm, +X right, +Y down (screen space).

#[repr(u8)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StitchCmd {
    Stitch = 0,
    Jump = 1,
    Trim = 2,
    ColorChange = 3,
    Stop = 4,
    End = 5,
}

impl StitchCmd {
    pub fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Stitch,
            1 => Self::Jump,
            2 => Self::Trim,
            3 => Self::ColorChange,
            4 => Self::Stop,
            5 => Self::End,
            _ => Self::Stitch,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stitch {
    pub x: i32,
    pub y: i32,
    pub cmd: u8,
}

impl Stitch {
    pub fn new(x: i32, y: i32, cmd: StitchCmd) -> Self {
        Self { x, y, cmd: cmd as u8 }
    }

    pub fn command(&self) -> StitchCmd {
        StitchCmd::from_u8(self.cmd)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thread {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub name: String,
    pub brand: String,
    pub code: String,
}

impl Thread {
    pub fn new(r: u8, g: u8, b: u8, name: &str, brand: &str, code: &str) -> Self {
        Self {
            r,
            g,
            b,
            name: name.to_string(),
            brand: brand.to_string(),
            code: code.to_string(),
        }
    }

    pub fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::new(r, g, b, "", "Generic", "")
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bounds {
    pub min_x: i32,
    pub min_y: i32,
    pub max_x: i32,
    pub max_y: i32,
}

impl Bounds {
    pub fn width(&self) -> i32 {
        (self.max_x - self.min_x).max(0)
    }
    pub fn height(&self) -> i32 {
        (self.max_y - self.min_y).max(0)
    }
    pub fn center(&self) -> (f64, f64) {
        (
            (self.min_x as f64 + self.max_x as f64) * 0.5,
            (self.min_y as f64 + self.max_y as f64) * 0.5,
        )
    }
    pub fn intersects(&self, other: &Bounds) -> bool {
        self.min_x <= other.max_x
            && self.max_x >= other.min_x
            && self.min_y <= other.max_y
            && self.max_y >= other.min_y
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct PatternStats {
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

#[derive(Clone, Debug)]
pub struct Pattern {
    pub name: String,
    pub threads: Vec<Thread>,
    pub stitches: Vec<Stitch>,
}

impl Pattern {
    pub fn new(name: &str) -> Self {
        Self {
            name: name.to_string(),
            threads: Vec::new(),
            stitches: Vec::new(),
        }
    }

    pub fn add_thread(&mut self, t: Thread) {
        self.threads.push(t);
    }

    pub fn push(&mut self, x: i32, y: i32, cmd: StitchCmd) {
        self.stitches.push(Stitch::new(x, y, cmd));
    }

    pub fn ensure_end(&mut self) {
        if self.stitches.last().map(|s| s.command()) != Some(StitchCmd::End) {
            let (x, y) = self.stitches.last().map(|s| (s.x, s.y)).unwrap_or((0, 0));
            self.push(x, y, StitchCmd::End);
        }
    }

    pub fn thread_for_block(&self, idx: usize) -> Thread {
        if self.threads.is_empty() {
            return crate::palette::default_cycle_color(idx);
        }
        self.threads
            .get(idx)
            .cloned()
            .unwrap_or_else(|| crate::palette::default_cycle_color(idx))
    }

    /// Ensures `threads` has at least as many entries as color blocks.
    pub fn pad_threads(&mut self) {
        let blocks = self.count_color_blocks();
        while self.threads.len() < blocks {
            let i = self.threads.len();
            self.threads.push(crate::palette::default_cycle_color(i));
        }
    }

    pub fn count_color_blocks(&self) -> usize {
        let mut blocks = 0usize;
        let mut in_block = false;
        for s in &self.stitches {
            match s.command() {
                StitchCmd::Stitch => {
                    if !in_block {
                        blocks += 1;
                        in_block = true;
                    }
                }
                StitchCmd::ColorChange => {
                    in_block = false;
                }
                _ => {}
            }
        }
        if blocks == 0 && !self.threads.is_empty() {
            1
        } else {
            blocks
        }
    }

    pub fn bounds(&self) -> Bounds {
        let mut found = false;
        let mut b = Bounds {
            min_x: 0,
            min_y: 0,
            max_x: 0,
            max_y: 0,
        };
        for s in &self.stitches {
            if s.command() == StitchCmd::Stitch {
                if !found {
                    b = Bounds {
                        min_x: s.x,
                        min_y: s.y,
                        max_x: s.x,
                        max_y: s.y,
                    };
                    found = true;
                } else {
                    if s.x < b.min_x {
                        b.min_x = s.x;
                    }
                    if s.y < b.min_y {
                        b.min_y = s.y;
                    }
                    if s.x > b.max_x {
                        b.max_x = s.x;
                    }
                    if s.y > b.max_y {
                        b.max_y = s.y;
                    }
                }
            }
        }
        b
    }

    pub fn stats(&self, stitches_per_min: f64) -> PatternStats {
        let spm = if stitches_per_min > 50.0 {
            stitches_per_min
        } else {
            650.0
        };
        let b = self.bounds();
        let mut st = PatternStats {
            min_x: b.min_x,
            min_y: b.min_y,
            max_x: b.max_x,
            max_y: b.max_y,
            color_blocks: self.count_color_blocks(),
            ..Default::default()
        };
        for s in &self.stitches {
            match s.command() {
                StitchCmd::Stitch => st.stitch_count += 1,
                StitchCmd::Jump => st.jump_count += 1,
                StitchCmd::Trim => st.trim_count += 1,
                StitchCmd::ColorChange => st.color_changes += 1,
                _ => {}
            }
        }
        let sew_sec = (st.stitch_count as f64 / spm) * 60.0;
        let jump_sec = st.jump_count as f64 * 0.4;
        let trim_sec = st.trim_count as f64 * 3.0;
        let change_sec = st.color_changes as f64 * 8.0;
        st.est_seconds = sew_sec + jump_sec + trim_sec + change_sec;
        st
    }
}
