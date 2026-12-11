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
mod time;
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

#[derive(Clone, Debug)]
pub struct MegaCd {
    sub_cpu: M68000,
    bus: Bus,
    /// How many of its cycles it takes until the sub CPU's next instruction starts.
    sub_cpu_wait: u64,
    /// How many cycles the sub CPU had.
    sub_cycles: u64,
    waits: Waits,
}

impl Stateful for MegaCd {
    fn state(&mut self, io: &mut StateIo) {
        if !io.loading() {
            self.catch_up_all();
        }
        // Nothing is late after catching up
        let Self { sub_cpu, bus, sub_cpu_wait, sub_cycles: _, waits: _ } = self;
        sub_cpu.state(io);
        bus.state(io);
        bus.time.cycles.state(io);
        bus.time.cycles_left.state(io);
        sub_cpu_wait.state(io);
        if io.loading() {
            self.loaded();
        }
    }
}

/// What is known of the loop that the sub CPU is in, if it only waits there. It stays where it is
/// then, and does not run its steps. It goes on before anything changes that it reads, and before
/// it can be interrupted. It is put where it is now before PRG RAM is looked at, as the loop can
/// write to it. It changes nothing else.
#[derive(Clone, Debug, Default)]
struct Waits {
    /// The sub CPU does the same again and again, and this is how long once takes. It only reads
    /// what the console, its own writes and DMA change, it only writes to PRG RAM, which is as it
    /// was each time, and it cannot be interrupted.
    cycles: Option<u64>,
    /// A place where the sub CPU jumped back to, and how it was when it was there again, with
    /// the cycle in which it went on. It only did the above since then.
    target: u32,
    earlier: Option<(M68000, u64)>,
    /// How often it jumped back to other places since it was there, and how often it has to do so
    /// until one of these is taken. A loop with subroutines jumps back several times.
    others: u32,
    most_others: u32,
}

impl Waits {
    /// The sub CPU jumped back, and goes on in cycle `next`. Says how long a wait takes once, when
    /// it waits from now on: it was here with the same registers and the same in its memory, and
    /// nothing else that it used changes by itself. So it does the same again, until something
    /// changes that.
    fn find(&mut self, sub_cpu: &M68000, bus: &mut Bus, next: u64) -> Option<u64> {
        let pc = sub_cpu.pc();
        if mem::take(&mut bus.sub_did_more) {
            (self.target, self.earlier) = (pc, None);
            (self.others, self.most_others) = (0, 1);
        } else if self.target != pc {
            self.others += 1;
            if self.others >= self.most_others {
                (self.target, self.earlier) = (pc, None);
                (self.others, self.most_others) = (0, (self.most_others * 2).clamp(1, 32));
            }
        } else if let Some((earlier, then)) = &self.earlier
            && earlier.is_same(sub_cpu)
            && bus.prg_ram_is_as_it_was()
        {
            self.cycles = Some(next - then);
        } else {
            self.earlier = Some((sub_cpu.clone(), next));
            bus.watch_prg_ram();
            self.others = 0;
        }
        self.cycles
    }
}

/// In each step of the console, the devices first have all of its time, and then the sub CPU has
/// it ([`time`]). Both are done later than that, as nothing can be seen of it before:
///
/// - **The devices** mostly only count, or make sound. They have their time in the step in which
///   they can change something else (they are **due** then), and before anything that can see or
///   change them sooner ([`Bus::sync`]).
/// - **The sub CPU** runs its steps before the devices are due, and before the console can see or
///   change what it uses. So both only see each other as they would in each step. When it starts
///   something that makes the devices due sooner, it only runs up to the step before that.
impl MegaCd {
    pub fn new(disc: Option<Inserted>, timing: TimingMode, ram_cartridge: bool) -> Self {
        Self {
            sub_cpu: M68000::new(true),
            bus: Bus::new(disc, timing, ram_cartridge),
            sub_cpu_wait: 0,
            sub_cycles: 0,
            waits: Waits::default(),
        }
    }

    /// Whether a savestate gave it only values that it can have.
    pub fn is_sane(&self) -> bool {
        self.sub_cpu_wait < 1 << 16 && self.bus.is_sane()
    }

    /// Enables or disables fast CD seek timing.
    pub fn set_fast_seek(&mut self, fast: bool) {
        self.bus.drive.set_fast_seek(fast);
    }

    /// Nothing is late after a state was loaded, and nothing is known that is not in it.
    fn loaded(&mut self) {
        self.bus.loaded();
        self.sub_cycles = self.bus.time.cycles / SUB_CPU_DIVIDER;
        self.waits = Waits::default();
    }

    /// Runs it for as long as the console just did.
    #[inline]
    pub fn tick(&mut self, mclk_cycles: u64) {
        let time = &mut self.bus.time;
        let start = time.now;
        time.now += mclk_cycles;
        let due = time.is_due(time.now);
        if (due || self.waits.cycles.is_none()) && (time.add_step(start) || due) {
            self.run_steps();
        }
    }

    /// Runs all steps that the sub CPU has not run.
    #[inline(never)]
    fn run_steps(&mut self) {
        while let Some((start, mut end)) = self.bus.time.next_step() {
            if self.bus.time.is_due(end) {
                self.run_devices(start, end);
            }
            end = self.bus.time.last_quiet_step();
            if self.waits.cycles.is_none() {
                end = self.run_sub_cpu(self.bus.time.sub_cycles(end), end);
            }
            self.bus.time.steps_passed(end);
        }
    }

    /// Something may happen in this step, and the sub CPU ran all steps before it.
    fn run_devices(&mut self, start: u64, end: u64) {
        // A sub CPU that waits was not there yet when it happens
        let before = self.bus.time.sub_cycles(start);
        if self.bus.cdc.can_write_prg_ram() {
            self.end_wait(before);
        }
        self.bus.advance(start);
        self.bus.advance(end);
        self.bus.find_due();
        // What masks interrupts where it stays can be different in other places of its loop
        if self.waits.cycles.is_some() && self.bus.pending_interrupt() != 0 {
            self.bus.interrupts_held = true;
            self.end_wait(before);
            self.bus.interrupts_held = false;
        }
    }

    /// Brings what the sub CPU does up to now, but for what a wait does in PRG RAM, with all of the
    /// devices that can be seen without [`MegaCd::catch_up_all`].
    #[inline]
    fn catch_up(&mut self) {
        if self.bus.time.has_steps() {
            self.run_steps();
        }
    }

    /// The same, with PRG RAM.
    fn catch_up_prg_ram(&mut self) {
        self.catch_up();
        let now = self.bus.time.now;
        self.run_sub_cpu(self.bus.time.sub_cycles(now), now);
    }

    /// Brings everything up to now. A sub CPU that waits still does so afterwards.
    fn catch_up_all(&mut self) {
        self.catch_up_prg_ram();
        self.bus.advance(self.bus.time.now);
    }

    /// Has to be done before the console changes something that the sub CPU can wait for, or that
    /// makes a difference to how the devices' time passes.
    fn before_write(&mut self) {
        self.catch_up_all();
        self.end_wait(self.sub_cycles);
        self.bus.time.set_due_now();
    }

    /// The sub CPU is put where it is after this many cycles in all, and does not stay there. What
    /// it was like before says nothing about waits that come later.
    fn end_wait(&mut self, until: u64) {
        self.run_sub_cpu(until, 0);
        self.waits.cycles = None;
        self.bus.sub_did_more = true;
    }

    /// Runs the sub CPU until it had this many cycles in all, which it has by `end`. Gives back an
    /// earlier end of a step when it changed what the devices do after that one, and only ran up
    /// to there. One that waits does not.
    fn run_sub_cpu(&mut self, mut until: u64, mut end: u64) -> u64 {
        let mut cycles = until - self.sub_cycles;
        if cycles == 0 {
            return end;
        }
        self.sub_cycles = until;

        // If the sub CPU accesses word RAM while it's in 2M mode and owned by the main CPU, it
        // should halt until the main CPU writes DMNA=1 to transfer ownership to the sub CPU.
        // Marko's Magic Football depends on this or it will have glitched map graphics
        if self.bus.word_ram.sub_performed_blocked_access() {
            return end;
        }

        if let Some(wait) = self.waits.cycles {
            cycles %= wait;
        }
        self.bus.find_interrupt();
        let mut control_writes = self.bus.has_control_writes();
        while cycles >= self.sub_cpu_wait {
            cycles -= self.sub_cpu_wait;
            self.bus.time.instruction = until - cycles;
            if control_writes {
                self.bus.flush_control_writes();
                // That can change the devices too
                (control_writes, self.bus.sub_used_more) = (false, true);
            }
            let (pc, opcode) = (self.sub_cpu.pc(), self.sub_cpu.next_opcode());
            #[cfg(feature = "firmware")]
            let sub_interrupt = self.bus.sub_watch.is_active()
                && self.sub_cpu.takes_interrupt(self.bus.interrupt());
            #[cfg(feature = "trace")]
            crate::trace::before(crate::trace::Cpu::Sub, pc);
            self.sub_cpu_wait = self.sub_cpu.execute_instruction(&mut self.bus).into();
            #[cfg(feature = "firmware")]
            if self.bus.sub_watch.is_active() {
                let mut watch = mem::take(&mut self.bus.sub_watch);
                let prg = self.bus.prg_ram();
                let word = self.bus.word_ram.ram();
                watch.after_step(
                    pc,
                    self.sub_cpu.pc(),
                    opcode,
                    sub_interrupt,
                    self.sub_cpu.stack_pointer(),
                    until - cycles,
                    self.sub_cpu.data_registers(),
                    self.sub_cpu.address_registers(),
                    self.sub_cpu.status_register(),
                    |addr| {
                        let a = (addr & 0xF_FFFF) as usize;
                        if (crate::firmware::SUB_PROGRAM_END as usize..0x8_0000).contains(&a) {
                            (0..16)
                                .filter_map(|i| {
                                    let p = a + i;
                                    prg.get(p / 2).map(|w| w.to_be_bytes()[p & 1])
                                })
                                .collect()
                        } else if (0x8_0000..0xC_0000).contains(&a) {
                            let off = a - 0x8_0000;
                            word.get(off..off.saturating_add(16).min(word.len()))
                                .unwrap_or(&[])
                                .to_vec()
                        } else {
                            Vec::new()
                        }
                    },
                );
                self.bus.sub_watch = watch;
            }
            #[cfg(feature = "trace")]
            crate::trace::after(
                crate::trace::Cpu::Sub,
                self.sub_cpu.pc(),
                self.sub_cpu.data_registers(),
                self.sub_cpu.address_registers(),
            );

            if mem::take(&mut self.bus.sub_used_more) {
                if mem::take(&mut self.bus.sub_changed_devices) {
                    // They had the time of this step, and can be due in the next one
                    self.bus.find_due();
                    if self.bus.time.is_due(end) {
                        end = self.bus.time.last_quiet_step();
                        let earlier = self.bus.time.sub_cycles(end);
                        cycles -= until - earlier;
                        until = earlier;
                        self.sub_cycles = until;
                    }
                }
                if self.bus.word_ram.sub_performed_blocked_access() {
                    return end;
                }
                control_writes = self.bus.has_control_writes();
            }
            if self.sub_cpu.pc() == pc {
                cycles -= self.count_down(opcode, cycles);
            }
            if self.waits.cycles.is_none()
                && !self.bus.sub_watch.is_active()
                && self.sub_cpu.pc() <= pc
            {
                let next = until - cycles + self.sub_cpu_wait;
                if let Some(wait) = self.waits.find(&self.sub_cpu, &mut self.bus, next) {
                    cycles %= wait;
                }
            }
        }
        self.sub_cpu_wait -= cycles;
        end
    }

    /// The sub CPU is where it was before its last step, and it was to run `opcode` then. When that
    /// was DBRA, which jumped to itself, it only counts down. This passes what it does of that in
    /// so many cycles, without its last time, when it goes on. Says how many cycles that took.
    fn count_down(&mut self, opcode: u16, cycles: u64) -> u64 {
        // How many cycles it takes when it jumps. No step but this one and the start of an
        // interrupt, which is pending then, takes as many and stays there
        const DBRA_CYCLES: u64 = 10;
        if opcode & 0xFFF8 != 0x51C8
            || self.sub_cpu.next_opcode() != opcode
            || self.sub_cpu_wait != DBRA_CYCLES
            || self.sub_cpu.takes_interrupt(self.bus.interrupt())
            // Reading its program changes nothing in PRG RAM
            || self.sub_cpu.pc() & 0xFFFFF >= 0x7FFF0
        {
            return 0;
        }
        let mut data = self.sub_cpu.data_registers();
        let register = &mut data[usize::from(opcode & 7)];
        let times = (cycles / DBRA_CYCLES).min(u64::from(*register & 0xFFFF));
        *register -= times as u32;
        self.sub_cpu.set_data_registers(data);
        times * DBRA_CYCLES
    }

    /// The reset button.
    pub fn reset(&mut self) {
        self.before_write();
        self.bus.reset();
    }

    /// A frame ends. The sub CPU's memory and the saves can be looked at from outside after this.
    pub fn end_frame(&mut self) {
        self.catch_up_prg_ram();
    }

    /// The disc's and the PCM chip's sound until now, for the mixer.
    pub fn sound(&mut self) -> &mut Sound {
        self.catch_up_all();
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
    pub fn read<const WORD: bool>(&mut self, address: u32) -> u16 {
        if address < 0x400000 {
            if address & 0x200000 != 0 {
                self.catch_up();
            } else if address & 0x20000 != 0 {
                self.catch_up_prg_ram();
            }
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
            } else {
                self.catch_up();
            }
            self.bus.main_write::<WORD>(address, value);
        } else {
            self.bus.write_ram_cartridge::<WORD>(address, value);
        }
    }

    /// The console's DMA reads $000000 to $3FFFFF. From word RAM it is late by a word.
    pub fn read_word_for_dma(&mut self, address: u32, open_bus: &mut u16) -> u16 {
        self.note_console_read(address, 2);
        #[cfg(feature = "trace")]
        crate::trace::set_dma(true);
        let word = self.read::<true>(address);
        #[cfg(feature = "trace")]
        crate::trace::set_dma(false);
        let late = std::mem::replace(open_bus, word);
        if address & 0x200000 == 0 { word } else { late }
    }

    /// The console read `bytes` bytes at `address` as data, and not as its program: noted when it is
    /// the boot code's place ([`crate::firmware`]).
    #[inline(always)]
    pub fn note_console_read(&mut self, address: u32, bytes: u32) {
        if address & 0xFF_FFFF < 0x40_0000 && address & 0x22_0000 == 0 {
            self.bus.firmware_reads.rom(address, bytes);
        }
    }

    /// What is in place of the boot code, and what is noted of reads ([`crate::firmware`]).
    #[cfg(feature = "firmware")]
    pub fn firmware(&mut self) -> (&mut crate::firmware::Slot, &mut crate::firmware::Reads) {
        (&mut self.bus.firmware, &mut self.bus.firmware_reads)
    }

    /// Where the console's write at this address goes in word RAM or PRG RAM, as they are kept.
    #[cfg(feature = "firmware")]
    pub fn main_write_place(&self, address: u32) -> Option<(crate::firmware::Written, u32)> {
        use crate::firmware::Written;
        let address = address & 0xFF_FFFF;
        if address >= 0x40_0000 {
            None
        } else if address & 0x20_0000 != 0 {
            self.bus.word_ram.main_cpu_map_address(address).map(|at| (Written::WordRam, at))
        } else if address & 0x2_0000 != 0 {
            Some((Written::PrgRam, self.bus.registers.main_prg_ram_addr(address)))
        } else {
            None
        }
    }

    /// What is in place of the boot code.
    #[cfg(feature = "firmware")]
    pub fn firmware_slot(&self) -> &crate::firmware::Slot {
        &self.bus.firmware
    }

    /// Puts the sub CPU and the devices where the console is.
    #[cfg(feature = "firmware")]
    pub fn catch_up_to_console(&mut self) {
        self.catch_up_all();
    }

    /// Word RAM, as it is kept.
    #[cfg(feature = "firmware")]
    pub fn word_ram(&mut self) -> &mut [u8] {
        self.bus.word_ram.ram_mut()
    }

    /// Word RAM, as it is kept.
    #[cfg(feature = "firmware")]
    pub fn word_ram_bytes(&self) -> &[u8] {
        self.bus.word_ram.ram()
    }

    /// The flags and the words that both processors give each other: the console's flag, the sub
    /// CPU's, the console's eight words and the sub CPU's, as at $A1200E to $A1202F.
    #[cfg(feature = "firmware")]
    pub fn shared_words(&self) -> [u8; 34] {
        let r = &self.bus.registers;
        let mut out = [0; 34];
        out[0] = r.main_cpu_communication_flags;
        out[1] = r.sub_cpu_communication_flags;
        for (i, word) in
            r.communication_commands.iter().chain(&r.communication_statuses).enumerate()
        {
            out[2 + 2 * i..4 + 2 * i].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    /// Takes all that [`Self::shared_words`] gives.
    #[cfg(feature = "firmware")]
    pub fn set_shared_words(&mut self, words: &[u8; 34]) {
        let r = &mut self.bus.registers;
        r.main_cpu_communication_flags = words[0];
        r.sub_cpu_communication_flags = words[1];
        for (i, word) in
            r.communication_commands.iter_mut().chain(&mut r.communication_statuses).enumerate()
        {
            *word = u16::from_be_bytes([words[2 + 2 * i], words[3 + 2 * i]]);
        }
    }

    /// Boundary watcher for sub CPU calls ([`crate::firmware::SubWatch`]).
    #[cfg(feature = "firmware")]
    pub fn sub_watch(&mut self) -> &mut crate::firmware::SubWatch {
        &mut self.bus.sub_watch
    }

    /// PRG RAM.
    #[cfg(feature = "firmware")]
    pub fn prg_ram_mut(&mut self) -> &mut [u16] {
        self.bus.prg_ram_mut()
    }

    /// The console reads $A12000 to $A12FFF.
    pub fn read_register<const WORD: bool>(&mut self, address: u32) -> u16 {
        match address {
            // This goes on to the next word
            0xA12008 | 0xA12009 => self.before_write(),
            // The stopwatch
            0xA1200C | 0xA1200D => self.catch_up_all(),
            _ => self.catch_up(),
        }
        self.bus.main_read_register::<WORD>(address)
    }

    /// The console writes there.
    pub fn write_register<const WORD: bool>(&mut self, address: u32, value: u16) {
        self.before_write();
        self.bus.main_write_register::<WORD>(address, value);
    }
}
