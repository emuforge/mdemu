//! What the two processors are connected to, and what happens between their instructions.
//!
//! From jgenesis's `genesis-core`. What is in the cartridge slot, and later an add-on, is reached
//! through [`Bus::read_slot`], [`Bus::write_slot`] and [`DmaView`] alone.

use crate::Region;
use crate::cartridge::Cartridge;
use crate::input::Ports;
use crate::mega_cd::MegaCd;
use crate::memory::Memory;
use crate::psg::Sn76489;
use crate::s32x::Sega32X;
use crate::sound::Mixer;
use crate::timing::{self, CycleCounters};
use crate::vdp::{self, Vdp, VdpBusView, VdpTickEffect};
use crate::video::TimingMode;
use crate::ym2612::Ym2612;
use md_bits::{GetBit, U16Ext};
use md_z80::InterruptLine;
use std::{cmp, mem};

/// What a console with a 32X has at $A130EC.
const MARS: [u8; 4] = *b"MARS";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Z80BankRegister {
    bank_number: u32,
}

forge_state::state_struct!(Z80BankRegister { bank_number });

impl Z80BankRegister {
    const BITS: u8 = 9;

    pub fn map_to_68k_address(self, z80_address: u16) -> u32 {
        (self.bank_number << 15) | u32::from(z80_address & 0x7FFF)
    }

    pub fn write_bit(&mut self, bit: bool) {
        self.bank_number = (self.bank_number >> 1) | (u32::from(bit) << (Self::BITS - 1));
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Z80Signals {
    busreq: bool,
    reset: bool,
}

forge_state::state_struct!(Z80Signals { busreq, reset });

impl Default for Z80Signals {
    fn default() -> Self {
        Self { busreq: false, reset: true }
    }
}

impl Z80Signals {
    fn busack(self) -> bool {
        self.busreq && !self.reset
    }
}

/// What an instruction of the 68000 writes, which happens after its time has passed.
#[derive(Debug, Clone, Default)]
pub struct PendingWrites {
    byte: Vec<(u32, u8)>,
    word: Vec<(u32, u16)>,
}

forge_state::state_struct!(PendingWrites { byte, word });

/// What the VDP reads from when it copies memory.
struct DmaView<'bus> {
    s32x: Option<&'bus Sega32X>,
    mega_cd: Option<&'bus mut MegaCd>,
    cartridge: &'bus mut Cartridge,
    memory: &'bus Memory,
    open_bus: &'bus mut u16,
}

impl VdpBusView for DmaView<'_> {
    fn read_word_for_dma(&mut self, address: u32) -> u16 {
        match address {
            0x000000..=0x3FFFFF if let Some(mega_cd) = &mut self.mega_cd => {
                mega_cd.read_word_for_dma(address, self.open_bus)
            }
            0x000000..=0x3FFFFF if self.s32x.is_none_or(Sega32X::cartridge_in_place) => {
                self.cartridge.read_word_for_dma(address, self.open_bus)
            }
            0xE00000..=0xFFFFFF => self.memory.read_main::<true>(address),
            _ => *self.open_bus,
        }
    }
}

/// A switch for tests, which is always off in a build that is not one.
#[derive(Clone, Debug, Default)]
pub struct Exact {
    #[cfg(test)]
    pub on: bool,
}

impl Exact {
    #[cfg(test)]
    pub fn is_on(&self) -> bool {
        self.on
    }

    #[cfg(not(test))]
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub const fn is_on(&self) -> bool {
        false
    }
}

#[derive(Clone, Debug)]
pub struct Bus {
    pub cartridge: Cartridge,
    /// It has a section of its own in a savestate, and only when it is there.
    pub s32x: Option<Box<Sega32X>>,
    /// So does this.
    pub mega_cd: Option<Box<MegaCd>>,
    pub memory: Memory,
    pub vdp: Vdp,
    pub psg: Sn76489,
    pub ym2612: Ym2612,
    pub ports: Ports,
    pub z80_bank: Z80BankRegister,
    pub z80_signals: Z80Signals,
    pub pending_writes: PendingWrites,
    pub cycles: CycleCounters,
    pub open_bus: u16,
    pub m68k_opcode: u16,
    pub m68k_reset: bool,
    pub mixer: Mixer,
    pub region: Region,
    /// How many master clock cycles the VDP is behind. It is 0 between two frames.
    behind: u64,
    /// Until it is so far behind, nothing can be seen that it would do ([`Vdp::quiet_mclk`]).
    /// At 0, it does not get behind.
    quiet: u64,
    /// The same, but for everything that runs beside the processors. It is 0 when any of that has
    /// to run at each step, and else it is `quiet`.
    still: u64,
    /// Whether a timer of the ports could be counting.
    ports_count: bool,
    /// How long the 68000's instruction takes that the Z80 now runs beside. Its time has not
    /// passed yet for the others.
    pub running_mclk: u64,
    /// Something happened that a program can wait for, or that happens again each time that it
    /// does: anything but reading memory that only a write changes.
    pub stirred: bool,
    /// The same for the Z80. Its bus and reset lines and its interrupt count too.
    pub z80_stirred: bool,
    /// What the Z80 last read from the YM2612. Another value stirs it.
    z80_ym2612: u8,
    /// Whether it read that since it last went back.
    pub z80_read_ym2612: bool,
    /// Its interrupt line after the last access or event of the VDP.
    z80_interrupt: md_z80::InterruptLine,
    /// Before this address, there is only the cartridge's program ([`Cartridge::plain_end`]).
    plain_end: u32,
    /// Only tests can change this.
    pub exact: Exact,
    /// What the processor wrote to the ports ([`crate::firmware`]).
    pub firmware_writes: crate::firmware::Writes,
    /// Whether TMSS revision bit is exposed in `$A10001`.
    pub tmss: bool,
    /// Whether MD+ / MSU-MD overlay commands at `$0003F7FA`..`$0003F7FE` are captured.
    pub md_plus_enabled: bool,
    /// Whether the MD+ overlay is currently unlocked via `0xCD54` at `$0003F7FA`.
    pub md_plus_overlay_open: bool,
    /// Pending 16-bit MD+ commands written to `$0003F7FE` while the overlay is unlocked.
    pub md_plus_commands: Vec<u16>,
}

forge_state::state_struct!(Bus {
    cartridge, memory, vdp, psg, ym2612, ports, z80_bank, z80_signals, pending_writes, cycles,
    open_bus, m68k_opcode, m68k_reset, mixer,
} skip { s32x, mega_cd, region, behind, quiet, still, ports_count, running_mclk, stirred, z80_stirred, z80_ym2612, z80_read_ym2612, z80_interrupt, plain_end, exact, firmware_writes, tmss, md_plus_enabled, md_plus_overlay_open, md_plus_commands });

impl Bus {
    pub fn new(
        cartridge: Cartridge,
        mega_cd: Option<MegaCd>,
        region: Region,
        ports: Ports,
        ram_fill: u8,
    ) -> Self {
        let timing = region.timing();
        // With a disc, there is no cartridge in it
        let in_slot = mega_cd.is_none();
        let s32x = cartridge.needs_32x().then(|| Box::new(Sega32X::new(timing, in_slot)));
        let plain_end = if s32x.is_none() && in_slot { cartridge.plain_end() } else { 0 };
        Self {
            vdp: Vdp::new(timing, s32x.is_some()),
            cartridge,
            s32x,
            mega_cd: mega_cd.map(Box::new),
            memory: Memory::new(ram_fill),
            psg: Sn76489::new(),
            ym2612: Ym2612::new(),
            ports,
            z80_bank: Z80BankRegister::default(),
            z80_signals: Z80Signals::default(),
            pending_writes: PendingWrites::default(),
            cycles: CycleCounters::new(),
            open_bus: 0,
            m68k_opcode: 0,
            m68k_reset: true,
            mixer: Mixer::new(timing),
            region,
            behind: 0,
            quiet: 0,
            still: 0,
            ports_count: true,
            running_mclk: 0,
            stirred: false,
            z80_stirred: false,
            z80_ym2612: 0,
            z80_read_ym2612: false,
            z80_interrupt: InterruptLine::High,
            plain_end,
            exact: Exact::default(),
            firmware_writes: crate::firmware::Writes::default(),
            tmss: false,
            md_plus_enabled: false,
            md_plus_overlay_open: false,
            md_plus_commands: Vec::new(),
        }
    }

    /// Whether what was loaded can be what a machine that runs has. What is worked out from
    /// other things is made again.
    pub fn is_sane(&mut self) -> bool {
        self.cycles.is_sane()
            && self.mixer.is_sane()
            && self.psg.is_sane()
            && self.ym2612.is_sane()
            && self.vdp.is_sane()
            && self.pending_writes.byte.len() + self.pending_writes.word.len() < 1024
            && self.z80_bank.bank_number < 1 << Z80BankRegister::BITS
            && self
                .s32x
                .as_ref()
                .is_none_or(|s32x| s32x.is_sane(self.vdp.scanline(), self.vdp.scanline_mclk()))
            && self.mega_cd.as_ref().is_none_or(|mega_cd| mega_cd.is_sane())
    }

    /// The reset button.
    pub fn reset(&mut self) {
        if let Some(s32x) = &mut self.s32x {
            s32x.reset(&mut self.cartridge);
        }
        if let Some(mega_cd) = &mut self.mega_cd {
            mega_cd.reset();
        }
        self.z80_signals = Z80Signals::default();
        self.sync_ym2612();
        self.ym2612.reset();
    }

    /// Everything but the processors, for as long as the 68000 just took.
    #[inline]
    pub fn tick_components(
        &mut self,
        m68k_cycles: u32,
        mclk_cycles: u64,
        m68k_wait: bool,
    ) -> VdpTickEffect {
        self.behind += mclk_cycles;
        if self.behind < self.still {
            self.apply_pending_writes();
            return VdpTickEffect::None;
        }

        self.cartridge.tick(m68k_cycles);
        if self.ports_count {
            self.ports.tick(m68k_cycles);
            self.ports_count = self.ports.is_counting();
        }

        if self.behind < self.quiet {
            self.tick_slot(mclk_cycles);
            if !m68k_wait {
                self.vdp.update_interrupt_latches();
                self.still = self.still_mclk();
            }
            self.apply_pending_writes();
            return VdpTickEffect::None;
        }
        // All but this instruction's time was quiet, and this is as if it was never behind
        self.vdp.pass_quiet(self.behind - mclk_cycles);
        self.behind = 0;

        let effect = self.vdp.tick(
            mclk_cycles,
            &mut DmaView {
                s32x: self.s32x.as_deref(),
                mega_cd: self.mega_cd.as_deref_mut(),
                cartridge: &mut self.cartridge,
                memory: &self.memory,
                open_bus: &mut self.open_bus,
            },
        );

        // Nothing needs the samples before, and many at once take less time
        if effect == VdpTickEffect::FrameComplete {
            self.mix_sound();
        }

        self.tick_slot(mclk_cycles);

        check_for_long_dma_skip(&self.vdp, &mut self.cycles);

        if !m68k_wait {
            self.vdp.update_interrupt_latches();
        }

        self.apply_pending_writes();

        if effect == VdpTickEffect::FrameComplete
            && let Some(mega_cd) = &mut self.mega_cd
        {
            mega_cd.end_frame();
        }
        if effect == VdpTickEffect::FrameComplete
            && let Some(s32x) = &mut self.s32x
        {
            s32x.composite_frame(&mut self.vdp, &mut self.cartridge);
        }

        self.quiet = if self.is_exact() { 0 } else { self.vdp.quiet_mclk() };
        self.still = self.still_mclk();
        let z80_interrupt = self.vdp.z80_interrupt_line();
        self.z80_stirred |= z80_interrupt != self.z80_interrupt;
        self.z80_interrupt = z80_interrupt;
        effect
    }

    /// What is in the cartridge slot or beside the console. The 68000 sees it at each instruction.
    #[inline]
    fn tick_slot(&mut self, mclk_cycles: u64) {
        if let Some(mega_cd) = &mut self.mega_cd {
            mega_cd.tick(mclk_cycles);
        }

        if let Some(s32x) = &mut self.s32x {
            s32x.tick(mclk_cycles, self.vdp.scanlines_in_current_frame(), &mut self.cartridge);
        }
    }

    /// Brings the VDP up to date before an access, which can change when something can be seen. The instruction that is running goes on without getting behind.
    fn catch_up(&mut self) {
        self.vdp.pass_quiet(mem::take(&mut self.behind));
        (self.quiet, self.still) = (0, 0);
    }

    /// A frame begins. Between two, states can be loaded, and other things can change.
    pub fn start_frame(&mut self) {
        debug_assert_eq!(self.behind, 0);
        (self.quiet, self.still, self.ports_count) = (0, 0, true);
        (self.stirred, self.z80_stirred) = (true, true);
        self.mixer.start_frame();
    }

    /// Whether nothing gets behind, and no wait is passed, as in a test that compares both.
    #[inline(always)]
    pub fn is_exact(&self) -> bool {
        self.exact.is_on()
    }

    /// Whether only the 68000 runs, and time changes nothing else that can be seen while it is
    /// quiet, when the Z80 is parked.
    #[inline]
    pub fn is_still(&self) -> bool {
        self.still != 0 && !self.z80_stirred
    }

    /// See `still`. Only an access can change it, and that sets it to 0.
    fn still_mclk(&self) -> u64 {
        let still = self.mega_cd.is_none()
            && self.s32x.is_none()
            && self.cartridge.is_steady()
            && !self.ports_count
            && self.vdp.interrupt_latches_are_set();
        if still { self.quiet } else { 0 }
    }

    /// When [`Bus::is_still`] is true, passes a step of the 68000. Says whether it did: not
    /// when something could be seen at its end.
    #[inline]
    pub fn pass_still(&mut self, pc: u32, m68k_cycles: u32, wait: bool) -> bool {
        let mclk = u64::from(m68k_cycles) * timing::M68K_DIVIDER;
        if self.behind + mclk >= self.quiet || self.cycles.ends_z80_wait(mclk) {
            return false;
        }
        let in_vblank = self.vdp.in_vblank();
        self.behind += self.cycles.record_68k_instruction(pc, m68k_cycles, wait, false, in_vblank);
        true
    }

    /// Whether the VDP has the bus, so that the 68000 waits. It does not while it can be behind.
    #[inline]
    pub fn vdp_has_bus(&self) -> bool {
        self.quiet == 0 && self.vdp.should_halt_cpu()
    }

    /// The 68000 writes to this address at the end of its instruction. When that is the VDP, all
    /// of the instruction's time has to pass exactly before that.
    #[inline]
    fn before_write(&mut self, address: u32) {
        self.stirred = true;
        if (0xC00000..0xE00000).contains(&(address & 0xFFFFFF)) && !is_psg(address) {
            self.catch_up();
        }
    }

    fn apply_pending_writes(&mut self) {
        if self.pending_writes.byte.is_empty() && self.pending_writes.word.is_empty() {
            return;
        }

        // None of these writes adds another one
        for n in 0..self.pending_writes.byte.len() {
            let (address, value) = self.pending_writes.byte[n];
            self.apply_write::<false>(address, value.into());
        }
        for n in 0..self.pending_writes.word.len() {
            let (address, value) = self.pending_writes.word[n];
            self.apply_write::<true>(address, value);
        }
        self.pending_writes.byte.clear();
        self.pending_writes.word.clear();
    }

    /// Reads what is in the cartridge slot: the cartridge's memory, the SVP's registers, or a 32X
    /// and the cartridge in it.
    #[inline]
    pub(crate) fn read_slot<const WORD: bool>(&mut self, address: u32) -> u16 {
        if let Some(mega_cd) = &mut self.mega_cd {
            match address {
                0x000000..=0x7FFFFF => return mega_cd.read::<WORD>(address),
                0xA12000..=0xA12FFF => return mega_cd.read_register::<WORD>(address),
                _ => {}
            }
        }
        let (cartridge, open_bus) = (&mut self.cartridge, self.open_bus);
        if let Some(s32x) = &mut self.s32x {
            match address {
                0x000000..=0x3FFFFF if s32x.adapter_enabled() => {
                    return s32x.m68k_read_cartridge::<WORD>(address, open_bus, cartridge);
                }
                0x800000..=0x9FFFFF if s32x.adapter_enabled() => {
                    return s32x.m68k_read_memory::<WORD>(address, open_bus, cartridge);
                }
                0xA130EC..=0xA130EF => {
                    // Games look for this to know that there is a 32X
                    let i = (address & 3) as usize;
                    return if WORD {
                        u16::from_be_bytes([MARS[i & 2], MARS[i | 1]])
                    } else {
                        MARS[i].into()
                    };
                }
                0xA15000..=0xA15FFF => {
                    return s32x.m68k_read_register::<WORD>(address, open_bus, cartridge);
                }
                _ => {}
            }
        }
        match address {
            0x000000..=0x7FFFFF | 0xA15000..=0xA15FFF => cartridge.read::<WORD>(address, open_bus),
            _ if WORD => open_bus,
            _ => open_bus.be_byte(address & 1).into(),
        }
    }

    /// Writes to it: its memory, or registers at $A13000 or (the SVP's or the 32X's) at $A15000.
    #[inline]
    pub(crate) fn write_slot<const WORD: bool>(&mut self, address: u32, value: u16) {
        if let Some(mega_cd) = &mut self.mega_cd {
            match address {
                0x000000..=0x7FFFFF => return mega_cd.write::<WORD>(address, value),
                0xA12000..=0xA12FFF => return mega_cd.write_register::<WORD>(address, value),
                _ => {}
            }
        }
        if let Some(s32x) = &mut self.s32x {
            let cartridge = &mut self.cartridge;
            match address {
                0x000000..=0x3FFFFF if s32x.adapter_enabled() => {
                    return s32x.m68k_write_cartridge::<WORD>(address, value, cartridge);
                }
                0x800000..=0x9FFFFF if s32x.adapter_enabled() => {
                    return s32x.m68k_write_memory::<WORD>(address, value, cartridge);
                }
                0xA15000..=0xA15FFF => {
                    return s32x.m68k_write_register::<WORD>(address, value, cartridge);
                }
                // It could change what the SH-2s read
                _ => s32x.catch_up(cartridge),
            }
        }
        self.cartridge.write::<WORD>(address, value);
    }

    fn m68k_read<const WORD: bool>(&mut self, address: u32) -> u16 {
        let address = address & 0xFFFFFF;

        // Nearly all reads are of these two
        let word = if address >= 0xE00000 {
            Some(self.memory.read_main::<true>(address))
        } else if address < self.plain_end && !self.md_plus_overlay_open {
            self.cartridge.program(address)
        } else {
            None
        };
        let Some(word) = word else { return self.m68k_read_other::<WORD>(address) };
        if WORD {
            self.open_bus = word;
            word
        } else {
            let byte = word.be_byte(address & 1);
            self.open_bus.set_msb(byte);
            byte.into()
        }
    }

    /// The program, where it is not in the cartridge's plain part.
    #[inline(never)]
    fn read_other_program(&mut self, address: u32) -> u16 {
        if let (Some(mega_cd), 0x200000..=0x3FFFFF) = (&mut self.mega_cd, address) {
            // The same as below, where this is looked for after all else
            self.stirred = true;
            self.open_bus = mega_cd.read::<true>(address);
            return self.open_bus;
        }
        self.m68k_read::<true>(address)
    }

    #[inline(never)]
    fn m68k_read_other<const WORD: bool>(&mut self, address: u32) -> u16 {
        // Only the 68000's and the Z80's writes change what is read here, and which part of it is
        let only_writes_change_it = match address {
            0x000000..=0x01FFFF if self.mega_cd.is_some() => true,
            0x000000..=0x3FFFFF => self.mega_cd.is_none() && self.cartridge.is_steady(),
            0x880000..=0x9FFFFF => self.s32x.is_some(),
            0xE00000..=0xFFFFFF => true,
            _ => false,
        };
        self.stirred |= !only_writes_change_it;

        if self.md_plus_enabled
            && self.md_plus_overlay_open
            && matches!(address, 0x0003F7FC..=0x0003F7FF)
        {
            self.open_bus = 0;
            return 0;
        }

        let value = match address {
            0x000000..=0x9FFFFF
            | 0xA12000..=0xA12FFF
            | 0xA130EC..=0xA130EF
            | 0xA15000..=0xA15FFF => self.read_slot::<WORD>(address),
            0xA00000..=0xA0FFFF if self.z80_signals.busack() => {
                // Z80 memory map; 68k can only access when the Z80 is running and removed from the bus
                self.cycles.record_68k_z80_bus_access();

                // For 68k access, $8000-$FFFF mirrors $0000-$7FFF
                let byte =
                    <Self as md_z80::BusInterface>::read_memory(self, (address & 0x7FFF) as u16);
                // All Z80 access is byte-size; word reads mirror the byte in both MSB and LSB
                if WORD { u16::from_ne_bytes([byte; 2]) } else { byte.into() }
            }
            0xA10000..=0xA1001F => {
                // I/O ports, even addresses mirror odd addresses
                let byte = match address | 1 {
                    0xA10001 => self.version(),
                    port => self.ports.read(port),
                };
                if WORD { u16::from_ne_bytes([byte; 2]) } else { byte.into() }
            }
            0xA11100 => {
                // Bit 8 is Z80 BUSACK (active low), other bits are unused
                let busack_bit = u16::from(!self.z80_signals.busack()) << 8;

                // Unused bits should read open bus; Danny Sullivan's Indy Heat (Proto) and Time Killers
                // depend on this or they will fail to boot
                let busack_word = busack_bit | (self.open_bus & !(1 << 8));
                if WORD { busack_word } else { busack_word.msb().into() }
            }
            0xC00000..=0xC0001F => self.read_vdp::<WORD>(address),
            0xE00000..=0xFFFFFF => self.memory.read_main::<WORD>(address),
            _ if WORD => self.open_bus,
            _ => self.open_bus.be_byte(address & 1).into(),
        };

        if WORD {
            self.open_bus = value;
        } else {
            // TODO this is probably not right, probably depends on memory region
            self.open_bus.set_msb(value as u8);
        }

        value
    }

    /// $A10001: what kind of console it is. The last four bits are for a first model, and the
    /// bit before them says that there is no Mega CD.
    fn version(&self) -> u8 {
        (u8::from(self.region != Region::Japan) << 7)
            | (u8::from(self.region.timing() == TimingMode::Pal) << 6)
            | (u8::from(self.mega_cd.is_none()) << 5)
            | u8::from(self.tmss)
    }

    fn apply_write<const WORD: bool>(&mut self, address: u32, value: u16) {
        let address = address & 0xFFFFFF;

        if self.md_plus_enabled && WORD {
            if address == 0x0003F7FA {
                self.md_plus_overlay_open = value == 0xCD54;
                return;
            }
            if self.md_plus_overlay_open && address == 0x0003F7FE {
                self.md_plus_commands.push(value);
                return;
            }
        }

        match address {
            // $A13000 and $A15000 are registers of some cartridges
            0x000000..=0x9FFFFF | 0xA12000..=0xA13FFF | 0xA15000..=0xA15FFF => {
                self.write_slot::<WORD>(address, value);
            }
            0xA00000..=0xA0FFFF if self.z80_signals.busack() => {
                // Z80 memory map; writable by the 68k only when the Z80 is removed from the bus
                // and not reset
                self.cycles.record_68k_z80_bus_access();

                // Word-size writes write the MSB as a byte-size write
                let byte = if WORD { value.msb() } else { value as u8 };

                // For 68k access, $8000-$FFFF mirrors $0000-$7FFF
                <Self as md_z80::BusInterface>::write_memory(self, (address & 0x7FFF) as u16, byte);
            }
            // I/O ports, even addresses mirror odd addresses
            0xA10000..=0xA1001F => {
                self.ports.write(address | 1, value as u8);
                // This can start its timers
                (self.still, self.ports_count) = (0, true);
            }
            0xA11100 => {
                let busreq = value.bit(if WORD { 8 } else { 0 });
                self.z80_stirred |= busreq != self.z80_signals.busreq;
                self.z80_signals.busreq = busreq;
            }
            0xA11200 => self.set_z80_reset(!value.bit(if WORD { 8 } else { 0 })),
            0xC00000..=0xC0001F => self.write_vdp_psg::<WORD>(address, value),
            0xE00000..=0xFFFFFF => self.memory.write_main::<WORD>(address, value),
            _ => {}
        }
    }

    fn read_vdp<const WORD: bool>(&mut self, address: u32) -> u16 {
        self.catch_up();
        let word = match address & 0x1F {
            0x00..=0x03 => self.vdp.read_data(),
            0x04..=0x07 => {
                // Highest 6 bits of VDP status register are open bus; VDPFIFOTesting DMA busy flag tests
                // depend on this
                self.vdp.read_status(self.m68k_opcode, timing::M68K_DIVIDER)
                    | (self.open_bus & 0xFC00)
            }
            0x08..=0x0B => self.vdp.hv_counter(self.m68k_opcode, timing::M68K_DIVIDER),
            0x0C..=0x1F => {
                // PSG / unused space; PSG is not readable
                self.open_bus
            }
            _ => unreachable!("address & 0x1F is always <= 0x1F"),
        };

        if WORD { word } else { word.to_be_bytes()[(address & 1) as usize].into() }
    }

    fn write_vdp_psg<const WORD: bool>(&mut self, address: u32, value: u16) {
        if !is_psg(address) {
            self.catch_up();
        }
        // Byte-size VDP writes duplicate the byte into a word
        let vdp_word = if WORD { value } else { (value & 0xFF) | (value << 8) };

        match address & 0x1F {
            0x00..=0x03 => self.vdp.write_data(vdp_word),
            0x04..=0x07 => self.vdp.write_control(vdp_word),
            0x10..=0x17 if WORD || address.bit(0) => {
                self.sync_psg();
                self.psg.write(value as u8);
            }
            0x1C..=0x1D => self.vdp.write_debug_register(vdp_word),
            _ => {}
        }
    }

    fn set_z80_reset(&mut self, z80_reset: bool) {
        if !self.z80_signals.reset && z80_reset {
            // Z80 RESET also resets the YM2612
            // Fantastic Dizzy depends on this or music will not mute correctly when you pause the game
            self.sync_ym2612();
            self.ym2612.reset();
        }

        self.z80_stirred |= z80_reset != self.z80_signals.reset;
        self.z80_signals.reset = z80_reset;
    }

    /// Mixes all the sound that there is until now. How often that is done changes nothing in what
    /// comes out, and in what is left at the end.
    pub fn mix_sound(&mut self) {
        self.sync_ym2612();
        self.cycles.ym2612_drained();
        self.sync_psg();

        self.mixer.push_psg(self.psg.drain_samples());
        self.mixer.push_ym2612(self.ym2612.drain_output_samples());
        self.mixer.mix(
            self.s32x.as_mut().map(|s32x| s32x.sound(&mut self.cartridge)),
            self.mega_cd.as_mut().map(|mega_cd| mega_cd.sound()),
        );
    }

    /// Brings the PSG up to date, for a write or a frame's end. Where the Z80 writes, the 68000's
    /// instruction has not passed yet for it.
    fn sync_psg(&mut self) {
        let until = self.cycles.m68k_mclk_cycles - self.running_mclk;
        self.psg.pass(self.cycles.take_psg_cycles(until));
    }

    /// Until when a loop of the Z80 that was just found does nothing else. `read_ym2612` says
    /// whether it reads the YM2612: that has to be as it was at all of these reads.
    pub fn z80_wait_end(&mut self, read_ym2612: bool) -> u64 {
        if !read_ym2612 {
            return u64::MAX;
        }
        self.sync_ym2612();
        if self.ym2612.read_register() != self.z80_ym2612 {
            return 0;
        }
        self.cycles.ym2612_ticks_end(self.ym2612.quiet_ticks())
    }

    fn sync_ym2612(&mut self) {
        self.cycles.pass_parked_z80();
        if self.cycles.has_ym2612_ticks() {
            let ticks = self.cycles.take_ym2612_ticks();
            self.ym2612.tick(ticks);
        }
    }
}

/// Whether this address of the VDP's is the PSG, which keeps its own time.
#[inline]
fn is_psg(address: u32) -> bool {
    matches!(address & 0x1F, 0x10..=0x17)
}

// If a long DMA is in progress (i.e. the DMA will not finish on this line), preemptively skip the
// 68000 forward by a large number of mclk cycles (up to 1250).
#[inline]
fn check_for_long_dma_skip(vdp: &Vdp, cycles: &mut CycleCounters) {
    if !vdp.long_halting_dma_in_progress() {
        return;
    }

    if !cycles.z80_halt {
        // Don't advance for very long time slices if the Z80 is still active; doing so causes
        // video/audio desync in Overdrive 2.
        // 8 68K cycles is slightly less than 4 Z80 cycles
        cycles.m68k_wait_cpu_cycles = 8;
        return;
    }

    // Skip as close as possible to the end of the current scanline
    let wait_cycles = cmp::max(
        cycles.m68k_wait_cpu_cycles,
        cmp::min(
            timing::MAX_WAIT_CPU_CYCLES,
            (vdp::MCLK_CYCLES_PER_SCANLINE - vdp.scanline_mclk()) as u32
                / timing::M68K_DIVIDER as u32,
        ),
    );
    cycles.m68k_wait_cpu_cycles = wait_cycles;
}

impl md_m68000::BusInterface for Bus {
    #[inline]
    fn read_byte(&mut self, address: u32) -> u8 {
        #[cfg(feature = "trace")]
        crate::trace::read(crate::trace::Cpu::Console, address);
        #[cfg(feature = "firmware")]
        if let Some(mega_cd) = &mut self.mega_cd {
            mega_cd.note_console_read(address, 1);
        }
        self.m68k_read::<false>(address) as u8
    }

    #[inline]
    fn read_word(&mut self, address: u32) -> u16 {
        #[cfg(feature = "trace")]
        crate::trace::read(crate::trace::Cpu::Console, address);
        #[cfg(feature = "firmware")]
        if let Some(mega_cd) = &mut self.mega_cd {
            mega_cd.note_console_read(address, 2);
        }
        self.m68k_read::<true>(address)
    }

    #[inline]
    fn write_byte(&mut self, address: u32, value: u8) {
        self.firmware_writes.note(address, value.into(), false);
        #[cfg(feature = "firmware")]
        if let Some((memory, at)) = self.mega_cd.as_ref().and_then(|m| m.main_write_place(address))
        {
            self.firmware_writes.note_memory(memory, at, 1);
        }
        self.before_write(address);
        self.pending_writes.byte.push((address, value));
    }

    #[inline]
    fn write_word(&mut self, address: u32, value: u16) {
        self.firmware_writes.note(address, value, true);
        #[cfg(feature = "firmware")]
        if let Some((memory, at)) = self.mega_cd.as_ref().and_then(|m| m.main_write_place(address))
        {
            self.firmware_writes.note_memory(memory, at, 2);
        }
        self.before_write(address);
        self.pending_writes.word.push((address, value));
    }

    /// Most programs run from the cartridge, and with a Mega CD from word RAM.
    #[inline]
    fn read_program(&mut self, address: u32) -> u16 {
        let in_bus = address & 0xFFFFFF;
        if in_bus < self.plain_end
            && let Some(word) = self.cartridge.program(in_bus)
        {
            self.open_bus = word;
            return word;
        }
        self.read_other_program(in_bus)
    }

    #[inline]
    fn ahead(&mut self, address: u32) -> Option<u64> {
        // The same as `m68k_read`. Writes wait until the end of the instruction
        let address = address & 0xFFFFFF;
        if self.is_exact() {
            None
        } else if address >= 0xE00000 {
            self.memory.main_ahead(address)
        } else if address + 8 <= self.plain_end {
            self.cartridge.program_ahead(address)
        } else {
            None
        }
    }

    #[inline(always)]
    fn reads_ahead(&mut self, word: u16) {
        self.open_bus = word;
    }

    #[inline]
    fn interrupt_level(&self) -> u8 {
        self.vdp.m68k_interrupt_level()
    }

    #[inline]
    fn acknowledge_interrupt(&mut self, _interrupt_level: u8) {
        // When the 68000 acknowledges a VDP interrupt, the VDP acknowledges whatever level it is
        // currently raising rather than paying attention to the 68000's IACK lines. This is noted
        // in official documentation which describes this hardware bug: If both HINT are VINT are
        // enabled and the 68000 executes a long instruction right before HINT would trigger on line
        // 224, it's possible for the following sequence of events to happen:
        //   1. The VDP sets IPL2 to indicate a level 4 interrupt (HINT)
        //   2. After the 68000 finishes its long instruction, it begins to handle the level 4 interrupt
        //   3. Before the acknowledge, VBlank begins and the VDP sets IPL2+IPL1 for level 6 interrupt (VINT)
        //   4. The 68000 sets its VPA signal to acknowledge the interrupt, and the VDP acknowledges VINT instead of HINT
        //   5. After the 68000 returns from its HINT handler, it immediately handles the HINT a second time (having missed VINT)
        self.catch_up();
        self.stirred = true;
        self.vdp.acknowledge_m68k_interrupt();
    }

    #[inline]
    fn halt(&self) -> bool {
        self.vdp_has_bus()
    }

    #[inline]
    fn reset(&self) -> bool {
        self.m68k_reset
    }
}

impl md_z80::BusInterface for Bus {
    #[inline]
    #[allow(clippy::match_same_arms)]
    fn read_memory(&mut self, address: u16) -> u8 {
        // Only writes change its memory, and the YM2612 says until when it does not change
        self.z80_stirred |= address >= 0x6000;
        match address {
            0x0000..=0x3FFF => {
                // Z80 RAM (mirrored at $2000-$3FFF)
                self.memory.read_sound(address)
            }
            0x4000..=0x5FFF => {
                // YM2612 registers/ports (mirrored every 4 addresses)
                self.sync_ym2612();
                let value = self.ym2612.read_register();
                self.z80_stirred |= value != self.z80_ym2612;
                (self.z80_ym2612, self.z80_read_ym2612) = (value, true);
                value
            }
            0x6000..=0x60FF => {
                // Bank number register
                // TODO what should this do on reads?
                0xFF
            }
            0x6100..=0x7EFF => {
                // Unused address space
                0xFF
            }
            0x7F00..=0x7F1F => {
                // VDP ports
                self.cycles.record_z80_68k_bus_access();
                self.read_vdp::<false>(address.into()) as u8
            }
            0x7F20..=0x7FFF => {
                // Invalid addresses
                0xFF
            }
            0x8000..=0xFFFF => {
                self.cycles.record_z80_68k_bus_access();

                let m68k_addr = self.z80_bank.map_to_68k_address(address);
                match m68k_addr {
                    0xA00000..=0xA0FFFF => {
                        // TODO this should lock up the system
                        0xFF
                    }
                    0xE00000..=0xFFFFFF => {
                        // Z80 cannot read from 68000 working RAM
                        // TODO should probably return Z80 open bus instead?
                        0xFF
                    }
                    _ => <Self as md_m68000::BusInterface>::read_byte(self, m68k_addr),
                }
            }
        }
    }

    #[inline]
    fn write_memory(&mut self, address: u16, value: u8) {
        self.z80_stirred = true;
        match address {
            0x0000..=0x3FFF => {
                // Z80 RAM (mirrored at $2000-$3FFF)
                self.memory.write_sound(address, value);
            }
            0x4000..=0x5FFF => {
                // YM2612 registers/ports (mirrored every 4 addresses)
                self.sync_ym2612();
                match address & 0x03 {
                    0x00 => self.ym2612.write_address_1(value),
                    0x02 => self.ym2612.write_address_2(value),
                    0x01 | 0x03 => self.ym2612.write_data(value),
                    _ => unreachable!("value & 0x03 is always <= 0x03"),
                }
            }
            0x6000..=0x60FF => {
                self.z80_bank.write_bit(value.bit(0));
            }
            0x6100..=0x7EFF | 0x7F20..=0x7FFF => {
                // Unused / invalid addresses
                // TODO writes to $7F20-$7FFF should halt the system
            }
            0x7F00..=0x7F1F => {
                // VDP addresses
                self.cycles.record_z80_68k_bus_access();
                self.write_vdp_psg::<false>(address.into(), value.into());
            }
            0x8000..=0xFFFF => {
                self.cycles.record_z80_68k_bus_access();

                self.stirred = true;
                let m68k_addr = self.z80_bank.map_to_68k_address(address);
                if !(0xA00000..=0xA0FFFF).contains(&m68k_addr) {
                    self.apply_write::<false>(m68k_addr, value.into());
                } else {
                    // TODO this should lock up the system
                }
            }
        }
    }

    #[inline]
    fn read_io(&mut self, _address: u16) -> u8 {
        // I/O ports are not wired up to the Z80
        0xFF
    }

    #[inline]
    fn write_io(&mut self, _address: u16, _value: u8) {
        // I/O ports are not wired up to the Z80
    }

    #[inline]
    fn nmi(&self) -> InterruptLine {
        // The NMI line is not connected to anything
        InterruptLine::High
    }

    #[inline]
    fn int(&self) -> InterruptLine {
        self.vdp.z80_interrupt_line()
    }

    #[inline]
    fn busreq(&self) -> bool {
        self.z80_signals.busreq
    }

    #[inline]
    fn reset(&self) -> bool {
        self.z80_signals.reset
    }
}

#[cfg(test)]
mod tests;
