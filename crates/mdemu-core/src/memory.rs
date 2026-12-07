//! The console's own memory: 64 KB for the 68000, and 8 KB for the Z80.
//!
//! From jgenesis's `genesis-components`, without its cheats.

use md_bits::U16Ext;

const MAIN_WORDS: usize = 0x8000;
const SOUND_BYTES: usize = 0x2000;

/// The four words from this address on, the first one in the lowest bits. There are none at an odd
/// address.
#[inline(always)]
pub fn four_words(words: &[u16], address: u32) -> Option<u64> {
    // An odd address is far beyond the end
    let start = address.rotate_right(1) as usize;
    let four: &[u16; 4] = words.get(start..start + 4)?.try_into().ok()?;
    Some(four.iter().rev().fold(0, |all, &word| all << 16 | u64::from(word)))
}

#[derive(Clone, Debug)]
pub struct Memory {
    main: Box<[u16; MAIN_WORDS]>,
    sound: Box<[u8; SOUND_BYTES]>,
}

forge_state::state_struct!(Memory { main, sound });

impl Memory {
    /// The base fills it with zeros when the console is turned on. What a real one has is not
    /// always the same.
    pub fn new(fill: u8) -> Self {
        let mut memory = Self { main: crate::boxed(), sound: crate::boxed() };
        memory.main.fill(u16::from_ne_bytes([fill; 2]));
        memory.sound.fill(fill);
        memory
    }

    #[cfg(feature = "firmware")]
    pub fn main_mut(&mut self) -> &mut [u16] {
        self.main.as_mut_slice()
    }

    pub fn main(&self) -> &[u16] {
        &self.main[..]
    }

    #[inline]
    pub fn read_main<const WORD: bool>(&self, address: u32) -> u16 {
        let word = self.main[((address & 0xFFFF) >> 1) as usize];
        if WORD { word } else { word.be_byte(address & 1).into() }
    }

    /// Four words of the 68000's memory, if they are one after another.
    #[inline]
    pub fn main_ahead(&self, address: u32) -> Option<u64> {
        four_words(&self.main[..], address & 0xFFFF)
    }

    #[inline]
    pub fn write_main<const WORD: bool>(&mut self, address: u32, value: u16) {
        let word = &mut self.main[((address & 0xFFFF) >> 1) as usize];
        match (WORD, address & 1) {
            (true, _) => *word = value,
            (false, 0) => word.set_msb(value as u8),
            (false, _) => word.set_lsb(value as u8),
        }
    }

    #[inline]
    pub fn read_sound(&self, address: u16) -> u8 {
        self.sound[usize::from(address) % SOUND_BYTES]
    }

    #[inline]
    pub fn write_sound(&mut self, address: u16, value: u8) {
        self.sound[usize::from(address) % SOUND_BYTES] = value;
    }
}
