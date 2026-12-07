//! The 32X: two SH-2s, a VDP whose picture goes with the console's, and PWM sound.
//!
//! From jgenesis's `s32x-core`. The cartridge stays in the console's bus, and is lent to whatever
//! reads it. The base has raw pointers so that an SH-2 can bring the other one up to date, and
//! here the bus of the one that runs borrows the other ([`Sh2Bus`]).

mod boot;
mod bus;
mod pwm;
mod registers;
mod vdp;

#[cfg(test)]
mod tests;

use crate::cartridge::Cartridge;
use crate::s32x::bus::{Hardware, Sh2Bus};
pub use crate::s32x::pwm::Sound;
use crate::s32x::registers::Access;
use crate::video::{Color, FrameSize, TimingMode};
use md_bits::{GetBit, U16Ext};
use md_sh2::Sh2;

/// How many steps of the 68000 the 32X can be behind.
const MOST_PENDING: usize = 256;
const M68K_DIVIDER: u64 = crate::timing::M68K_DIVIDER;
/// The SH-2s' cycles for each one of the 68000's.
const SH2_MULTIPLIER: u64 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WhichCpu {
    Master,
    Slave,
}

impl WhichCpu {
    fn other(self) -> Self {
        match self {
            Self::Master => Self::Slave,
            Self::Slave => Self::Master,
        }
    }
}

#[derive(Clone, Debug)]
pub struct Sega32X {
    master: Sh2,
    slave: Sh2,
    mclk_counter: u64,
    global_cycles: u64,
    master_cycles: u64,
    slave_cycles: u64,
    hardware: Hardware,
    /// The 68000's vector for the horizontal interrupt, which is all that it can write of them.
    hint_vector: [u8; 4],
    /// How long each step of the 68000 took that has not passed here yet, in order. It is empty
    /// between frames, so it is not in a state.
    pending: Vec<u32>,
    /// How many lines the console's frame had in these steps.
    scanlines: u16,
}

forge_state::state_struct!(Sega32X {
    master,
    slave,
    mclk_counter,
    global_cycles,
    master_cycles,
    slave_cycles,
    hardware,
    hint_vector,
} skip { pending, scanlines });

impl Sega32X {
    pub fn new(timing: TimingMode, cartridge_present: bool) -> Self {
        Self {
            master: Sh2::new(),
            slave: Sh2::new(),
            mclk_counter: 0,
            global_cycles: 0,
            master_cycles: 0,
            slave_cycles: 0,
            hardware: Hardware::new(timing, cartridge_present),
            hint_vector: [0; 4],
            pending: Vec::new(),
            scanlines: 0,
        }
    }

    /// Whether a savestate gave it only values that it can have. `scanline` and `mclk` are where
    /// the console's own VDP is.
    pub fn is_sane(&self, scanline: u16, mclk: u64) -> bool {
        // An SH-2 is at most a few instructions ahead, or stopped at the time of a frame
        let near = |cycles: u64| cycles.abs_diff(self.global_cycles) < 1 << 20;
        self.master.is_sane()
            && self.slave.is_sane()
            && self.mclk_counter < M68K_DIVIDER
            && self.global_cycles < 1 << 62
            && near(self.master_cycles)
            && near(self.slave_cycles)
            && self.hardware.registers.is_sane()
            && self.hardware.pwm.is_sane()
            && self.hardware.vdp.is_sane(scanline, mclk)
    }

    /// The reset button.
    pub fn reset(&mut self, cartridge: &mut Cartridge) {
        self.catch_up(cartridge);
        self.hardware.registers.reset();
    }

    /// Runs it for as long as the console's VDP just did. `scanlines` is how many lines that
    /// VDP's frame has. It gets behind, until something outside could see or change what is here.
    /// Then it goes through the same steps one after the other.
    #[inline]
    pub fn tick(&mut self, mclk_cycles: u64, scanlines: u16, cartridge: &mut Cartridge) {
        if self.scanlines != scanlines || self.pending.len() >= MOST_PENDING {
            self.catch_up(cartridge);
            self.scanlines = scanlines;
        }
        self.pending.push(mclk_cycles as u32);
    }

    /// Runs the steps that it is behind.
    pub fn catch_up(&mut self, cartridge: &mut Cartridge) {
        let mut pending = std::mem::take(&mut self.pending);
        for &mclk_cycles in &pending {
            self.step(mclk_cycles.into(), self.scanlines, cartridge);
        }
        pending.clear();
        self.pending = pending;
    }

    fn step(&mut self, mut mclk_cycles: u64, scanlines: u16, cartridge: &mut Cartridge) {
        while mclk_cycles > 0 {
            let hardware = &mut self.hardware;
            // If an SH-2 is stalled on a cartridge ROM access, it unstalls when RV=0
            hardware.stalled_on_cartridge_access &= hardware.registers.dma.rom_to_vram;

            let h_interrupt = hardware.registers.either_h_interrupt_enabled();
            let mclk = hardware.vdp.mclk_cycles_to_event(mclk_cycles, h_interrupt);
            mclk_cycles -= mclk;

            // The SH-2s' cycles come three at a time, with each of the 68000's
            self.mclk_counter += mclk;
            let sh2_cycles = self.mclk_counter / M68K_DIVIDER * SH2_MULTIPLIER;
            self.mclk_counter %= M68K_DIVIDER;
            self.global_cycles += sh2_cycles;

            self.run_sh2s(cartridge);

            // What else is in an SH7604: the watchdog and the serial interface
            for which in [WhichCpu::Master, WhichCpu::Slave] {
                let mut bus = Sh2Bus {
                    hardware: &mut self.hardware,
                    cartridge: &mut *cartridge,
                    other: None,
                    which,
                    cycle_counter: 0,
                    cycle_limit: 0,
                };
                let cpu = match which {
                    WhichCpu::Master => &mut self.master,
                    WhichCpu::Slave => &mut self.slave,
                };
                cpu.tick_peripherals(sh2_cycles, &mut bus);
            }

            let Hardware { vdp, pwm, registers, .. } = &mut self.hardware;
            vdp.tick(mclk, registers, scanlines);
            pwm.tick(sh2_cycles, registers);
        }
    }

    fn run_sh2s(&mut self, cartridge: &mut Cartridge) {
        if self.hardware.stalled_on_cartridge_access {
            self.slave_cycles = self.global_cycles;
            self.master_cycles = self.global_cycles;
            return;
        }

        let mut bus = Sh2Bus {
            hardware: &mut self.hardware,
            cartridge: &mut *cartridge,
            other: Some((&mut self.master, &mut self.master_cycles)),
            which: WhichCpu::Slave,
            cycle_counter: self.slave_cycles,
            cycle_limit: self.global_cycles,
        };
        bus.run(&mut self.slave);
        self.slave_cycles = bus.cycle_counter;

        let mut bus = Sh2Bus {
            hardware: &mut self.hardware,
            cartridge,
            other: Some((&mut self.slave, &mut self.slave_cycles)),
            which: WhichCpu::Master,
            cycle_counter: self.master_cycles,
            cycle_limit: self.global_cycles,
        };
        bus.run(&mut self.master);
        self.master_cycles = bus.cycle_counter;
    }

    /// ADEN, in $A15100: whether the 68000 sees the 32X.
    #[inline]
    pub fn adapter_enabled(&self) -> bool {
        self.hardware.registers.adapter_enabled
    }

    /// RV, in $A15106: the cartridge is where it is without a 32X, for the console's DMA.
    #[inline]
    fn rom_to_vram(&self) -> bool {
        self.hardware.registers.dma.rom_to_vram
    }

    /// Whether the cartridge can be read at $000100 to $3FFFFF, as without a 32X.
    #[inline]
    pub fn cartridge_in_place(&self) -> bool {
        !self.adapter_enabled() || self.rom_to_vram()
    }

    /// What the two SH-2s share.
    pub fn sdram(&self) -> &[u16] {
        self.hardware.sdram.as_slice()
    }

    /// What the chip for PWM sound put out, for the mixer.
    pub fn sound(&mut self, cartridge: &mut Cartridge) -> &mut Sound {
        self.catch_up(cartridge);
        &mut self.hardware.pwm.sound
    }

    /// Puts its picture and the console's together, when the frame is complete.
    pub fn composite_frame(&mut self, vdp: &mut crate::vdp::Vdp, cartridge: &mut Cartridge) {
        self.catch_up(cartridge);
        if self.adapter_enabled() {
            self.hardware.vdp.composite_frame(vdp);
        }
    }

    /// The picture, when it is not in the console's own VDP.
    pub fn picture(&self, size: FrameSize) -> Option<(&[Color], FrameSize)> {
        if self.adapter_enabled() { self.hardware.vdp.picture(size) } else { None }
    }

    /// The 68000 reads $000000 to $3FFFFF while the adapter is on.
    pub fn m68k_read_cartridge<const WORD: bool>(
        &mut self,
        address: u32,
        open_bus: u16,
        cartridge: &mut Cartridge,
    ) -> u16 {
        if address < 0x100 {
            let byte = |address: u32| match address.wrapping_sub(boot::HINT_VECTOR) {
                i @ 0..4 => self.hint_vector[i as usize],
                _ => boot::M68K_VECTORS[address as usize],
            };
            return if WORD {
                u16::from_be_bytes([byte(address), byte(address | 1)])
            } else {
                byte(address).into()
            };
        }
        if self.rom_to_vram() {
            cartridge.read::<WORD>(address, open_bus)
        } else {
            // $000100-$3FFFFF is not accessible on the Genesis side while RV=0
            open::<WORD>(address, open_bus)
        }
    }

    /// The 68000 writes there.
    pub fn m68k_write_cartridge<const WORD: bool>(
        &mut self,
        address: u32,
        value: u16,
        cartridge: &mut Cartridge,
    ) {
        let i = address.wrapping_sub(boot::HINT_VECTOR) as usize;
        if i < 4 {
            if WORD {
                self.hint_vector[i & 2..][..2].copy_from_slice(&value.to_be_bytes());
            } else {
                self.hint_vector[i] = value as u8;
            }
        } else if self.rom_to_vram() {
            self.catch_up(cartridge);
            cartridge.write::<WORD>(address, value);
        }
    }

    /// Where $880000 to $9FFFFF is in the cartridge, if it can be reached there.
    fn cartridge_address(&self, address: u32) -> Option<u32> {
        match address {
            _ if self.rom_to_vram() => None,
            // First 512KB of cartridge
            0x880000..=0x8FFFFF => Some(address & 0x7FFFF),
            // Mappable 1MB cartridge bank
            0x900000..=0x9FFFFF => {
                let bank = u32::from(self.hardware.registers.m68k_rom_bank);
                Some((bank << 20) | (address & 0xFFFFF))
            }
            _ => None,
        }
    }

    /// The 68000 reads $800000 to $9FFFFF while the adapter is on.
    pub fn m68k_read_memory<const WORD: bool>(
        &mut self,
        address: u32,
        open_bus: u16,
        cartridge: &mut Cartridge,
    ) -> u16 {
        if (0x840000..=0x87FFFF).contains(&address) {
            self.catch_up(cartridge);
            return match self.hardware.registers.vdp_access {
                Access::M68k => part::<WORD>(address, self.hardware.vdp.read_frame_buffer(address)),
                Access::Sh2 => 0xFFFF,
            };
        }
        match self.cartridge_address(address) {
            Some(address) => cartridge.read::<WORD>(address, open_bus),
            None => open::<WORD>(address, open_bus),
        }
    }

    /// The 68000 writes there.
    pub fn m68k_write_memory<const WORD: bool>(
        &mut self,
        address: u32,
        value: u16,
        cartridge: &mut Cartridge,
    ) {
        self.catch_up(cartridge);
        if (0x840000..=0x87FFFF).contains(&address) {
            let vdp = &mut self.hardware.vdp;
            match self.hardware.registers.vdp_access {
                Access::Sh2 => {}
                // No difference between normal and overwrite writes for byte-size
                Access::M68k if !WORD => vdp.write_frame_buffer_byte(address, value as u8),
                Access::M68k if address < 0x860000 => vdp.write_frame_buffer_word(address, value),
                Access::M68k => vdp.frame_buffer_overwrite_word(address, value),
            }
        } else if let Some(address) = self.cartridge_address(address) {
            cartridge.write::<WORD>(address, value);
        }
    }

    /// The 68000 reads $A15000 to $A15FFF: registers and the palette.
    pub fn m68k_read_register<const WORD: bool>(
        &mut self,
        address: u32,
        open_bus: u16,
        cartridge: &mut Cartridge,
    ) -> u16 {
        self.catch_up(cartridge);
        let Hardware { registers, vdp, pwm, .. } = &mut self.hardware;
        let vdp_access = registers.vdp_access == Access::M68k;
        let word = match address & !1 {
            address @ 0xA15100..=0xA1512F => registers.m68k_read(address),
            address @ 0xA15130..=0xA1513F => pwm.read_register(address),
            0xA15180..=0xA1518F | 0xA15200..=0xA153FF if !vdp_access => !0,
            address @ 0xA15180..=0xA1518F => vdp.read_register(address),
            address @ 0xA15200..=0xA153FF => vdp.read_cram(address),
            _ => open_bus,
        };
        part::<WORD>(address, word)
    }

    /// The 68000 writes there.
    pub fn m68k_write_register<const WORD: bool>(
        &mut self,
        address: u32,
        value: u16,
        cartridge: &mut Cartridge,
    ) {
        self.catch_up(cartridge);
        let Hardware { registers, vdp, pwm, .. } = &mut self.hardware;
        let vdp_access = registers.vdp_access == Access::M68k;
        // A byte is put into what the register has
        let with = |mut word: u16| {
            match (WORD, address.bit(0)) {
                (true, _) => word = value,
                (false, false) => word.set_msb(value as u8),
                (false, true) => word.set_lsb(value as u8),
            }
            word
        };
        match address & !1 {
            0xA15100..=0xA1512F if WORD => registers.m68k_write(address, value),
            0xA15100..=0xA1512F => registers.m68k_write_byte(address, value as u8),
            address @ 0xA15130..=0xA1513F => {
                pwm.m68k_write_register(address, with(pwm.read_register(address)));
            }
            address @ 0xA15180..=0xA1518F if vdp_access => {
                vdp.write_register(address, with(vdp.read_register(address)));
            }
            address @ 0xA15200..=0xA153FF if vdp_access => {
                vdp.write_cram(address, with(vdp.read_cram(address)));
            }
            _ => {}
        }
    }
}

fn part<const WORD: bool>(address: u32, word: u16) -> u16 {
    if WORD { word } else { word.be_byte(address & 1).into() }
}

fn open<const WORD: bool>(address: u32, open_bus: u16) -> u16 {
    part::<WORD>(address, open_bus)
}
