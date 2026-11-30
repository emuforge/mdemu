//! The Mega CD: another 68000 (the sub CPU) with its memory, a drive, a chip that scales and turns
//! pictures, PCM sound, and memory for saves.
//!
//! From jgenesis's `segacd-core`. The base takes a console's BIOS, and here there is only our own
//! code (`boot.rs`).

mod backup;
mod boot;
mod bus;
mod cdc;
mod cdd;
mod disc;
mod font;
mod graphics;
mod memory;
mod rf5c164;
mod sound;
mod wordram;

#[cfg(test)]
mod tests;

pub use crate::mega_cd::boot::{ID as BOOT_ID, exception_at};
pub use crate::mega_cd::disc::{Disc, DiscTrack, Inserted, SECTOR, security_region};
pub use crate::mega_cd::sound::Sound;

use crate::mega_cd::bus::Bus;
use crate::video::TimingMode;
use md_m68000::M68000;

/// The Mega CD's own clock.
const MASTER_CLOCK: u64 = 50_000_000;

/// The sub CPU has one cycle for each of this many.
const SUB_CPU_DIVIDER: u64 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScdCpu {
    Main,
    Sub,
}

forge_state::state_enum!(ScdCpu { Main, Sub });

#[derive(Debug)]
pub struct MegaCd {
    sub_cpu: M68000,
    bus: Bus,
    /// The console's clock, with which this one keeps time.
    console_clock: u64,
    /// The cycles of this clock so far, and what is left of the console's, times this clock.
    cycles: u64,
    cycles_left: u64,
    sub_cpu_wait: u64,
}

forge_state::state_struct!(MegaCd {
    sub_cpu, bus, cycles, cycles_left, sub_cpu_wait,
} skip { console_clock });

impl MegaCd {
    pub fn new(disc: Option<Inserted>, timing: TimingMode) -> Self {
        Self {
            sub_cpu: M68000::new(true),
            bus: Bus::new(disc, timing),
            console_clock: timing.master_clock(),
            cycles: 0,
            cycles_left: 0,
            sub_cpu_wait: 0,
        }
    }

    /// Whether a savestate gave it only values that it can have.
    pub fn is_sane(&self) -> bool {
        self.cycles < 1 << 62
            && self.cycles_left < self.console_clock
            && self.sub_cpu_wait < 1 << 16
            && self.bus.is_sane()
    }

    /// Runs it for as long as the console just did.
    #[inline]
    pub fn tick(&mut self, mclk_cycles: u64) {
        self.cycles_left += mclk_cycles * MASTER_CLOCK;
        let cycles = self.cycles_left / self.console_clock;
        self.cycles_left %= self.console_clock;

        let before = self.cycles / SUB_CPU_DIVIDER;
        self.cycles += cycles;
        let sub_cycles = self.cycles / SUB_CPU_DIVIDER - before;

        self.bus.tick(cycles, sub_cycles);
        self.tick_sub_cpu(sub_cycles);
    }

    fn tick_sub_cpu(&mut self, mut cycles: u64) {
        // If the sub CPU accesses word RAM while it's in 2M mode and owned by the main CPU, it
        // should halt until the main CPU writes DMNA=1 to transfer ownership to the sub CPU.
        // Marko's Magic Football depends on this or it will have glitched map graphics
        if self.bus.word_ram.sub_performed_blocked_access() {
            return;
        }

        while cycles >= self.sub_cpu_wait {
            self.bus.flush_control_writes();
            cycles -= self.sub_cpu_wait;
            self.sub_cpu_wait = self.sub_cpu.execute_instruction(&mut self.bus).into();

            if self.bus.word_ram.sub_performed_blocked_access() {
                return;
            }
        }
        self.sub_cpu_wait -= cycles;
    }

    /// The reset button.
    pub fn reset(&mut self) {
        self.bus.reset();
    }

    /// The disc's and the PCM chip's sound, for the mixer.
    pub fn sound(&mut self) -> &mut Sound {
        &mut self.bus.sound
    }

    /// The sub CPU's memory, in words.
    pub fn prg_ram(&self) -> &[u16] {
        self.bus.prg_ram()
    }

    /// Which exception the sub CPU stopped with ([`exception_at`]). A game can have its own code
    /// there instead of ours.
    pub fn sub_cpu_stopped(&self) -> Option<u8> {
        let pc = self.sub_cpu.pc();
        let ours = self.prg_ram().get(pc as usize / 2) == Some(&0x60FE);
        exception_at(pc, true).filter(|_| ours)
    }

    /// What keeps saves.
    pub fn saves(&self) -> &[u8] {
        self.bus.saves()
    }

    /// Puts back what was kept, and says whether it fits.
    pub fn load_saves(&mut self, kept: &[u8]) -> bool {
        self.bus.load_saves(kept)
    }

    /// Whether that was written since the last time this was asked.
    pub fn take_saves_written(&mut self) -> bool {
        self.bus.take_saves_written()
    }

    /// The console reads $000000 to $7FFFFF.
    #[inline]
    pub fn read<const WORD: bool>(&self, address: u32) -> u16 {
        if address < 0x400000 {
            self.bus.main_read::<WORD>(address)
        } else {
            self.bus.read_ram_cartridge::<WORD>(address)
        }
    }

    /// The console writes there.
    #[inline]
    pub fn write<const WORD: bool>(&mut self, address: u32, value: u16) {
        if address < 0x400000 {
            self.bus.main_write::<WORD>(address, value);
        } else {
            self.bus.write_ram_cartridge::<WORD>(address, value);
        }
    }

    /// The console's DMA reads $000000 to $3FFFFF. From word RAM it is late by a word.
    pub fn read_word_for_dma(&self, address: u32, open_bus: &mut u16) -> u16 {
        let word = self.read::<true>(address);
        let late = std::mem::replace(open_bus, word);
        if address & 0x200000 == 0 { word } else { late }
    }

    /// The console reads $A12000 to $A12FFF.
    pub fn read_register<const WORD: bool>(&mut self, address: u32) -> u16 {
        self.bus.main_read_register::<WORD>(address)
    }

    /// The console writes there.
    pub fn write_register<const WORD: bool>(&mut self, address: u32, value: u16) {
        self.bus.main_write_register::<WORD>(address, value);
    }
}
