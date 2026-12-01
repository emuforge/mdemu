//! Sega Virtua Processor (SVP), auxiliary cartridge hardware used exclusively in Virtua Racing
//!
//! Implementation based on documentation and reverse engineering work by notaz and Tasco Deluxe:
//! <https://notaz.gp2x.de/docs/svpdoc.txt>

mod ssp1601;

use md_bits::{GetBit, U16Ext};
use std::{array, mem};

const SVP_ENTRY_POINT: u16 = 0x400;

const DRAM_LEN_WORDS: usize = 128 * 1024 / 2;
const IRAM_LEN_WORDS: usize = 1024;
const INTERNAL_RAM_LEN_WORDS: usize = 256;

const STACK_LEN: u8 = 6;

// External memory addresses are 21-bit
const EXTERNAL_MEMORY_MASK: u32 = (1 << 21) - 1;

type Dram = [u16; DRAM_LEN_WORDS];
type Iram = [u16; IRAM_LEN_WORDS];
type InternalRam = [u16; INTERNAL_RAM_LEN_WORDS];

// ST register, control and status bits
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct StatusRegister {
    // Control bits
    loop_size: u8,
    st5: bool,
    st6: bool,
    // Status bits
    zero: bool,
    negative: bool,
}

forge_state::state_struct!(StatusRegister { loop_size, st5, st6, zero, negative });

impl StatusRegister {
    fn loop_modulo(self) -> u8 {
        if self.loop_size != 0 { 1 << self.loop_size } else { 0 }
    }

    // The ST5 and ST6 bits control whether register 8 maps to PM0 or XST status.
    // They also supposedly control whether register 11 maps to PM3 or XST, but Virtua Racing never
    // accesses register 11 with the bits set
    fn st_bits_set(self) -> bool {
        self.st5 || self.st6
    }

    fn write(&mut self, value: u16) {
        self.loop_size = (value & 0x07) as u8;
        self.st5 = value.bit(5);
        self.st6 = value.bit(6);
        self.zero = value.bit(13);
        self.negative = value.bit(15);
    }
}

impl From<StatusRegister> for u16 {
    fn from(value: StatusRegister) -> Self {
        (u16::from(value.negative) << 15)
            | (u16::from(value.zero) << 13)
            | (u16::from(value.st6) << 6)
            | (u16::from(value.st5) << 5)
            | u16::from(value.loop_size)
    }
}

// STACK register, port to a 6-level hardware stack
#[derive(Debug, Clone, Default, PartialEq)]
struct StackRegister {
    stack: [u16; STACK_LEN as usize],
    pointer: u8,
}

forge_state::state_struct!(StackRegister { stack, pointer });

impl StackRegister {
    fn push(&mut self, value: u16) {
        self.stack[self.pointer as usize] = value;
        self.pointer = (self.pointer + 1) % STACK_LEN;
    }

    fn pop(&mut self) -> u16 {
        self.pointer = if self.pointer == 0 { STACK_LEN - 1 } else { self.pointer - 1 };
        self.stack[self.pointer as usize]
    }
}

// PM0-4 registers, which are ports used by the DSP to access external memory.
// Each PM register can be individually configured with an external memory address, auto-increment
// settings, and an overwrite mode for writes
#[derive(Debug, Clone, Default, PartialEq)]
struct ProgrammableMemoryRegister {
    address: u32,
    auto_increment: u32,
    auto_increment_negative: bool,
    auto_increment_bits: u16,
    special_increment_mode: bool,
    overwrite_mode: bool,
}

forge_state::state_struct!(ProgrammableMemoryRegister {
    address,
    auto_increment,
    auto_increment_negative,
    auto_increment_bits,
    special_increment_mode,
    overwrite_mode
});

impl ProgrammableMemoryRegister {
    fn initialize(&mut self, address: u16, mode: u16) {
        // Bits 4-0 of mode are bits 20-16 of the 21-bit address
        self.address = u32::from(address) | (u32::from(mode & 0x001F) << 16);

        self.overwrite_mode = mode.bit(10);

        // Auto increment bits of 0 indicate 0, 7 indicate 128, and other values indicate 2^(N-1).
        // 7 actually indicates a custom auto-increment value instead of 128, but Virtua Racing
        // always uses a custom value of 128 when it sets the auto-increment bits to 7
        let auto_increment_bits = (mode >> 11) & 0x07;
        self.auto_increment_bits = auto_increment_bits;
        self.auto_increment = match auto_increment_bits {
            0 => 0,
            7 => 128,
            _ => 1 << (auto_increment_bits - 1),
        };

        self.special_increment_mode = mode.bit(14);
        self.auto_increment_negative = mode.bit(15);
    }

    fn get_and_increment_address(&mut self) -> u32 {
        let address = self.address;

        if self.special_increment_mode {
            // "Special" increment mode increments the address by 1 if it is even and 31 if it is odd
            if !address.bit(0) {
                self.address = (self.address + 1) & EXTERNAL_MEMORY_MASK;
            } else {
                self.address = (self.address + 31) & EXTERNAL_MEMORY_MASK;
            }
        } else if self.auto_increment != 0 {
            if self.auto_increment_negative {
                self.address =
                    self.address.wrapping_sub(self.auto_increment) & EXTERNAL_MEMORY_MASK;
            } else {
                self.address =
                    self.address.wrapping_add(self.auto_increment) & EXTERNAL_MEMORY_MASK;
            }
        }

        address
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum PmcWaitingFor {
    #[default]
    Address,
    Mode,
}

forge_state::state_enum!(PmcWaitingFor { Address, Mode });

impl PmcWaitingFor {
    fn toggle(self) -> Self {
        match self {
            Self::Address => Self::Mode,
            Self::Mode => Self::Address,
        }
    }
}

// PMC register, used to program the PM registers
#[derive(Debug, Clone, Default, PartialEq)]
struct ProgrammableMemoryControlRegister {
    waiting_for: PmcWaitingFor,
    address: u16,
    mode: u16,
}

forge_state::state_struct!(ProgrammableMemoryControlRegister { waiting_for, address, mode });

impl ProgrammableMemoryControlRegister {
    fn read(&mut self) -> u16 {
        let value = match self.waiting_for {
            PmcWaitingFor::Address => self.address,
            PmcWaitingFor::Mode => {
                // If waiting for mode, return address but rotated by 4; direction doesn't matter
                // because SVP always does this with both bytes equal
                self.address.rotate_left(4)
            }
        };

        self.waiting_for = self.waiting_for.toggle();

        value
    }

    fn write(&mut self, value: u16) {
        match self.waiting_for {
            PmcWaitingFor::Address => {
                self.address = value;
            }
            PmcWaitingFor::Mode => {
                self.mode = value;
            }
        }

        self.waiting_for = self.waiting_for.toggle();
    }

    fn update_from(&mut self, pm_register: &ProgrammableMemoryRegister) {
        self.address = pm_register.address as u16;
        self.mode = (u16::from(pm_register.auto_increment_negative) << 15)
            | (u16::from(pm_register.special_increment_mode) << 14)
            | (pm_register.auto_increment_bits << 11)
            | (u16::from(pm_register.overwrite_mode) << 10)
            | (pm_register.address >> 16) as u16;
    }
}

// XST register, an R/W register used for communication between the DSP and the 68000
#[derive(Debug, Clone, Default, PartialEq)]
struct ExternalStatusRegister {
    value: u16,
    m68k_written: bool,
    ssp_written: bool,
}

forge_state::state_struct!(ExternalStatusRegister { value, m68k_written, ssp_written });

impl ExternalStatusRegister {
    fn m68k_write(&mut self, value: u16) {
        self.value = value;
        self.m68k_written = true;
    }

    fn ssp_write(&mut self, value: u16) {
        self.value = value;
        self.ssp_written = true;
    }

    fn status(&self) -> u16 {
        (u16::from(self.m68k_written) << 1) | u16::from(self.ssp_written)
    }

    fn m68k_read_status(&mut self) -> u16 {
        let status = self.status();
        self.ssp_written = false;
        status
    }

    fn ssp_read_status(&mut self) -> u16 {
        let status = self.status();
        self.m68k_written = false;
        status
    }
}

#[derive(Debug, Clone, PartialEq)]
struct Registers {
    // General registers (0-7)
    x: u16,
    y: u16,
    accumulator: u32,
    status: StatusRegister,
    stack: StackRegister,
    pc: u16,
    // External registers (8-15)
    // PM registers are programmed separately for reads and for writes
    pm_read: [ProgrammableMemoryRegister; 5],
    pm_write: [ProgrammableMemoryRegister; 5],
    pmc: ProgrammableMemoryControlRegister,
    xst: ExternalStatusRegister,
    // Pointer registers (0-2 and 4-6, 3 and 7 are not stored)
    ram0_pointers: [u8; 3],
    ram1_pointers: [u8; 3],
}

forge_state::state_struct!(Registers {
    x,
    y,
    accumulator,
    status,
    stack,
    pc,
    pm_read,
    pm_write,
    pmc,
    xst,
    ram0_pointers,
    ram1_pointers
});

impl Registers {
    fn new() -> Self {
        Self {
            x: 0,
            y: 0,
            accumulator: 0,
            status: StatusRegister::default(),
            stack: StackRegister::default(),
            pc: SVP_ENTRY_POINT,
            pm_read: array::from_fn(|_| ProgrammableMemoryRegister::default()),
            pm_write: array::from_fn(|_| ProgrammableMemoryRegister::default()),
            pmc: ProgrammableMemoryControlRegister::default(),
            xst: ExternalStatusRegister::default(),
            ram0_pointers: [0; 3],
            ram1_pointers: [0; 3],
        }
    }

    fn product(&self) -> u32 {
        // P register always contains 2 * X * Y, where X and Y are sign extended from 16 bits to 32 bits
        2_u32.wrapping_mul(self.x as i16 as u32).wrapping_mul(self.y as i16 as u32)
    }
}

#[derive(Debug, Clone)]
pub struct Svp {
    registers: Registers,
    dram: Box<Dram>,
    iram: Box<Iram>,
    ram0: Box<InternalRam>,
    ram1: Box<InternalRam>,
    halted: bool,
    /// How many of the 68000's cycles it still has to run for. Nothing can be seen of it until the
    /// 68000 reaches its memory or registers, so it runs then. It is 0 in a state.
    owed: u32,
    /// Something was written to its memory since it was last asked whether it only waits. It is
    /// only used while it runs.
    memory_written: bool,
}

forge_state::state_struct!(Svp { registers, dram, iram, ram0, ram1, halted } skip { owed, memory_written });

/// It runs after this many of the 68000's cycles at the latest, so that no frame has much more to
/// do than others.
const MOST_OWED: u32 = 16 * 1024;

impl Svp {
    pub fn new() -> Self {
        Self {
            registers: Registers::new(),
            dram: vec![0; DRAM_LEN_WORDS].into_boxed_slice().try_into().unwrap(),
            iram: vec![0; IRAM_LEN_WORDS].into_boxed_slice().try_into().unwrap(),
            ram0: vec![0; INTERNAL_RAM_LEN_WORDS].into_boxed_slice().try_into().unwrap(),
            ram1: vec![0; INTERNAL_RAM_LEN_WORDS].into_boxed_slice().try_into().unwrap(),
            halted: false,
            owed: 0,
            memory_written: false,
        }
    }

    /// Whether its values fit the chip's registers.
    pub fn is_sane(&self) -> bool {
        let registers = &self.registers;
        registers.stack.pointer < STACK_LEN
            && registers.status.loop_size < 8
            && registers
                .pm_read
                .iter()
                .chain(&registers.pm_write)
                .all(|r| r.address <= EXTERNAL_MEMORY_MASK)
    }

    /// Lets it run for as long as the 68000 just did.
    #[inline]
    pub fn tick(&mut self, rom: &[u16], m68k_cycles: u32) {
        self.owed += m68k_cycles;
        if self.owed >= MOST_OWED {
            self.catch_up(rom);
        }
    }

    /// Runs it up to now. It has to be done before anything of it is read, written or saved from
    /// outside. Whether it is halted cannot change before that.
    pub fn catch_up(&mut self, rom: &[u16]) {
        let m68k_cycles = mem::take(&mut self.owed);
        if m68k_cycles == 0 || self.halted {
            return;
        }

        // Somewhat arbitrarily execute 3 instructions for every 68k cycle; this is close enough to
        // the chip's actual speed of somewhere in the 20-25 MHz range, and Virtua Racing's code is
        // not timing-sensitive
        ssp1601::run(self, rom, 3 * m68k_cycles);
    }

    /// What was loaded is as it was when it was saved, without anything that it still has to do.
    pub fn loaded(&mut self) {
        self.owed = 0;
    }

    pub fn m68k_read(&mut self, address: u32, rom: &[u16]) -> u16 {
        if address > 0x1FFFFF {
            self.catch_up(rom);
        }
        match address {
            0xA15004 => {
                // XST status; reads clear the SSP1601 written flag
                self.registers.xst.m68k_read_status()
            }
            _ => {
                // No other addresses require mutating inner state
                self.m68k_peek(address, rom)
            }
        }
    }

    fn m68k_peek(&self, address: u32, rom: &[u16]) -> u16 {
        match address {
            0x000000..=0x1FFFFF => {
                // ROM
                rom.get((address >> 1) as usize).copied().unwrap_or(0xFFFF)
            }
            0x300000..=0x37FFFF => {
                // DRAM, mirrored every 128KB / $1FFFF
                self.dram[((address & 0x1FFFF) >> 1) as usize]
            }
            0xA15000 | 0xA15002 => {
                // XST register
                self.registers.xst.value
            }
            0xA15004 => {
                // XST status
                self.registers.xst.status()
            }
            _ => {
                // Invalid or unused
                0xFFFF
            }
        }
    }

    pub fn m68k_write_byte(&mut self, address: u32, value: u8, rom: &[u16]) {
        self.catch_up(rom);
        match address {
            0x300000..=0x37FFFF => {
                // DRAM, mirrored every 128KB / $1FFFF
                let word_addr = ((address & 0x1FFFF) >> 1) as usize;
                if address.bit(0) {
                    self.dram[word_addr].set_lsb(value);
                } else {
                    self.dram[word_addr].set_msb(value);
                }
            }
            _ => {
                // Treat other writes as word-size
                if address.bit(0) {
                    self.m68k_write_word(address & !1, value.into(), rom);
                } else {
                    self.m68k_write_word(address, u16::from(value) << 8, rom);
                }
            }
        }
    }

    pub fn m68k_write_word(&mut self, address: u32, value: u16, rom: &[u16]) {
        self.catch_up(rom);
        match address {
            0x300000..=0x37FFFF => {
                // DRAM, mirrored every 128KB / $1FFFF
                let word_addr = (address & 0x1FFFF) >> 1;
                self.dram[word_addr as usize] = value;
            }
            0xA15000 | 0xA15002 => {
                // XST register
                self.registers.xst.m68k_write(value);
            }
            0xA15006 => {
                // SVP halt register
                self.halted = value == 0x000A;
            }
            _ => {
                // Invalid or unused
            }
        }
    }

    fn read_program_memory(&self, address: u16, rom: &[u16]) -> u16 {
        match address {
            0x0000..=0x03FF => {
                // IRAM
                self.iram[address as usize]
            }
            0x0400..=0xFFFF => {
                // ROM (first 128KB); program memory address maps to the same address in ROM
                rom.get(address as usize).copied().unwrap_or(0xFFFF)
            }
        }
    }

    fn read_external_memory(&mut self, address: u32, rom: &[u16]) -> u16 {
        match address {
            0x000000..=0x0FFFFF => {
                // ROM
                rom.get(address as usize).copied().unwrap_or(0xFFFF)
            }
            0x180000..=0x18FFFF => {
                // DRAM
                self.dram[(address & 0xFFFF) as usize]
            }
            0x1C8000..=0x1C83FF => {
                // IRAM
                self.iram[(address & 0x3FF) as usize]
            }
            _ => {
                // Invalid or unused
                0xFFFF
            }
        }
    }

    fn write_external_memory(&mut self, address: u32, value: u16) {
        self.memory_written = true;
        match address {
            0x180000..=0x18FFFF => {
                // DRAM
                self.dram[(address & 0xFFFF) as usize] = value;
            }
            0x1C8000..=0x1C83FF => {
                // IRAM
                self.iram[(address & 0x3FF) as usize] = value;
            }
            _ => {
                // Invalid or unused
            }
        }
    }
}

#[cfg(test)]
mod tests;
