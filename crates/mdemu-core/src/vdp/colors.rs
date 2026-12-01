//! Colours, with shadow and highlight.

use crate::vdp::{CRAM_LEN_WORDS, Cram};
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

/// How many colours there are.
const COLORS: usize = CRAM_LEN_WORDS;

/// All colours as they are shown: as they are, in shadow, and highlighted. They are kept as long as
/// the colour memory is the same. What it was is compared each time, so nothing that changes it
/// has to say so.
#[derive(Debug, Clone)]
pub struct LineColors {
    /// The colour memory that they were made from.
    cram: Cram,
    /// How many of the three parts were made.
    made: usize,
    /// The last quarter is not used. With it, a byte is always a place in here.
    colors: [Color; 4 * COLORS],
}

impl LineColors {
    /// Nothing is made yet.
    pub fn new() -> Self {
        Self { cram: [0; COLORS], made: 0, colors: [Color::default(); 4 * COLORS] }
    }

    /// The colours of this memory. 64 more is in shadow, and 128 more is highlighted. These two are
    /// made only with `shadow_highlight`. The tables have to be the same each time.
    pub fn get(
        &mut self,
        cram: &Cram,
        shadow_highlight: bool,
        tables: &ColorTables,
    ) -> &[Color; 4 * COLORS] {
        let modifiers = [ColorModifier::None, ColorModifier::Shadow, ColorModifier::Highlight];
        let needed = if shadow_highlight { modifiers.len() } else { 1 };
        if self.made < needed || self.cram != *cram {
            let parts = self.colors.as_chunks_mut::<COLORS>().0;
            for (part, modifier) in parts.iter_mut().zip(&modifiers[..needed]) {
                for (i, out) in part.iter_mut().enumerate() {
                    *out = to_rgba(lookup(cram, i as u8), *modifier, tables);
                }
            }
            self.cram = *cram;
            self.made = needed;
        }
        &self.colors
    }
}

/// How a colour is shown.
#[inline]
pub fn to_rgba(color: u16, modifier: ColorModifier, tables: &ColorTables) -> Color {
    let r = ((color >> 1) & 0x07) as u8;
    let g = ((color >> 5) & 0x07) as u8;
    let b = ((color >> 9) & 0x07) as u8;
    let a = (color >> 15) as u8;
    gen_to_rgba(r, g, b, a, modifier, tables)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vdp::tests::Random;

    #[test]
    fn kept_colours_are_those_of_the_colour_memory_now() {
        let mut random = Random(4);
        for tables in [&ColorTables::NON_LINEAR, &ColorTables::NON_LINEAR_DARK] {
            let mut kept = LineColors::new();
            let mut cram = [0; COLORS];
            for _ in 0..5_000 {
                if random.below(2) == 0 {
                    cram[random.below(COLORS as u64) as usize] = random.next() as u16;
                }
                let shadow_highlight = random.below(2) == 0;
                let colors = kept.get(&cram, shadow_highlight, tables);
                let made = if shadow_highlight { 192 } else { 64 };
                for (number, kept) in colors[..made].iter().enumerate() {
                    let modifier = match number / 64 {
                        0 => ColorModifier::None,
                        1 => ColorModifier::Shadow,
                        _ => ColorModifier::Highlight,
                    };
                    let color = lookup(&cram, number as u8 & 63);
                    assert_eq!(*kept, to_rgba(color, modifier, tables));
                }
            }
        }
    }
}
