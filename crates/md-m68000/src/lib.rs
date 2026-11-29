//! The Motorola 68000, for any bus. The Mega Drive has one, and the Mega CD has another.
//!
//! It runs a whole instruction at a time, and says how many cycles it took. Ported from
//! jgenesis's `m68000-emu` (`ATTRIBUTION.md`), without its debugger, disassembler and log.
#![forbid(unsafe_code)]

mod core;

pub use crate::core::{M68000, cycles_if_move_btst_cmp};

/// What the processor is connected to.
pub trait BusInterface {
    /// The processor's addresses have 32 bits, and its bus has 24.
    const ADDRESS_MASK: u32 = 0x00FF_FFFF;

    /// Reads a byte.
    fn read_byte(&mut self, address: u32) -> u8;

    /// Reads a word. The address is even.
    fn read_word(&mut self, address: u32) -> u16;

    /// Writes a byte.
    fn write_byte(&mut self, address: u32, value: u8);

    /// Writes a word. The address is even.
    fn write_word(&mut self, address: u32, value: u16);

    /// Reads a long word, the high word first.
    fn read_long_word(&mut self, address: u32) -> u32 {
        let high = self.read_word(address);
        let low = self.read_word(address.wrapping_add(2));
        (u32::from(high) << 16) | u32::from(low)
    }

    /// Writes a long word, the high word first.
    fn write_long_word(&mut self, address: u32, value: u32) {
        self.write_word(address, (value >> 16) as u16);
        self.write_word(address.wrapping_add(2), value as u16);
    }

    /// The level of the interrupt that is asked for, from 1 to 7, or 0 for none.
    fn interrupt_level(&self) -> u8;

    /// The processor takes an interrupt of this level.
    fn acknowledge_interrupt(&mut self, interrupt_level: u8);

    /// Whether the processor is kept from running.
    fn halt(&self) -> bool;

    /// Whether the processor is held in reset.
    fn reset(&self) -> bool;
}
