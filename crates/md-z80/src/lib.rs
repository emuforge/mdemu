//! The Zilog Z80, for any bus. The Mega Drive has one, mostly for sound.
//!
//! It runs a whole instruction at a time, and then waits for as long as that takes. Ported from
//! jgenesis's `z80-emu` (`ATTRIBUTION.md`), without its debugger, disassembler and log.
#![forbid(unsafe_code)]

mod core;

pub use crate::core::{Flags, InterruptMode, Registers, Z80};

/// The level of an interrupt line. `Low` asks for an interrupt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptLine {
    /// No interrupt.
    High,
    /// An interrupt.
    Low,
}

/// What the processor is connected to.
pub trait BusInterface {
    /// Read a byte from the given memory address.
    fn read_memory(&mut self, address: u16) -> u8;

    /// Write the given byte to the given memory address.
    fn write_memory(&mut self, address: u16, value: u8);

    /// Read a byte from the given I/O port. Most hardware only uses the lower 8 bits of the address.
    fn read_io(&mut self, address: u16) -> u8;

    /// Write the given byte to the given I/O port. Most hardware only uses the lower 8 bits of the address.
    fn write_io(&mut self, address: u16, value: u8);

    /// Poll the NMI interrupt line.
    fn nmi(&self) -> InterruptLine;

    /// Poll the INT interrupt line.
    fn int(&self) -> InterruptLine;

    /// Poll the BUSREQ line; setting this halts the Z80
    fn busreq(&self) -> bool;

    /// Poll the RESET line; setting this resets and halts the Z80
    fn reset(&self) -> bool;
}
