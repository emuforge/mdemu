//! Only with the `firmware` feature: what a developer program needs to run the console's own program
//! from a dump of a developer's own console, and to watch it where it meets the game, one instruction
//! of the console's processor at a time ([`crate::firmware`]).

use super::MegaDrive;
use crate::input::Pad;
use crate::vdp::{self, VdpTickEffect};
use std::sync::Arc;

/// What one step of the console's processor was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stepped {
    /// It was the start of an interrupt, and not an instruction.
    pub interrupt: bool,
    /// The first word of the instruction, when it was one.
    pub opcode: u16,
    /// A picture was complete after it, and the next frame started with the same buttons.
    pub frame: bool,
}

/// The registers of a 68000 that a call is given and gives back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CpuState {
    /// D0 to D7.
    pub data: [u32; 8],
    /// A0 to A6.
    pub address: [u32; 7],
    /// A7 in user mode.
    pub usp: u32,
    /// A7 in supervisor mode.
    pub ssp: u32,
    /// The status register.
    pub sr: u16,
}

impl MegaDrive {
    /// Puts a dump of the console's own program in place of our boot code, or ours back with
    /// `None`. The console's processor only reads it from its next instruction on: from power on,
    /// call [`MegaDrive::power_on_again`] after this. Nothing else changes.
    pub fn set_firmware(&mut self, dump: Option<Arc<[u8]>>) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            mega_cd.firmware().0.dump = dump;
        }
    }

    /// The byte of the dump at this address of the console's, or of PRG RAM where the sub CPU's
    /// part is (`sub`).
    #[must_use]
    pub fn firmware_byte(&self, address: u32, sub: bool) -> u8 {
        let Some(mega_cd) = &self.bus.mega_cd else { return 0 };
        if sub {
            let words = mega_cd.prg_ram();
            let word = words[(address as usize / 2) % words.len()];
            return word.to_be_bytes()[address as usize & 1];
        }
        let dump = mega_cd.firmware_slot().dump.as_ref();
        dump.and_then(|dump| dump.get(address as usize).copied()).unwrap_or(0xFF)
    }

    /// The console's processor reads where to start again, as at power on.
    pub fn power_on_again(&mut self) {
        self.reset_m68k();
    }

    /// From now on, notes the reads of the console's program as data ([`crate::firmware::Reads`]).
    pub fn note_firmware_reads(&mut self) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            let reads = mega_cd.firmware().1;
            (reads.rom, reads.sub) = (Some(Vec::new()), Some(Vec::new()));
        }
    }

    /// What was noted, of the console's ROM and of the sub CPU's part of PRG RAM. Stops noting.
    pub fn take_firmware_reads(&mut self) -> (Vec<u32>, Vec<u32>) {
        let Some(mega_cd) = &mut self.bus.mega_cd else { return Default::default() };
        let reads = mega_cd.firmware().1;
        (reads.rom.take().unwrap_or_default(), reads.sub.take().unwrap_or_default())
    }

    /// From now on, notes what the processor writes to the ports, and where it writes to memory
    /// ([`crate::firmware::Writes`]).
    pub fn note_writes(&mut self) {
        self.bus.firmware_writes = crate::firmware::Writes { on: true, ..Default::default() };
    }

    /// What it wrote to the ports since [`MegaDrive::note_writes`]: the first ones, and how many
    /// there were. Stops noting. Where it wrote to memory stays, until it notes again.
    pub fn take_port_writes(&mut self) -> (Vec<(u32, u16, bool)>, u32) {
        let writes = &mut self.bus.firmware_writes;
        writes.on = false;
        (std::mem::take(&mut writes.log), std::mem::replace(&mut writes.count, 0))
    }

    /// Where it wrote to memory while it noted.
    #[must_use]
    pub fn memory_writes(&self) -> &[(crate::firmware::Written, u32)] {
        &self.bus.firmware_writes.memory
    }

    /// Starts a frame with these buttons, as [`MegaDrive::run_frame`] does.
    pub fn begin_watched_frame(&mut self, pads: [Pad; 2]) {
        self.bus.start_frame();
        self.waits.forget();
        self.z80_waits.forget();
        self.bus.ports.set_pads(pads);
    }

    /// Changes the buttons, without starting a frame.
    pub fn set_watched_pads(&mut self, pads: [Pad; 2]) {
        self.bus.ports.set_pads(pads);
    }

    /// Runs one instruction of the console's processor, or the start of an interrupt, and
    /// everything else for as long. Loops in which it only waits are not passed. At the end of a
    /// picture, the next frame starts with the same buttons.
    pub fn step_watched(&mut self) -> Stepped {
        let stall = self.bus.cycles.m68k_wait_cpu_cycles != 0;
        let interrupt = !stall
            && !self.bus.vdp_has_bus()
            && self.m68k.takes_interrupt(self.bus.vdp.m68k_interrupt_level());
        let opcode = self.m68k.next_opcode();
        let frame = self.step() == VdpTickEffect::FrameComplete;
        if frame {
            self.leave_z80_wait();
            self.bus.start_frame();
            self.waits.forget();
            self.z80_waits.forget();
        }
        Stepped { interrupt: interrupt && !stall, opcode, frame }
    }

    /// Puts the sub CPU and the Mega CD's devices where the console is.
    pub fn catch_up(&mut self) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            mega_cd.catch_up_to_console();
        }
    }

    /// The console's master clock's cycles since power on.
    #[must_use]
    pub fn mclk_cycles(&self) -> u64 {
        self.bus.cycles.m68k_mclk_cycles
    }

    /// The master clock's cycles of a frame.
    #[must_use]
    pub fn frame_mclk_cycles(&self) -> u64 {
        let (clock, per) = self.frame_rate();
        self.master_clock() * per / clock
    }

    /// The console's processor's program counter.
    #[must_use]
    pub fn cpu_pc(&self) -> u32 {
        self.m68k.pc()
    }

    /// Goes on from this address, and reads its first word again.
    pub fn set_cpu_pc(&mut self, pc: u32) {
        self.m68k.set_pc(pc, &mut self.bus);
    }

    /// Its stack pointer, in the mode that it is in.
    #[must_use]
    pub fn cpu_sp(&self) -> u32 {
        self.m68k.stack_pointer()
    }

    /// Its registers.
    #[must_use]
    pub fn cpu_state(&self) -> CpuState {
        let cpu = &self.m68k;
        CpuState {
            data: cpu.data_registers(),
            address: cpu.address_registers(),
            usp: cpu.user_stack_pointer(),
            ssp: cpu.supervisor_stack_pointer(),
            sr: cpu.status_register(),
        }
    }

    /// Sets its registers, but for the program counter.
    pub fn set_cpu_state(&mut self, state: &CpuState) {
        let cpu = &mut self.m68k;
        cpu.set_status_register(state.sr);
        cpu.set_data_registers(state.data);
        cpu.set_address_registers(state.address, state.usp, state.ssp);
    }

    /// The console's memory, in words.
    pub fn ram_mut(&mut self) -> &mut [u16] {
        self.bus.memory.main_mut()
    }

    /// VRAM, CRAM and VSRAM, and the VDP's registers as a savestate has them.
    #[must_use]
    pub fn video_memories(&self) -> (&[u8], &[u16], &[u16], Vec<u8>) {
        self.bus.vdp.memories()
    }

    /// Word RAM, as it is kept.
    #[must_use]
    pub fn word_ram(&self) -> &[u8] {
        self.bus.mega_cd.as_ref().map_or(&[], |mega_cd| mega_cd.word_ram_bytes())
    }

    /// Word RAM, as it is kept.
    pub fn word_ram_mut(&mut self) -> &mut [u8] {
        self.bus.mega_cd.as_mut().map_or(&mut [], |mega_cd| mega_cd.word_ram())
    }

    /// PRG RAM, in words.
    pub fn prg_ram_mut(&mut self) -> &mut [u16] {
        self.bus.mega_cd.as_mut().map_or(&mut [], |mega_cd| mega_cd.prg_ram_mut())
    }

    /// The flags and words that both processors give each other ([`MegaCd::shared_words`]).
    #[must_use]
    pub fn shared_words(&self) -> [u8; 34] {
        self.bus.mega_cd.as_ref().map_or([0; 34], |mega_cd| mega_cd.shared_words())
    }

    /// Takes them.
    pub fn set_shared_words(&mut self, words: &[u8; 34]) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            mega_cd.set_shared_words(words);
        }
    }

    /// Starts boundary watching of sub CPU calls into `< $6000`.
    pub fn start_sub_watch(&mut self, filter: crate::firmware::SubWatchFilter) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            mega_cd.sub_watch().start(filter);
        }
    }

    /// Updates the frame number stored on recorded sub CPU boundary calls.
    pub fn set_sub_watch_frame(&mut self, frame: u32) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            mega_cd.sub_watch().set_frame(frame);
        }
    }

    /// Stops sub CPU boundary watching and returns all recorded calls.
    pub fn take_sub_watch(&mut self) -> Vec<crate::firmware::SubCallLog> {
        self.bus.mega_cd.as_mut().map_or_else(Vec::new, |mega_cd| mega_cd.sub_watch().take())
    }

    /// The master clock's cycles of a line.
    #[must_use]
    pub const fn line_mclk_cycles() -> u64 {
        vdp::MCLK_CYCLES_PER_SCANLINE
    }
}
