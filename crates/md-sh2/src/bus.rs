//! What the processor is connected to. All addresses have only their lowest 29 bits, as the
//! highest three are for the processor alone.

use crate::Sh2;

/// The size of an access, as a constant.
pub struct OpSize;

impl OpSize {
    /// 8 bits.
    pub const BYTE: u8 = 0;
    /// 16 bits.
    pub const WORD: u8 = 1;
    /// 32 bits.
    pub const LONGWORD: u8 = 2;

    /// The bits that an access of this size has.
    #[must_use]
    #[inline(always)]
    pub const fn mask<const SIZE: u8>() -> u32 {
        match SIZE {
            Self::BYTE => 0xFF,
            Self::WORD => 0xFFFF,
            _ => 0xFFFF_FFFF,
        }
    }
}

/// What the processor is connected to. It can hold borrows, such as of the other processor.
pub trait BusInterface: Sized {
    /// Reads a value of `SIZE`, which is in its lowest bits.
    fn read<const SIZE: u8>(&mut self, address: u32) -> u32;

    /// Reads a byte.
    fn read_byte(&mut self, address: u32) -> u8 {
        self.read::<{ OpSize::BYTE }>(address) as u8
    }

    /// Reads a word.
    fn read_word(&mut self, address: u32) -> u16 {
        self.read::<{ OpSize::WORD }>(address) as u16
    }

    /// Reads a longword.
    fn read_longword(&mut self, address: u32) -> u32 {
        self.read::<{ OpSize::LONGWORD }>(address)
    }

    /// Reads the 16 bytes that a line of the cache has.
    fn read_cache_line(&mut self, address: u32) -> [u16; 8];

    /// Writes a value of `SIZE`, which is in its lowest bits.
    fn write<const SIZE: u8>(&mut self, address: u32, value: u32);

    /// Writes a byte.
    fn write_byte(&mut self, address: u32, value: u8) {
        self.write::<{ OpSize::BYTE }>(address, value.into());
    }

    /// Writes a word.
    fn write_word(&mut self, address: u32, value: u16) {
        self.write::<{ OpSize::WORD }>(address, value.into());
    }

    /// Writes a longword.
    fn write_longword(&mut self, address: u32, value: u32) {
        self.write::<{ OpSize::LONGWORD }>(address, value);
    }

    /// Whether reading this changes nothing and always takes as long. What it reads can be changed
    /// by others between two runs, but not while this processor runs and only reads such things.
    fn can_look<const SIZE: u8>(&self, address: u32) -> bool;

    /// Reads what [`Self::can_look`] is true for, without taking any cycles.
    fn look<const SIZE: u8>(&mut self, address: u32) -> u32;

    /// The processor stops while this is true, and is reset when it no longer is.
    fn reset(&self) -> bool;

    /// The level of the interrupt from outside, from 1 to 15, or 0 for none.
    fn interrupt_level(&self) -> u8;

    /// The DREQ line of the DMA's channel 0.
    fn dma_request_0(&self) -> bool;

    /// The DREQ line of the DMA's channel 1.
    fn dma_request_1(&self) -> bool;

    /// Channel 1 did what its DREQ line asked for.
    fn acknowledge_dreq_1(&mut self);

    /// A byte that came in on the serial line, if there is one.
    fn serial_rx(&mut self) -> Option<u8>;

    /// Sends a byte on the serial line.
    fn serial_tx(&mut self, value: u8);

    /// Counts cycles that the processor took.
    fn increment_cycle_counter(&mut self, cycles: u64);

    /// Whether the processor has run for as long as it should.
    fn should_stop_execution(&self) -> bool;

    /// The cycles that were counted.
    fn cycles(&self) -> u64;

    /// How many more cycles can be counted until the processor should stop, or 0.
    fn cycles_left(&self) -> u64;

    /// Whether instructions may be passed without running them while a slice runs. It is false
    /// when each one has to be seen.
    #[inline(always)]
    fn can_pass(&self) -> bool {
        true
    }

    /// An instruction starts.
    #[inline(always)]
    fn instruction_starts(&mut self, _cpu: &mut Sh2) {}

    /// An instruction ended, and its cycles were counted.
    #[inline(always)]
    fn instruction_ended(&mut self, _cpu: &mut Sh2, _opcode: u16) {}
}
