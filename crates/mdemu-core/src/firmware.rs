//! For developers, and only with the `firmware` feature: the console's own program, from a dump of a
//! developer's own console, in place of ours, and what is needed to watch it where it meets the game
//! (the harness's `guides/firmware.md`; `docs/development.md`, "Watching the original"). It holds no
//! bytes and no knowledge of the original. Without the feature, these are empty and do nothing, and
//! no build that is published or timed has it.

/// What the console reads where its boot code is: ours, or with the feature a dump.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    /// The dump, when there is one.
    #[cfg(feature = "firmware")]
    pub dump: Option<std::sync::Arc<[u8]>>,
}

impl Slot {
    /// The dump's word at this even address, when there is a dump.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn word(&self, address: u32) -> Option<u16> {
        #[cfg(feature = "firmware")]
        if let Some(dump) = &self.dump {
            let byte = |at: usize| dump.get(at).copied().unwrap_or(0xFF);
            let at = address as usize;
            return Some(u16::from_be_bytes([byte(at), byte(at + 1)]));
        }
        let _ = address;
        None
    }
}

/// The addresses of the console's program that are read as data, and not fetched as code, while
/// they are noted: by the console (its ROM) and by the sub CPU (what it runs in PRG RAM, which the
/// original copies there from its ROM).
#[derive(Clone, Debug, Default)]
pub struct Reads {
    /// The console's reads of its ROM, by its processor or by DMA.
    #[cfg(feature = "firmware")]
    pub rom: Option<Vec<u32>>,
    /// The sub CPU's reads of PRG RAM below the game's part.
    #[cfg(feature = "firmware")]
    pub sub: Option<Vec<u32>>,
}

impl Reads {
    /// The console read `bytes` bytes of its ROM at `address`.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn rom(&mut self, address: u32, bytes: u32) {
        #[cfg(feature = "firmware")]
        if let Some(noted) = &mut self.rom {
            noted.extend((0..bytes).map(|i| (address & 0x1FFFF) + i));
        }
        let _ = (address, bytes);
    }

    /// The sub CPU read `bytes` bytes of PRG RAM at `address`.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn sub(&mut self, address: u32, bytes: u32) {
        #[cfg(feature = "firmware")]
        if let Some(noted) = &mut self.sub
            && address < crate::firmware::SUB_PROGRAM_END
        {
            noted.extend((0..bytes).map(|i| address + i));
        }
        let _ = (address, bytes);
    }
}

/// Below this, PRG RAM has the program of the console's that runs on the sub CPU, and its
/// variables. A game's program starts here.
pub const SUB_PROGRAM_END: u32 = 0x6000;

/// What the console's processor wrote to the ports of the Mega CD, the controllers and the VDP
/// ($A10000-$A1FFFF and $C00000-$DFFFFF), in order, since it was last cleared: the first
/// [`Writes::MOST`], and how many there were.
#[derive(Clone, Debug, Default)]
pub struct Writes {
    /// Each: the address, the value, and whether it was a word.
    #[cfg(feature = "firmware")]
    pub log: Vec<(u32, u16, bool)>,
    /// How many there were.
    #[cfg(feature = "firmware")]
    pub count: u32,
    /// Whether the places of memory that it writes are noted.
    #[cfg(feature = "firmware")]
    pub on: bool,
    /// Each place of memory that it wrote while that was on: which memory, as [`Written`] has
    /// them, and where in it, as it is kept.
    #[cfg(feature = "firmware")]
    pub memory: Vec<(Written, u32)>,
}

/// A memory that the console's processor writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// Its own RAM, from $FF0000.
    Ram,
    /// Word RAM, as it is kept.
    WordRam,
    /// PRG RAM.
    PrgRam,
}

impl Writes {
    /// How many are kept.
    pub const MOST: usize = 256;

    /// The processor wrote `bytes` bytes to this memory at this place.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn note_memory(&mut self, memory: Written, at: u32, bytes: u32) {
        #[cfg(feature = "firmware")]
        if self.on {
            self.memory.extend((0..bytes).map(|i| (memory, at + i)));
        }
        let _ = (memory, at, bytes);
    }

    /// The processor wrote this.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn note(&mut self, address: u32, value: u16, word: bool) {
        #[cfg(feature = "firmware")]
        {
            let address = address & 0xFF_FFFF;
            if address >= 0xE0_0000 {
                self.note_memory(Written::Ram, address & 0xFFFF, if word { 2 } else { 1 });
            } else if self.on
                && ((0xA1_0000..0xA2_0000).contains(&address)
                    || (0xC0_0000..0xE0_0000).contains(&address))
            {
                self.count += 1;
                if self.log.len() < Self::MOST {
                    self.log.push((address, value, word));
                }
            }
        }
        let _ = (address, value, word);
    }
}
