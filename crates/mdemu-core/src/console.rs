//! The console: a game is loaded, and then it runs a frame at a time.

use crate::bus::Bus;
use crate::cartridge::Cartridge;
use crate::input::{ControllerKind, Pad, Ports};
use crate::mega_cd::{BOOT_ID, Disc, Inserted, MegaCd, SECTOR, exception_at, security_region};
use crate::sound;
use crate::timing::MAX_WAIT_CPU_CYCLES;
use crate::vdp::{self, VdpTickEffect};
use crate::video::{Color, FrameSize, TimingMode};
use crate::waits::{Step, Waits, Z80Waits};
use forge_state::{StateIo, Stateful};
use md_m68000::M68000;
use md_z80::Z80;

/// Where a console was sold. It is what games can ask for, and how fast the console is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Region {
    /// NTSC, as in America.
    Americas,
    /// NTSC, as in Japan.
    Japan,
    /// PAL, as in Europe.
    Europe,
}

forge_state::state_enum!(Region { Americas, Japan, Europe });

impl Region {
    /// How fast its consoles are.
    #[must_use]
    pub fn timing(self) -> TimingMode {
        match self {
            Self::Americas | Self::Japan => TimingMode::Ntsc,
            Self::Europe => TimingMode::Pal,
        }
    }
}

/// What has to be the same for two runs to be the same.
#[derive(Debug, Clone, Copy, Default)]
pub struct Settings {
    /// Which console it is. Without one, it is the one that the cartridge says it is for.
    pub region: Option<Region>,
    /// A disc gets a 32X also when its header does not say that it is for one, as some that need
    /// one do not. Cartridges are not changed by this.
    pub disc_32x: bool,
    /// A disc gets a 128 KB backup RAM cartridge in the console's cartridge slot. Cartridges are
    /// not changed by this.
    pub ram_cartridge: bool,
    /// What is in the first two ports.
    pub controllers: [ControllerKind; 2],
    /// Whether TMSS hardware revision (`$A10001` bit 0) is reported.
    pub tmss: bool,
    /// What every byte of the console's memory holds when it is turned on.
    pub ram_fill: u8,
}

/// Why a file is not a game that can run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadError {
    /// It is too short to have a cartridge's header.
    TooShort,
    /// It is larger than any cartridge.
    TooLong,
    /// It is not a disc for a Mega CD, or its tracks are not as on any disc.
    NotADisc,
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::TooShort => "the file is too short to be a Mega Drive game",
            Self::TooLong => "the file is too long to be a Mega Drive game",
            Self::NotADisc => "it is not a Mega CD disc",
        })
    }
}

impl std::error::Error for LoadError {}

/// A processor that stopped ([`MegaDrive::stopped`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// It is the Mega CD's, and not the console's.
    pub sub_cpu: bool,
    /// The 68000's number of the exception.
    pub exception: u8,
}

#[cfg(feature = "firmware")]
mod firmware;
#[cfg(feature = "firmware")]
pub use firmware::{CpuState, Stepped};

/// A console with a cartridge.
#[derive(Debug, Clone)]
pub struct MegaDrive {
    m68k: M68000,
    z80: Z80,
    bus: Bus,
    ram_fill: u8,
    waits: Waits,
    z80_waits: Z80Waits,
    /// How often waits of the 68000 and of the Z80 were passed.
    #[cfg(test)]
    waits_passed: (u32, u32),
}

impl MegaDrive {
    /// Turns the console on with a game. `save` is what its battery memory had the last time
    /// ([`MegaDrive::save`]).
    ///
    /// # Errors
    ///
    /// When the file cannot be a cartridge.
    pub fn load(file: &[u8], save: Option<&[u8]>, settings: &Settings) -> Result<Self, LoadError> {
        let cartridge = Cartridge::new(file, save)?;
        let region = settings.region.unwrap_or(cartridge.region());
        Ok(Self::start(cartridge, None, region, settings))
    }

    /// Turns a console with a Mega CD on, with a disc in its drive. `save` is what its memory for
    /// saves had the last time ([`MegaDrive::save`]).
    ///
    /// # Errors
    ///
    /// When it is not a disc for a Mega CD.
    pub fn load_disc(
        mut disc: Box<dyn Disc>,
        save: Option<&[u8]>,
        settings: &Settings,
    ) -> Result<Self, LoadError> {
        // The first sector has a header as a cartridge's, after what every sector of data has
        let mut sector = [0; SECTOR];
        if !disc.read(0, &mut sector) || &sector[16..30] != b"SEGADISCSYSTEM" {
            return Err(LoadError::NotADisc);
        }
        let region = settings.region.or_else(|| security_region(&sector));
        let region = region.unwrap_or_else(|| Cartridge::header_region(&sector[16..]));
        let mut mega_cd =
            MegaCd::new(Some(Inserted::new(disc)?), region.timing(), settings.ram_cartridge);
        if let Some(save) = save {
            mega_cd.load_saves(save);
        }
        let with_32x = settings.disc_32x || Cartridge::header_needs_32x(&sector[16..]);
        let slot = Cartridge::none(region, with_32x);
        Ok(Self::start(slot, Some(mega_cd), region, settings))
    }

    #[cfg(test)]
    pub(crate) fn bus_for_tests(&mut self) -> &mut Bus {
        &mut self.bus
    }

    fn start(
        cartridge: Cartridge,
        mega_cd: Option<MegaCd>,
        region: Region,
        settings: &Settings,
    ) -> Self {
        let ports = Ports::new(settings.controllers);
        let mut bus = Bus::new(cartridge, mega_cd, region, ports, settings.ram_fill);
        bus.tmss = settings.tmss;
        // The console does not let TAS lock the bus, so it cannot write
        let mut console = Self {
            m68k: M68000::new(false),
            z80: Z80::new(),
            bus,
            ram_fill: settings.ram_fill,
            waits: Waits::new(),
            z80_waits: Z80Waits::new(),
            #[cfg(test)]
            waits_passed: (0, 0),
        };
        console.reset_m68k();
        console
    }

    fn reset_m68k(&mut self) {
        self.bus.m68k_reset = true;
        self.m68k.execute_instruction(&mut self.bus);
        self.bus.m68k_reset = false;
    }

    /// With a disc: which processor stopped, and with which of the 68000's exceptions, when the game
    /// has no handler for it. It stays so until a reset. A cartridge's game has its own.
    #[must_use]
    pub fn stopped(&self) -> Option<Stopped> {
        let mega_cd = self.bus.mega_cd.as_ref()?;
        let main = exception_at(self.m68k.pc(), false);
        let stopped = |sub_cpu, exception| Stopped { sub_cpu, exception };
        main.map(|exception| stopped(false, exception))
            .or_else(|| mega_cd.sub_cpu_stopped().map(|exception| stopped(true, exception)))
    }

    /// Presses the reset button. Memory stays as it is.
    pub fn reset(&mut self) {
        self.bus.reset();
        self.reset_m68k();
    }

    /// Changes what is in the first two ports.
    pub fn set_controllers(&mut self, kinds: [ControllerKind; 2]) {
        self.bus.ports.set_kinds(kinds);
    }

    /// Selects YM3438 (Model 2, `true`) or YM2612 (Model 1 with DAC ladder effect, `false`).
    pub fn set_ym3438(&mut self, enabled: bool) {
        self.bus.ym2612.set_ladder_effect(!enabled);
    }

    /// Sets FM and PSG mix percentages (100 = stock hardware balance).
    pub fn set_channel_volumes(&mut self, fm_percent: u16, psg_percent: u16) {
        self.bus.mixer.set_channel_volumes(fm_percent, psg_percent);
    }

    /// Lifts or restores the VDP's per-scanline sprite and sprite-pixel caps.
    pub fn set_no_sprite_limit(&mut self, enabled: bool) {
        self.bus.vdp.set_no_sprite_limit(enabled);
    }

    /// Sets the 68000 CPU overclock percentage (`100` = stock hardware).
    pub fn set_cpu_overclock(&mut self, percent: u32) {
        self.bus.cycles.set_overclock_percent(percent);
    }

    /// Enables or disables fast CD seek timing on Mega CD discs.
    pub fn set_cd_fast_seek(&mut self, fast: bool) {
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            mega_cd.set_fast_seek(fast);
        }
    }

    /// Enables or disables MD+ / MSU-MD register command capture at `$0003F7FA`..`$0003F7FE`.
    pub fn set_md_plus_enabled(&mut self, enabled: bool) {
        self.bus.md_plus_enabled = enabled;
        if !enabled {
            self.bus.md_plus_overlay_open = false;
            self.bus.md_plus_commands.clear();
        }
    }

    /// Drains any MD+ / MSU-MD 16-bit commands written during the last frame.
    pub fn drain_md_plus_commands(&mut self) -> Vec<u16> {
        if self.bus.md_plus_commands.is_empty() {
            Vec::new()
        } else {
            std::mem::take(&mut self.bus.md_plus_commands)
        }
    }

    /// Runs until the next picture is complete.
    pub fn run_frame(&mut self, pads: [Pad; 2]) {
        self.bus.start_frame();
        self.waits.forget();
        self.z80_waits.forget();
        self.bus.ports.set_pads(pads);
        while self.wait() != VdpTickEffect::FrameComplete
            && self.step() != VdpTickEffect::FrameComplete
        {}
        self.leave_z80_wait();
    }

    /// Passes a loop in which the 68000 only waits ([`crate::waits`]), if it is in one.
    #[inline]
    fn wait(&mut self) -> VdpTickEffect {
        let Some(steps) = self.waits.take() else { return VdpTickEffect::None };
        if self.bus.is_exact() {
            return VdpTickEffect::None;
        }
        #[cfg(test)]
        (self.waits_passed.0 += 1);
        let mut at = 0;
        let mut effect = VdpTickEffect::None;
        while effect == VdpTickEffect::None {
            if self.bus.cycles.z80_parked && self.bus.is_still() {
                at = self.wait_alone(&steps, at);
            }
            let step = &steps[at];
            let stall = self.bus.cycles.m68k_wait_cpu_cycles != 0;
            if !stall
                && (self.bus.stirred
                    || self.bus.vdp_has_bus()
                    || step.cpu.takes_interrupt(self.bus.vdp.m68k_interrupt_level()))
            {
                break;
            }
            self.bus.m68k_opcode = step.cpu.next_opcode();
            let cycles = if stall {
                self.bus.cycles.take_m68k_wait_cpu_cycles()
            } else {
                if let Some(open_bus) = step.open_bus {
                    self.bus.open_bus = open_bus;
                }
                at = if at + 1 == steps.len() { 0 } else { at + 1 };
                step.cycles
            };
            effect = self.pass(step.cpu.pc(), cycles, stall);
        }
        self.m68k.clone_from(&steps[at].cpu);
        self.waits.end(steps);
        effect
    }

    /// Passes steps of the loop until something could be seen, while nothing else runs. Gives the
    /// step that is next.
    fn wait_alone(&mut self, steps: &[Step], mut at: usize) -> usize {
        let bus = &mut self.bus;
        let level = bus.vdp.m68k_interrupt_level();
        if bus.stirred
            || bus.vdp_has_bus()
            || steps.iter().any(|step| step.cpu.takes_interrupt(level))
        {
            return at;
        }
        loop {
            let step = &steps[at];
            let stall = bus.cycles.m68k_wait_cpu_cycles != 0;
            // How long it stalls is only taken when it does
            let stall_cycles = bus.cycles.m68k_wait_cpu_cycles.min(MAX_WAIT_CPU_CYCLES);
            let cycles = if stall { stall_cycles } else { step.cycles };
            let pc = step.cpu.pc();
            if stall {
                bus.cycles.m68k_wait_cpu_cycles -= stall_cycles;
            }
            if !bus.pass_still(pc, cycles, stall) {
                if stall {
                    bus.cycles.m68k_wait_cpu_cycles += stall_cycles;
                }
                return at;
            }
            bus.m68k_opcode = step.cpu.next_opcode();
            if !stall {
                if let Some(open_bus) = step.open_bus {
                    bus.open_bus = open_bus;
                }
                at = if at + 1 == steps.len() { 0 } else { at + 1 };
            }
        }
    }

    /// Puts a parked Z80 where it is by now. What runs now has not passed yet.
    fn leave_z80_wait(&mut self) {
        let cycles = &mut self.bus.cycles;
        if cycles.z80_parked {
            cycles.z80_parked = false;
            #[cfg(test)]
            (self.waits_passed.1 += 1);
            let now = cycles.m68k_mclk_cycles - self.bus.running_mclk;
            (self.z80, cycles.z80_mclk_cycles) = self.z80_waits.leave(now);
        }
    }

    /// Runs an instruction of the 68000, and everything else for as long.
    #[inline]
    fn step(&mut self) -> VdpTickEffect {
        let bus = &mut self.bus;
        bus.m68k_opcode = self.m68k.next_opcode();

        let pc = self.m68k.pc();
        let wait = bus.cycles.m68k_wait_cpu_cycles != 0;
        let m68k_cycles = if wait {
            bus.cycles.take_m68k_wait_cpu_cycles()
        } else {
            // While the VDP has the bus, nothing is run
            bus.stirred |= bus.vdp_has_bus();
            self.waits.before(&self.m68k);
            #[cfg(feature = "trace")]
            crate::trace::before(crate::trace::Cpu::Console, pc);
            let cycles = self.m68k.execute_instruction(bus);
            #[cfg(feature = "trace")]
            crate::trace::after(
                crate::trace::Cpu::Console,
                self.m68k.pc(),
                self.m68k.data_registers(),
                self.m68k.address_registers(),
            );
            self.waits.after(pc, &self.m68k, cycles, bus.open_bus, &mut bus.stirred);
            cycles
        };
        self.pass(pc, m68k_cycles, wait)
    }

    /// Everything else runs for as long as the 68000's step took, which began at `pc`. `wait` says
    /// that it only stalled.
    #[inline]
    fn pass(&mut self, pc: u32, m68k_cycles: u32, wait: bool) -> VdpTickEffect {
        let bus = &mut self.bus;
        let halted = bus.vdp_has_bus();
        let in_vblank = bus.vdp.in_vblank();
        let mclk_cycles =
            bus.cycles.record_68k_instruction(pc, m68k_cycles, wait, halted, in_vblank);

        bus.running_mclk = mclk_cycles;
        // This step's time is already in the cycles
        if bus.z80_stirred && bus.cycles.z80_parked || bus.cycles.ends_z80_wait(0) {
            self.leave_z80_wait();
        }
        let bus = &mut self.bus;
        while !bus.cycles.z80_parked && bus.cycles.should_tick_z80() {
            if !bus.cycles.z80_halt {
                if self.z80.t_cycles_left() == 0 {
                    let (pc, at) = (self.z80.pc(), bus.cycles.z80_mclk_cycles);
                    self.z80_waits.before(&self.z80);
                    self.z80.tick(bus);
                    bus.z80_stirred |= bus.is_exact();
                    let (stirred, ym2612) = (&mut bus.z80_stirred, &mut bus.z80_read_ym2612);
                    if let Some(ym2612) =
                        self.z80_waits.after(pc, at, &mut self.z80, stirred, ym2612)
                    {
                        let end = bus.z80_wait_end(ym2612);
                        bus.cycles.z80_parked_until = end;
                        bus.cycles.z80_parked = end > bus.cycles.m68k_mclk_cycles;
                    }
                } else {
                    self.z80.tick(bus);
                }
            }
            bus.cycles.z80_cycle();
            // Nothing happens in the rest of its instruction
            if !bus.cycles.z80_halt {
                let passed = self.z80.pass(bus.cycles.z80_cycles_due());
                bus.cycles.pass_z80_cycles(passed);
            }
        }

        bus.running_mclk = 0;

        bus.tick_components(m68k_cycles, mclk_cycles, wait)
    }

    /// The last picture, a row after another, and its size. The size can change at any frame.
    #[must_use]
    pub fn picture(&self) -> (&[Color], FrameSize) {
        let size = self.bus.vdp.frame_size();
        if let Some(picture) = self.bus.s32x.as_ref().and_then(|s32x| s32x.picture(size)) {
            return picture;
        }
        (&self.bus.vdp.frame_buffer()[..(size.width * size.height) as usize], size)
    }

    /// The last frame's sound: 16 bits, left and right in turn.
    #[must_use]
    pub fn sound(&self) -> &[i16] {
        self.bus.mixer.output()
    }

    /// How many samples a second has for each side, as a fraction. It stays the same.
    #[must_use]
    pub fn sound_rate(&self) -> (u64, u64) {
        (self.master_clock(), sound::CYCLES)
    }

    /// How many frames a second has, as a fraction. It is different when a game draws two fields.
    #[must_use]
    pub fn frame_rate(&self) -> (u64, u64) {
        // In halves of a line, as a field can have half of one
        let half_lines = (self.bus.vdp.average_scanlines_per_frame() * 2.0) as u64;
        (self.master_clock() * 2, vdp::MCLK_CYCLES_PER_SCANLINE * half_lines)
    }

    fn master_clock(&self) -> u64 {
        self.bus.region.timing().master_clock()
    }

    /// Which console it is.
    #[must_use]
    pub fn region(&self) -> Region {
        self.bus.region
    }

    /// The 68000's memory, in words.
    #[must_use]
    pub fn ram(&self) -> &[u16] {
        self.bus.memory.main()
    }

    /// The memory of the Mega CD's own 68000, in words, when there is one.
    #[must_use]
    pub fn prg_ram(&self) -> Option<&[u16]> {
        self.bus.mega_cd.as_ref().map(|mega_cd| mega_cd.prg_ram())
    }

    /// The 32X's memory, in words, when there is one.
    #[must_use]
    pub fn sdram(&self) -> Option<&[u16]> {
        self.bus.s32x.as_ref().map(|s32x| s32x.sdram())
    }

    /// What has to be kept for the game when the console is turned off. It is empty when the
    /// cartridge keeps nothing.
    #[must_use]
    pub fn save(&self) -> &[u8] {
        match &self.bus.mega_cd {
            Some(mega_cd) => mega_cd.saves(),
            None => self.bus.cartridge.save(),
        }
    }

    /// Puts back what was kept, and says whether it fits the cartridge.
    pub fn load_save(&mut self, save: &[u8]) -> bool {
        match &mut self.bus.mega_cd {
            Some(mega_cd) => mega_cd.load_saves(save),
            None => self.bus.cartridge.load_save(save),
        }
    }

    /// Whether that was written since the last time this was asked.
    pub fn take_save_written(&mut self) -> bool {
        match &mut self.bus.mega_cd {
            Some(mega_cd) => mega_cd.take_saves_written(),
            None => self.bus.cartridge.take_save_written(),
        }
    }

    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"CONS", 1, |io, _| {
            let mut region = self.bus.region;
            region.state(io);
            if region != self.bus.region {
                io.fail("the state is from a console of another region");
            }
            self.ram_fill.state(io);
        });
        self.m68k.state(io);
        self.z80.state(io);
        io.section(*b"BUS ", 1, |io, _| self.bus.state(io));
        if let Some(s32x) = &mut self.bus.s32x {
            io.section(*b"32X ", 1, |io, _| s32x.state(io));
        }
        if let Some(mega_cd) = &mut self.bus.mega_cd {
            io.section(*b"MCD ", 2, |io, version| {
                // The first version did not say which boot code it was from, so it cannot be used
                let mut boot = if version < 2 { 0 } else { BOOT_ID };
                if version >= 2 {
                    boot.state(io);
                }
                if boot == BOOT_ID {
                    mega_cd.state(io);
                } else {
                    io.fail("the state is from another version of mdemu's Mega CD code");
                }
            });
        }
        if io.loading() && !self.bus.is_sane() {
            io.fail("the state has values that no console can have");
        }
    }

    /// Everything that can change, and nothing of the game's file.
    #[must_use]
    pub fn save_state(&mut self) -> Vec<u8> {
        let mut io = StateIo::save();
        self.state(&mut io);
        io.into_bytes()
    }

    /// Goes on from a state of the same game. One that cannot be used changes nothing.
    ///
    /// # Errors
    ///
    /// Why it cannot be used.
    pub fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let tags = forge_state::check(state)?;
        let mut expected = vec![*b"CONS", *b"M68K", *b"Z80 ", *b"BUS "];
        expected.extend(self.bus.s32x.is_some().then_some(*b"32X "));
        expected.extend(self.bus.mega_cd.is_some().then_some(*b"MCD "));
        if tags != expected {
            return Err("it is not a state of this console".into());
        }
        let before = self.save_state();
        let mut io = StateIo::load(state.to_vec());
        self.state(&mut io);
        let Some(error) = io.failed().map(str::to_owned) else { return Ok(()) };
        self.state(&mut StateIo::load(before));
        Err(error)
    }
}

#[cfg(test)]
mod tests;
