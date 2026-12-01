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
use forge_state::{StateIo, Stateful};
use md_m68000::M68000;
use std::mem;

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
    /// The cycles of this clock so far, and what is left of the console's, times this clock. They
    /// are the time of everything but the sub CPU.
    cycles: u64,
    cycles_left: u64,
    sub_cpu_wait: u64,
    late: Late,
}

impl Stateful for MegaCd {
    fn state(&mut self, io: &mut StateIo) {
        if !io.loading() {
            self.catch_up();
        }
        // Nothing is late after catching up
        let Self { sub_cpu, bus, console_clock: _, cycles, cycles_left, sub_cpu_wait, late: _ } =
            self;
        sub_cpu.state(io);
        bus.state(io);
        cycles.state(io);
        cycles_left.state(io);
        sub_cpu_wait.state(io);
        if io.loading() {
            self.bus.loaded();
            self.late = Late::new(self.cycles);
        }
    }
}

/// What is done later than it happens, as nothing can be seen of it before.
///
/// In each step of the console, everything but the sub CPU (the **devices**) first has all of its
/// time, and then the sub CPU has it.
///
/// - **The devices** mostly only count down to the next thing that happens in one of them, so
///   time is only added up until a step in which something can.
/// - **The sub CPU** stays where it is while it only waits ([`Late::wait`]). It changes nothing
///   then, so what the console reads is right. It goes on before anything changes that it
///   reads, and before it can be interrupted. When it does not wait, it runs in each step.
#[derive(Debug)]
struct Late {
    /// The console's clock since the devices' time, and from where on there may be more to do
    /// than to count. That can be too early, and never too late.
    console: u64,
    due: u64,
    /// How many of its cycles the sub CPU had.
    sub: u64,
    /// The sub CPU does the same again and again, and this is how long once takes. It only reads
    /// what the console, its own writes and DMA change, and cannot be interrupted.
    wait: Option<u64>,
    /// Where the sub CPU last jumped back to, and how it was when it had already been there
    /// without doing more than such reads, with the cycle in which it went on.
    target: u32,
    earlier: Option<(M68000, u64)>,
}

impl Late {
    fn new(cycles: u64) -> Self {
        let sub = cycles / SUB_CPU_DIVIDER;
        Self { console: 0, due: 0, sub, wait: None, target: 0, earlier: None }
    }

    /// The sub CPU jumped back, and goes on in cycle `next`. Says how long a wait takes once, when
    /// it waits from now on: it was here with the same registers, and since then only read what
    /// does not change by itself. So it does the same again, until something changes that.
    fn find_wait(&mut self, sub_cpu: &M68000, bus: &mut Bus, next: u64) -> Option<u64> {
        if mem::take(&mut bus.sub_did_more) || self.target != sub_cpu.pc() {
            self.target = sub_cpu.pc();
            self.earlier = None;
        } else if let Some((earlier, then)) = &self.earlier
            && earlier.is_same(sub_cpu)
        {
            self.wait = Some(next - then);
        } else {
            self.earlier = Some((sub_cpu.clone(), next));
        }
        self.wait
    }
}

impl MegaCd {
    pub fn new(disc: Option<Inserted>, timing: TimingMode) -> Self {
        Self {
            sub_cpu: M68000::new(true),
            bus: Bus::new(disc, timing),
            console_clock: timing.master_clock(),
            cycles: 0,
            cycles_left: 0,
            sub_cpu_wait: 0,
            late: Late::new(0),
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
        self.late.console += mclk_cycles;
        if self.late.console >= self.late.due {
            self.run_devices(mclk_cycles);
        } else if self.late.wait.is_none() {
            self.run_sub_cpu(self.sub_cycles(self.late.console));
        }
    }

    /// Something may happen in the step that just ended, and is this long.
    fn run_devices(&mut self, step: u64) {
        // A sub CPU that waits was not there yet when it happens
        let before = self.sub_cycles(self.late.console - step);
        if self.bus.cdc.can_write_prg_ram() {
            self.end_wait(before);
        }
        self.advance_devices();
        if self.late.wait.is_some() && self.sub_cpu_can_be_interrupted() {
            self.bus.interrupts_held = true;
            self.end_wait(before);
            self.bus.interrupts_held = false;
        }
        if self.late.wait.is_none() {
            self.run_sub_cpu(self.cycles / SUB_CPU_DIVIDER);
        }
    }

    /// Gives the devices the time until now.
    fn advance_devices(&mut self) {
        let sub_cycles = self.sub_cycles(self.late.console) - self.cycles / SUB_CPU_DIVIDER;
        let (cycles, left) = self.since(self.late.console);
        self.bus.tick(cycles, sub_cycles);
        self.cycles += cycles;
        self.cycles_left = left;

        let due = self.bus.cycles_until_due(self.cycles) * self.console_clock;
        self.late.due = due.saturating_sub(left).div_ceil(MASTER_CLOCK);
        self.late.console = 0;
    }

    /// Gives all devices but the graphics chip the time until now.
    fn advance_others(&mut self) {
        let sub_cycles = self.sub_cycles(self.late.console) - self.cycles / SUB_CPU_DIVIDER;
        let (cycles, left) = self.since(self.late.console);
        self.bus.tick_others(cycles, sub_cycles);
        self.cycles += cycles;
        self.cycles_left = left;
        self.late.console = 0;
    }

    /// Brings everything up to now. A sub CPU that waits still does so afterwards.
    fn catch_up(&mut self) {
        self.run_sub_cpu(self.sub_cycles(self.late.console));
        if self.late.console != 0 {
            self.advance_devices();
        }
    }

    /// Has to be done before the console changes something that the sub CPU can wait for, or that
    /// makes a difference to how the devices' time passes.
    fn before_write(&mut self) {
        self.catch_up();
        self.end_wait(self.late.sub);
    }

    /// The sub CPU runs until it had this many cycles in all, and does not stay where it is after
    /// that. What it was like before says nothing about waits that come later.
    fn end_wait(&mut self, until: u64) {
        self.run_sub_cpu(until);
        self.late.wait = None;
        self.bus.sub_did_more = true;
    }

    fn sub_cpu_can_be_interrupted(&self) -> bool {
        let mask = (self.sub_cpu.status_register() >> 8) as u8 & 7;
        md_m68000::BusInterface::interrupt_level(&self.bus) > mask
    }

    /// How many cycles have passed since the devices' time when this much of the console's clock
    /// has, and what is left of the console's.
    fn since(&self, console: u64) -> (u64, u64) {
        let cycles = self.cycles_left + console * MASTER_CLOCK;
        (cycles / self.console_clock, cycles % self.console_clock)
    }

    /// All of the sub CPU's cycles until then.
    fn sub_cycles(&self, console: u64) -> u64 {
        (self.cycles + self.since(console).0) / SUB_CPU_DIVIDER
    }

    /// Runs the sub CPU until it had this many cycles in all.
    fn run_sub_cpu(&mut self, until: u64) {
        let mut cycles = until - self.late.sub;
        if cycles == 0 {
            return;
        }
        self.late.sub = until;

        // If the sub CPU accesses word RAM while it's in 2M mode and owned by the main CPU, it
        // should halt until the main CPU writes DMNA=1 to transfer ownership to the sub CPU.
        // Marko's Magic Football depends on this or it will have glitched map graphics
        if self.bus.word_ram.sub_performed_blocked_access() {
            return;
        }

        if let Some(wait) = self.late.wait {
            cycles %= wait;
        }
        while cycles >= self.sub_cpu_wait {
            if self.bus.has_control_writes() {
                // The graphics chip has the time of this step with word RAM as it was
                if self.bus.graphics.is_working() && self.late.console != 0 {
                    self.advance_devices();
                }
                self.bus.flush_control_writes();
            }
            cycles -= self.sub_cpu_wait;
            let pc = self.sub_cpu.pc();
            self.sub_cpu_wait = self.sub_cpu.execute_instruction(&mut self.bus).into();

            if mem::take(&mut self.bus.graphics_started) {
                // It starts after this step, which the others have the time of now
                if self.late.console != 0 {
                    self.advance_others();
                }
                self.late.due = 0;
            }
            if self.bus.word_ram.sub_performed_blocked_access() {
                return;
            }
            if self.late.wait.is_none() && self.sub_cpu.pc() <= pc {
                let next = until - cycles + self.sub_cpu_wait;
                if let Some(wait) = self.late.find_wait(&self.sub_cpu, &mut self.bus, next) {
                    cycles %= wait;
                }
            }
        }
        self.sub_cpu_wait -= cycles;
    }

    /// The reset button.
    pub fn reset(&mut self) {
        self.before_write();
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
        self.before_write();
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
            // A sub CPU in reset starts with what is in its memory. Other than that, the console
            // can only change that of a halted one. Waits have nothing to do with word RAM
            if address & 0x200000 == 0 && self.bus.registers.sub_cpu_reset {
                self.before_write();
            }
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
        if matches!(address, 0xA12008 | 0xA12009) {
            // This goes on to the next word
            self.before_write();
        }
        self.bus.main_read_register::<WORD>(address)
    }

    /// The console writes there.
    pub fn write_register<const WORD: bool>(&mut self, address: u32, value: u16) {
        self.before_write();
        self.bus.main_write_register::<WORD>(address, value);
    }
}
