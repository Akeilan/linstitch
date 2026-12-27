//! Clean-room thread color palettes and nearest-color matching.
//!
//! Includes standard Brother/PEC 64-color indices and a compact Janome/JEF index table.

use crate::pattern::Thread;

pub fn default_cycle_color(index: usize) -> Thread {
    const CYCLE: &[(u8, u8, u8, &str)] = &[
        (36, 114, 180, "Ocean Blue"),
        (220, 74, 62, "Crimson"),
        (58, 168, 102, "Meadow Green"),
        (236, 182, 52, "Sunburst Gold"),
        (132, 88, 186, "Iris Purple"),
        (238, 128, 48, "Amber Orange"),
        (38, 182, 178, "Teal"),
        (226, 98, 148, "Rose"),
    ];
    let (r, g, b, name) = CYCLE[index % CYCLE.len()];
    Thread::new(r, g, b, name, "LinStitch", &format!("LS{:02}", index % CYCLE.len() + 1))
}

/// Standard 64-color Brother PEC/PES palette (indices 1..=64; 0 maps to index 1 fallback).
pub const PEC_COLORS: &[(u8, u8, u8, &str)] = &[
    (0, 0, 0, "Unknown"),
    (14, 31, 124, "Prussian Blue"),
    (10, 85, 163, "Blue"),
    (0, 135, 119, "Teal Green"),
    (75, 107, 175, "Cornflower Blue"),
    (237, 23, 31, "Red"),
    (209, 92, 0, "Reddish Brown"),
    (145, 54, 151, "Magenta"),
    (228, 154, 203, "Light Lilac"),
    (145, 95, 172, "Lilac"),
    (158, 214, 125, "Mint Green"),
    (232, 169, 0, "Deep Gold"),
    (254, 186, 53, "Orange"),
    (255, 255, 0, "Yellow"),
    (112, 188, 31, "Lime Green"),
    (186, 152, 0, "Brass"),
    (168, 168, 168, "Silver"),
    (125, 111, 0, "Russet Brown"),
    (255, 255, 179, "Cream Brown"),
    (79, 85, 86, "Pewter"),
    (0, 0, 0, "Black"),
    (11, 61, 145, "Ultramarine"),
    (119, 1, 118, "Royal Purple"),
    (41, 49, 51, "Dark Gray"),
    (42, 19, 1, "Dark Brown"),
    (246, 74, 138, "Deep Rose"),
    (178, 118, 36, "Light Brown"),
    (252, 187, 197, "Salmon Pink"),
    (254, 55, 15, "Vermillion"),
    (240, 240, 240, "White"),
    (106, 28, 138, "Violet"),
    (168, 221, 196, "Seacrest"),
    (37, 132, 187, "Sky Blue"),
    (254, 179, 67, "Pumpkin"),
    (255, 243, 107, "Cream Yellow"),
    (208, 166, 96, "Khaki"),
    (209, 84, 0, "Clay Brown"),
    (102, 186, 73, "Leaf Green"),
    (19, 74, 70, "Peacock Blue"),
    (135, 135, 135, "Gray"),
    (216, 204, 198, "Warm Gray"),
    (67, 86, 7, "Dark Olive"),
    (253, 217, 222, "Flesh Pink"),
    (249, 147, 188, "Pink"),
    (0, 56, 34, "Deep Green"),
    (178, 175, 212, "Lavender"),
    (104, 106, 176, "Wisteria Violet"),
    (239, 227, 185, "Beige"),
    (247, 56, 102, "Carmine"),
    (181, 75, 100, "Amber Red"),
    (19, 43, 26, "Olive Green"),
    (199, 1, 86, "Dark Fuchsia"),
    (254, 158, 50, "Tangerine"),
    (168, 222, 235, "Light Blue"),
    (0, 103, 62, "Emerald Green"),
    (78, 41, 144, "Purple"),
    (47, 126, 32, "Moss Green"),
    (255, 204, 204, "Flesh"),
    (255, 217, 17, "Harvest Gold"),
    (9, 91, 166, "Electric Blue"),
    (240, 249, 112, "Lemon Yellow"),
    (227, 243, 91, "Fresh Green"),
    (255, 153, 0, "Orange Gold"),
    (255, 240, 141, "Cream"),
    (255, 200, 200, "Baby Pink"),
];

/// Compact Janome JEF palette indices (common codes 1..=78 subset mapped to RGB).
pub const JEF_COLORS: &[(u8, u8, u8, &str)] = &[
    (0, 0, 0, "Unknown"),
    (0, 0, 0, "Black"),
    (255, 255, 255, "White"),
    (255, 255, 23, "Yellow"),
    (250, 160, 96, "Orange"),
    (92, 118, 73, "Olive Green"),
    (64, 192, 48, "Green"),
    (101, 194, 200, "Sky"),
    (172, 128, 190, "Purple"),
    (245, 188, 203, "Pink"),
    (255, 0, 0, "Red"),
    (192, 128, 0, "Brown"),
    (0, 0, 240, "Blue"),
    (228, 195, 93, "Gold"),
    (165, 42, 42, "Dark Brown"),
    (213, 176, 212, "Pale Violet"),
    (252, 242, 148, "Pale Yellow"),
    (240, 208, 192, "Pale Pink"),
    (255, 192, 0, "Peach"),
    (201, 164, 128, "Beige"),
    (155, 61, 75, "Wine Red"),
    (160, 184, 204, "Pale Sky"),
    (127, 194, 28, "Yellow Green"),
    (185, 185, 185, "Silver Grey"),
    (160, 160, 160, "Grey"),
    (152, 214, 189, "Pale Aqua"),
    (184, 240, 240, "Baby Blue"),
    (54, 139, 160, "Powder Blue"),
    (79, 131, 171, "Bright Blue"),
    (56, 106, 145, "Slate Blue"),
    (0, 32, 107, "Navy"),
    (229, 197, 202, "Dusty Rose"),
    (249, 103, 107, "Coral"),
    (227, 49, 31, "Salmon"),
    (226, 161, 136, "Rust"),
    (181, 148, 116, "Cinnamon"),
    (228, 207, 153, "Tan"),
    (225, 203, 0, "Honey Gold"),
    (225, 173, 0, "Marigold"),
    (195, 0, 126, "Magenta"),
    (128, 0, 75, "Plum"),
    (160, 96, 176, "Violet"),
    (192, 64, 32, "Vermillion"),
    (202, 224, 192, "Pale Green"),
    (137, 152, 86, "Moss Green"),
    (0, 170, 0, "Emerald"),
    (33, 138, 33, "Forest Green"),
    (93, 174, 148, "Sea Green"),
    (76, 191, 143, "Mint"),
    (0, 119, 114, "Teal"),
    (112, 112, 112, "Charcoal"),
];

pub fn pec_color(index: u8) -> Thread {
    let i = index as usize;
    let (r, g, b, name) = if i > 0 && i < PEC_COLORS.len() {
        PEC_COLORS[i]
    } else {
        PEC_COLORS[1]
    };
    Thread::new(r, g, b, name, "Brother/PEC", &format!("{:02}", i.min(64)))
}

pub fn jef_color(index: u32) -> Thread {
    let i = index as usize;
    let (r, g, b, name) = if i > 0 && i < JEF_COLORS.len() {
        JEF_COLORS[i]
    } else {
        let idx = 1 + (i % (JEF_COLORS.len() - 1));
        JEF_COLORS[idx]
    };
    Thread::new(r, g, b, name, "Janome/JEF", &format!("{:02}", i))
}

fn color_dist_sq(r1: u8, g1: u8, b1: u8, r2: u8, g2: u8, b2: u8) -> u32 {
    // Weighted Euclidean distance (approximates human luminance sensitivity).
    let dr = r1 as i32 - r2 as i32;
    let dg = g1 as i32 - g2 as i32;
    let db = b1 as i32 - b2 as i32;
    let rmean = (r1 as i32 + r2 as i32) / 2;
    let wr = 512 + rmean;
    let wb = 767 - rmean;
    ((wr * dr * dr) >> 8) as u32 + (4 * dg * dg) as u32 + (((wb * db * db) >> 8) as u32)
}

pub fn nearest_pec_index(r: u8, g: u8, b: u8) -> u8 {
    let mut best = 1usize;
    let mut best_d = u32::MAX;
    for (i, &(pr, pg, pb, _)) in PEC_COLORS.iter().enumerate().skip(1) {
        let d = color_dist_sq(r, g, b, pr, pg, pb);
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best as u8
}

pub fn nearest_jef_index(r: u8, g: u8, b: u8) -> u32 {
    let mut best = 1usize;
    let mut best_d = u32::MAX;
    for (i, &(pr, pg, pb, _)) in JEF_COLORS.iter().enumerate().skip(1) {
        let d = color_dist_sq(r, g, b, pr, pg, pb);
        if d < best_d {
            best_d = d;
            best = i;
        }
    }
    best as u32
}
