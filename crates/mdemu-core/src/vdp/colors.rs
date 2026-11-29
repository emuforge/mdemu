//! Colours, with shadow and highlight.

use crate::vdp::Cram;
use crate::video::Color;
use std::ops::{Add, AddAssign};

#[derive(Debug, Clone)]
pub struct ColorTables {
    pub normal: [u8; 8],
    pub shadow: [u8; 8],
    pub highlight: [u8; 8],
}

impl ColorTables {
    // Values from http://gendev.spritesmind.net/forum/viewtopic.php?f=22&t=2188
    pub const NON_LINEAR: Self = Self {
        normal: [0, 52, 87, 116, 144, 172, 206, 255],
        shadow: [0, 29, 52, 70, 87, 101, 116, 130],
        highlight: [130, 144, 158, 172, 187, 206, 228, 255],
    };

    /// With a 32X, the console's colours are darker: all of these are 8 less.
    pub const NON_LINEAR_DARK: Self = Self {
        normal: [0, 44, 79, 108, 136, 164, 198, 247],
        shadow: [0, 21, 44, 62, 79, 93, 108, 122],
        highlight: [122, 136, 150, 164, 179, 198, 220, 247],
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ColorModifier {
    None,
    Shadow,
    Highlight,
}

impl Add for ColorModifier {
    type Output = Self;

    #[allow(clippy::unnested_or_patterns)]
    fn add(self, rhs: Self) -> Self::Output {
        match (self, rhs) {
            (Self::None, Self::None)
            | (Self::Shadow, Self::Highlight)
            | (Self::Highlight, Self::Shadow) => Self::None,
            (Self::None, Self::Shadow)
            | (Self::Shadow, Self::None)
            | (Self::Shadow, Self::Shadow) => Self::Shadow,
            (Self::None, Self::Highlight)
            | (Self::Highlight, Self::None)
            | (Self::Highlight, Self::Highlight) => Self::Highlight,
        }
    }
}

impl AddAssign for ColorModifier {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}

#[inline]
pub fn gen_to_rgba(
    r: u8,
    g: u8,
    b: u8,
    a: u8,
    modifier: ColorModifier,
    tables: &ColorTables,
) -> Color {
    let colors = match modifier {
        ColorModifier::None => tables.normal,
        ColorModifier::Shadow => tables.shadow,
        ColorModifier::Highlight => tables.highlight,
    };
    Color::rgba(colors[r as usize], colors[g as usize], colors[b as usize], a)
}

pub fn resolve(cram: &Cram, palette: u8, color_id: u8) -> u16 {
    lookup(cram, (palette << 4) | color_id)
}

pub fn lookup(cram: &Cram, cram_idx: u8) -> u16 {
    // Use alpha bit to indicate whether pixel is transparent (needed by 32X)
    // 32X transparency is based on color index being 0 (verified on hardware)
    let alpha = cram_idx & 0xF != 0;
    (cram[cram_idx as usize] & 0x7FFF) | (u16::from(alpha) << 15)
}
