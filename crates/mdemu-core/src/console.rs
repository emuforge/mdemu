//! The console: a game is loaded, and then it runs a frame at a time.

use crate::bus::Bus;
use crate::cartridge::Cartridge;
use crate::input::{ControllerKind, Pad, Ports};
use crate::mega_cd::{BOOT_ID, Disc, Inserted, MegaCd, SECTOR, exception_at, security_region};
use crate::sound;
use crate::vdp::{self, VdpTickEffect};
use crate::video::{Color, FrameSize, TimingMode};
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
    /// What is in the first two ports.
    pub controllers: [ControllerKind; 2],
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

/// A console with a cartridge.
#[derive(Debug)]
pub struct MegaDrive {
    m68k: M68000,
    z80: Z80,
    bus: Bus,
    ram_fill: u8,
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
        let mut mega_cd = MegaCd::new(Some(Inserted::new(disc)?), region.timing());
        if let Some(save) = save {
            mega_cd.load_saves(save);
        }
        let slot = Cartridge::none(region, Cartridge::header_needs_32x(&sector[16..]));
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
        let bus = Bus::new(cartridge, mega_cd, region, ports, settings.ram_fill);
        // The console does not let TAS lock the bus, so it cannot write
        let mut console =
            Self { m68k: M68000::new(false), z80: Z80::new(), bus, ram_fill: settings.ram_fill };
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

    /// Runs until the next picture is complete.
    pub fn run_frame(&mut self, pads: [Pad; 2]) {
        self.bus.mixer.start_frame();
        self.bus.ports.set_pads(pads);
        while self.step() != VdpTickEffect::FrameComplete {}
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
            self.m68k.execute_instruction(bus)
        };

        let halted = bus.vdp.should_halt_cpu();
        let mclk_cycles = bus.cycles.record_68k_instruction(pc, m68k_cycles, wait, halted);

        while bus.cycles.should_tick_z80() {
            if !bus.cycles.z80_halt {
                self.z80.tick(bus);
            }
            bus.cycles.z80_cycle();
            // Nothing happens in the rest of its instruction
            if !bus.cycles.z80_halt {
                let passed = self.z80.pass(bus.cycles.z80_cycles_due());
                bus.cycles.pass_z80_cycles(passed);
            }
        }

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
