//! The dots of a line of sprites or of a plane, with a byte for each.

use crate::vdp::TilePixel;
use forge_state::{StateIo, Stateful};

/// In a dot's byte: it has priority. The 4 bits below 0x10 are its colour, and those of 0x30 its
/// palette.
pub const PRIORITY: u8 = 0x40;

/// The byte of each dot, with [`PRIORITY`]. It never has the highest bit.
#[derive(Debug, Clone)]
pub struct Dots<const N: usize>(pub [u8; N]);

impl<const N: usize> Dots<N> {
    /// Without any colours.
    pub const fn new() -> Self {
        Self([0; N])
    }
}

/// In a state, each dot is a [`TilePixel`], which has three bytes.
impl<const N: usize> Stateful for Dots<N> {
    fn state(&mut self, io: &mut StateIo) {
        let mut pixels = vec![0; 3 * N];
        for (pixel, &dot) in pixels.as_chunks_mut().0.iter_mut().zip(&self.0) {
            *pixel = [dot & 15, dot >> 4 & 3, dot >> 6];
        }
        u8::states(&mut pixels, io);
        if !io.loading() {
            return;
        }
        let mut sane = true;
        for (&[color, palette, priority], dot) in pixels.as_chunks().0.iter().zip(&mut self.0) {
            let pixel = TilePixel { color, palette, priority: priority != 0 };
            sane &= pixel.is_sane();
            *dot = pixel.to_dot();
        }
        if !sane {
            io.fail("a dot has a colour or a palette that there is not");
        }
    }
}

impl TilePixel {
    /// Its byte.
    pub(super) fn to_dot(self) -> u8 {
        let priority = if self.priority { PRIORITY } else { 0 };
        priority | (self.palette & 3) << 4 | self.color & 15
    }

    /// The dot that has this byte.
    pub(super) fn from_dot(dot: u8) -> Self {
        Self { color: dot & 15, palette: dot >> 4 & 3, priority: dot & PRIORITY != 0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::array;

    forge_state::state_struct!(TilePixel { color, palette, priority });

    #[test]
    fn dots_are_saved_as_their_three_values() {
        let mut dots = Dots::<128>(array::from_fn(|i| i as u8));
        let mut pixels: [TilePixel; 128] = array::from_fn(|i| TilePixel::from_dot(i as u8));
        let (mut one, mut other) = (StateIo::save(), StateIo::save());
        dots.state(&mut one);
        pixels.state(&mut other);
        let saved = one.into_bytes();
        assert_eq!(saved, other.into_bytes());

        let (mut one, mut other) = (StateIo::probe(), StateIo::probe());
        dots.state(&mut one);
        pixels.state(&mut other);
        assert_eq!(one.shape(), other.shape());

        let mut loaded = Dots::<128>::new();
        let mut io = StateIo::load(saved);
        loaded.state(&mut io);
        assert!(io.failed().is_none() && loaded.0 == dots.0);
    }

    #[test]
    fn dots_with_values_that_there_are_not_are_not_loaded() {
        for (bytes, good) in [([15, 3, 1], true), ([16, 0, 0], false), ([0, 4, 0], false)] {
            let mut io = StateIo::load(bytes.to_vec());
            Dots::<1>::new().state(&mut io);
            assert_eq!(io.failed().is_none(), good);
        }
    }
}
