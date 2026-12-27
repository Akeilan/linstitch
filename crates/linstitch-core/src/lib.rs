//! LinStitch core library: clean-room embroidery stitch engine & multi-format codecs.

pub mod digitize;
pub mod poly_satin;
pub mod satin_col;
pub mod ffi;
pub mod formats;
pub mod ops;
pub mod palette;
pub mod pattern;
pub mod sample;
pub mod transform;

pub use formats::{decode, encode, read_file, write_file, Format};
pub use pattern::{Bounds, Pattern, PatternStats, Stitch, StitchCmd, Thread};
