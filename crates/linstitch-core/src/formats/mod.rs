//! Clean-room embroidery binary format dispatch.

pub mod dst;
pub mod exp;
pub mod jef;
pub mod pes;
pub mod vp3;

use crate::pattern::Pattern;
use std::path::Path;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Dst,
    Exp,
    Jef,
    Pes,
    Vp3,
}

impl Format {
    pub fn from_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Self::from_ext(&ext)
    }

    pub fn from_ext(ext: &str) -> Option<Self> {
        match ext.trim_start_matches('.').to_ascii_lowercase().as_str() {
            "dst" => Some(Self::Dst),
            "exp" => Some(Self::Exp),
            "jef" => Some(Self::Jef),
            "pes" | "pec" => Some(Self::Pes),
            "vp3" => Some(Self::Vp3),
            _ => None,
        }
    }

    pub fn extension(&self) -> &'static str {
        match self {
            Self::Dst => "dst",
            Self::Exp => "exp",
            Self::Jef => "jef",
            Self::Pes => "pes",
            Self::Vp3 => "vp3",
        }
    }
}

pub fn decode(data: &[u8], fmt: Format, name: &str) -> Result<Pattern, String> {
    match fmt {
        Format::Dst => dst::read(data, name),
        Format::Exp => exp::read(data, name),
        Format::Jef => jef::read(data, name),
        Format::Pes => pes::read(data, name),
        Format::Vp3 => vp3::read(data, name),
    }
}

pub fn encode(pat: &Pattern, fmt: Format) -> Result<Vec<u8>, String> {
    match fmt {
        Format::Dst => dst::write(pat),
        Format::Exp => exp::write(pat),
        Format::Jef => jef::write(pat),
        Format::Pes => pes::write(pat),
        Format::Vp3 => vp3::write(pat),
    }
}

pub fn read_file(path: &Path) -> Result<Pattern, String> {
    let fmt = Format::from_path(path)
        .ok_or_else(|| format!("Unsupported format: {}", path.display()))?;
    let data = std::fs::read(path).map_err(|e| format!("Failed to read {}: {}", path.display(), e))?;
    let name = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Design");
    decode(&data, fmt, name)
}

pub fn write_file(pat: &Pattern, path: &Path) -> Result<(), String> {
    let fmt = Format::from_path(path)
        .ok_or_else(|| format!("Unsupported format: {}", path.display()))?;
    let bytes = encode(pat, fmt)?;
    std::fs::write(path, bytes).map_err(|e| format!("Failed to write {}: {}", path.display(), e))
}
