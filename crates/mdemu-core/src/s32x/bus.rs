//! What the 32X's two SH-2s are connected to.

use crate::cartridge::Cartridge;
use crate::s32x::pwm::PwmChip;
use crate::s32x::registers::{Access, SystemRegisters};
use crate::s32x::vdp::Vdp;
use crate::s32x::{WhichCpu, boot};
use crate::video::TimingMode;
use md_bits::{GetBit, U16Ext};
use md_sh2::{BusInterface, OpSize, Sh2};
use std::{array, cmp};

const SDRAM_LEN_WORDS: usize = 256 * 1024 / 2;
const SDRAM_MASK: u32 = 0x3FFFF;

/// How many instructions an SH-2 runs at once, at most. Longer is faster.
pub const SLICE: u64 = 50;

// All values are minus one because every access takes at least 1 cycle
const CARTRIDGE_CYCLES: u64 = 7;
const FRAME_BUFFER_READ_CYCLES: u64 = 4;
const VDP_CYCLES: u64 = 4;
// SDRAM burst reads take between 10 and 12 cycles; assume always 10 for simplicity
const SDRAM_READ_CYCLES: u64 = 9;

/// The line between the two SH-2s' serial interfaces.
#[derive(Debug, Clone, Default)]
pub struct SerialInterface {
    master_to_slave: Option<u8>,
    slave_to_master: Option<u8>,
}

forge_state::state_struct!(SerialInterface { master_to_slave, slave_to_master });

/// What is in the 32X, but for the SH-2s.
#[derive(Clone, Debug)]
pub struct Hardware {
    pub vdp: Vdp,
    pub pwm: PwmChip,
    pub registers: SystemRegisters,
    pub sdram: Box<[u16; SDRAM_LEN_WORDS]>,
    serial: SerialInterface,
    pub stalled_on_cartridge_access: bool,
}

forge_state::state_struct!(Hardware {
    vdp,
    pwm,
    registers,
    sdram,
    serial,
    stalled_on_cartridge_access,
});

impl Hardware {
    pub fn new(timing: TimingMode, cartridge_present: bool) -> Self {
        Self {
            vdp: Vdp::new(timing),
            pwm: PwmChip::new(),
            registers: SystemRegisters::new(cartridge_present),
            sdram: crate::boxed(),
            serial: SerialInterface::default(),
            stalled_on_cartridge_access: false,
        }
    }
}

/// What one SH-2 is connected to, for as long as it runs.
pub struct Sh2Bus<'a> {
    pub hardware: &'a mut Hardware,
    pub cartridge: &'a mut Cartridge,
    /// The other SH-2 and its cycles, which is brought up to date when the two may talk. It is not
    /// there while it is the one that runs.
    pub other: Option<(&'a mut Sh2, &'a mut u64)>,
    pub which: WhichCpu,
    pub cycle_counter: u64,
    pub cycle_limit: u64,
}

impl Sh2Bus<'_> {
    /// Runs the SH-2 until the bus's limit.
    #[inline]
    pub fn run(&mut self, cpu: &mut Sh2) {
        cpu.run(SLICE, self);
    }

    // Brutal Unleashed: Above the Claw requires fairly close synchronization to prevent
    // the game from freezing due to the master SH-2 missing a communication port write from
    // the slave SH-2. After the slave SH-2 sees a specific value from the master SH-2, it
    // writes to the communication port twice in quick succession, and the master SH-2 must
    // read the first value before it's overwritten
    fn maybe_sync_other_cpu(&mut self, address: u32) {
        if !(0x4020..0x4030).contains(&address) {
            return;
        }
        let Some((cpu, cycles)) = &mut self.other else { return };

        let mut bus = Sh2Bus {
            hardware: &mut *self.hardware,
            cartridge: &mut *self.cartridge,
            other: None,
            which: self.which.other(),
            cycle_counter: **cycles,
            cycle_limit: cmp::min(self.cycle_limit, self.cycle_counter),
        };
        bus.run(cpu);
        **cycles = bus.cycle_counter;
    }

    // $00000000-$01FFFFFF: Boot ROM, 32X registers, 32X CRAM
    fn read_00<const SIZE: u8>(&mut self, address: u32) -> u32 {
        self.cycle_counter += words::<SIZE>();

        match address {
            0x4000..=0x402F => {
                self.maybe_sync_other_cpu(address);

                let which = self.which;
                let Hardware { registers, vdp, .. } = &mut *self.hardware;
                read_register::<SIZE>(address, |address| registers.sh2_read(address, which, vdp))
            }
            0x4030..=0x403F => {
                read_register::<SIZE>(address, |address| self.hardware.pwm.read_register(address))
            }
            0x4100..=0x43FF => {
                // 32X VDP registers and CRAM
                self.cycle_counter += words::<SIZE>() * VDP_CYCLES;

                if self.hardware.registers.vdp_access != Access::Sh2 {
                    // TODO open bus?
                    return OpSize::mask::<SIZE>();
                }
                let vdp = &self.hardware.vdp;
                match address {
                    0x4100..=0x41FF => {
                        read_register::<SIZE>(address, |address| vdp.read_register(address))
                    }
                    _ => read_register::<SIZE>(address, |address| vdp.read_cram(address)),
                }
            }
            0x0000..=0x3FFF => match self.which {
                WhichCpu::Master => read_bytes::<SIZE>(&boot::MASTER, address),
                WhichCpu::Slave => read_bytes::<SIZE>(&boot::SLAVE, address),
            },
            // TODO open bus?
            _ => 0,
        }
    }

    // $02000000-$03FFFFFF: Cartridge
    fn read_02<const SIZE: u8>(&mut self, address: u32) -> u32 {
        // SH-2s stall if they access the cartridge while RV=1
        self.hardware.stalled_on_cartridge_access |= self.hardware.registers.dma.rom_to_vram;
        self.cycle_counter += words::<SIZE>() * (1 + CARTRIDGE_CYCLES);

        // Only A21-A0 are connected to the cartridge on the SH-2 side
        let address = address & 0x3FFFFF;
        match SIZE {
            OpSize::BYTE => self.cartridge.read_byte(address, !0).into(),
            OpSize::WORD => self.cartridge.read_word(address, !0).into(),
            _ => {
                let high: u32 = self.cartridge.read_word(address, !0).into();
                let low: u32 = self.cartridge.read_word(address | 2, !0).into();
                low | (high << 16)
            }
        }
    }

    // $04000000-$05FFFFFF: Frame buffer
    fn read_04<const SIZE: u8>(&mut self, address: u32) -> u32 {
        self.cycle_counter += words::<SIZE>() * (1 + FRAME_BUFFER_READ_CYCLES);

        if self.hardware.registers.vdp_access != Access::Sh2 {
            // TODO open bus?
            return OpSize::mask::<SIZE>();
        }
        read_register::<SIZE>(address, |address| self.hardware.vdp.read_frame_buffer(address))
    }

    // $06000000-$07FFFFFF: SDRAM
    fn read_06<const SIZE: u8>(&mut self, address: u32) -> u32 {
        if address >= 0x06040000 {
            return 0;
        }

        // SDRAM access times are not doubled for longword reads
        self.cycle_counter += 1 + SDRAM_READ_CYCLES;

        let sdram = &self.hardware.sdram;
        let i = ((address & SDRAM_MASK) >> 1) as usize;
        match SIZE {
            OpSize::BYTE => sdram[i].be_byte(address & 1).into(),
            OpSize::WORD => sdram[i].into(),
            _ => (u32::from(sdram[i & !1]) << 16) | u32::from(sdram[i | 1]),
        }
    }

    // $00000000-$01FFFFFF: Boot ROM, 32X registers, 32X CRAM
    fn write_00<const SIZE: u8>(&mut self, address: u32, value: u32) {
        self.cycle_counter += words::<SIZE>();

        match address {
            0x4000..=0x402F => {
                self.maybe_sync_other_cpu(address);

                let which = self.which;
                let Hardware { registers, vdp, .. } = &mut *self.hardware;
                write_register::<SIZE>(address, value, |address, word| match word {
                    Some(word) => {
                        registers.sh2_write(address, word, which, vdp);
                        word
                    }
                    None => registers.sh2_read(address, which, vdp),
                });
            }
            0x4030..=0x403F => {
                let pwm = &mut self.hardware.pwm;
                write_register::<SIZE>(address, value, |address, word| match word {
                    Some(word) => {
                        pwm.sh2_write_register(address, word);
                        word
                    }
                    None => pwm.read_register(address),
                });
            }
            0x4100..=0x43FF => {
                // 32X VDP registers and CRAM
                self.cycle_counter += words::<SIZE>() * VDP_CYCLES;

                if self.hardware.registers.vdp_access != Access::Sh2 {
                    return;
                }
                let vdp = &mut self.hardware.vdp;
                let cram = address >= 0x4200;
                write_register::<SIZE>(address, value, |address, word| match (word, cram) {
                    (Some(word), false) => {
                        vdp.write_register(address, word);
                        word
                    }
                    (Some(word), true) => {
                        vdp.write_cram(address, word);
                        word
                    }
                    (None, false) => vdp.read_register(address),
                    (None, true) => vdp.read_cram(address),
                });
            }
            _ => {}
        }
    }

    // $04000000-$05FFFFFF: Frame buffer
    fn write_04<const SIZE: u8>(&mut self, address: u32, value: u32) {
        if self.hardware.registers.vdp_access != Access::Sh2 {
            return;
        }

        let vdp = &mut self.hardware.vdp;
        for _ in 0..words::<SIZE>() {
            self.cycle_counter += vdp.frame_buffer_write_latency(self.cycle_counter);
        }

        let mut write_word = |address: u32, word| {
            if address & 0x20000 == 0 {
                vdp.write_frame_buffer_word(address, word);
            } else {
                vdp.frame_buffer_overwrite_word(address, word);
            }
        };
        match SIZE {
            // Treat normal mapping and overwrite image identically because 0 bytes are never
            // written in either case
            OpSize::BYTE => vdp.write_frame_buffer_byte(address, value as u8),
            OpSize::WORD => write_word(address, value as u16),
            _ => {
                write_word(address, (value >> 16) as u16);
                write_word(address | 2, value as u16);
            }
        }
    }

    // $06000000-$07FFFFFF: SDRAM
    fn write_06<const SIZE: u8>(&mut self, address: u32, value: u32) {
        if address >= 0x06040000 {
            return;
        }

        // SDRAM writes take between 1 and 3 cycles; assume always 1 for simplicity
        // No latency difference between 16-bit SDRAM writes and 32-bit SDRAM writes
        self.cycle_counter += 1;

        let sdram = &mut self.hardware.sdram;
        let i = ((address & SDRAM_MASK) >> 1) as usize;
        match SIZE {
            OpSize::BYTE if address.bit(0) => sdram[i].set_lsb(value as u8),
            OpSize::BYTE => sdram[i].set_msb(value as u8),
            OpSize::WORD => sdram[i] = value as u16,
            _ => {
                sdram[i & !1] = (value >> 16) as u16;
                sdram[i | 1] = value as u16;
            }
        }
    }
}

/// How many words an access has, as a byte takes as long as a word.
#[inline(always)]
const fn words<const SIZE: u8>() -> u64 {
    if SIZE == OpSize::LONGWORD { 2 } else { 1 }
}

/// Reads registers that have 16 bits each.
fn read_register<const SIZE: u8>(address: u32, mut read: impl FnMut(u32) -> u16) -> u32 {
    match SIZE {
        OpSize::BYTE => read(address & !1).be_byte(address & 1).into(),
        OpSize::WORD => read(address).into(),
        _ => {
            let high: u32 = read(address).into();
            let low: u32 = read(address | 2).into();
            low | (high << 16)
        }
    }
}

/// Writes to registers that have 16 bits each. A byte is put into what the register has.
fn write_register<const SIZE: u8>(
    address: u32,
    value: u32,
    mut access: impl FnMut(u32, Option<u16>) -> u16,
) {
    match SIZE {
        OpSize::BYTE => {
            let mut word = access(address & !1, None);
            if address.bit(0) {
                word.set_lsb(value as u8)
            } else {
                word.set_msb(value as u8)
            }
            access(address & !1, Some(word));
        }
        OpSize::WORD => {
            access(address, Some(value as u16));
        }
        _ => {
            access(address, Some((value >> 16) as u16));
            access(address | 2, Some(value as u16));
        }
    }
}

fn read_bytes<const SIZE: u8>(memory: &[u8], address: u32) -> u32 {
    let length = 1 << SIZE;
    let start = address as usize & (memory.len() - 1) & !(length - 1);
    memory[start..start + length].iter().fold(0, |value, &byte| (value << 8) | u32::from(byte))
}

impl BusInterface for Sh2Bus<'_> {
    #[inline]
    fn read<const SIZE: u8>(&mut self, address: u32) -> u32 {
        match (address >> 25) & 3 {
            0 => self.read_00::<SIZE>(address),
            1 => self.read_02::<SIZE>(address),
            2 => self.read_04::<SIZE>(address),
            _ => self.read_06::<SIZE>(address),
        }
    }

    #[inline]
    fn read_cache_line(&mut self, address: u32) -> [u16; 8] {
        if (0x06000000..0x06040000).contains(&address) {
            // The SH-2s can read a full 16-byte cache line in 12 cycles
            self.cycle_counter += SDRAM_READ_CYCLES + 1;

            let start = ((address & SDRAM_MASK & !0xF) >> 1) as usize;
            return array::from_fn(|i| self.hardware.sdram[start + i]);
        }

        array::from_fn(|i| self.read_word(address | ((i as u32) << 1)))
    }

    #[inline]
    fn write<const SIZE: u8>(&mut self, address: u32, value: u32) {
        match (address >> 25) & 3 {
            0 => self.write_00::<SIZE>(address, value),
            1 => {} // SH-2s cannot write to the cartridge
            2 => self.write_04::<SIZE>(address, value),
            _ => self.write_06::<SIZE>(address, value),
        }
    }

    #[inline]
    fn reset(&self) -> bool {
        self.hardware.registers.reset_sh2
    }

    #[inline]
    fn interrupt_level(&self) -> u8 {
        let registers = &self.hardware.registers;
        match self.which {
            WhichCpu::Master => registers.master_interrupts.current_interrupt_level,
            WhichCpu::Slave => registers.slave_interrupts.current_interrupt_level,
        }
    }

    #[inline]
    fn dma_request_0(&self) -> bool {
        !self.hardware.registers.dma.fifo.sh2_is_empty()
    }

    #[inline]
    fn dma_request_1(&self) -> bool {
        self.hardware.pwm.dma_request_1()
    }

    #[inline]
    fn acknowledge_dreq_1(&mut self) {
        self.hardware.pwm.acknowledge_dreq_1();
    }

    #[inline]
    fn serial_rx(&mut self) -> Option<u8> {
        match self.which {
            WhichCpu::Master => self.hardware.serial.slave_to_master.take(),
            WhichCpu::Slave => self.hardware.serial.master_to_slave.take(),
        }
    }

    #[inline]
    fn serial_tx(&mut self, value: u8) {
        match self.which {
            WhichCpu::Master => self.hardware.serial.master_to_slave = Some(value),
            WhichCpu::Slave => self.hardware.serial.slave_to_master = Some(value),
        }
    }

    #[inline]
    fn increment_cycle_counter(&mut self, cycles: u64) {
        self.cycle_counter += cycles;
    }

    #[inline]
    fn should_stop_execution(&self) -> bool {
        self.cycle_counter >= self.cycle_limit
    }

    #[inline]
    fn cycles(&self) -> u64 {
        self.cycle_counter
    }

    #[inline]
    fn cycles_left(&self) -> u64 {
        self.cycle_limit.saturating_sub(self.cycle_counter)
    }

    fn can_look<const SIZE: u8>(&self, address: u32) -> bool {
        match address {
            // Reading a communication port brings the other SH-2 up to date, if it is behind
            0x4020..=0x402F => {
                self.other.as_ref().is_none_or(|(_, cycles)| **cycles >= self.cycle_limit)
            }
            // Not the FIFO at $4012, which loses what is read
            0x0000..=0x400F | 0x4030..=0x43FF => true,
            // The frame buffer and SDRAM. Reading the cartridge can stop both SH-2s.
            _ => (address >> 25) & 2 != 0,
        }
    }

    fn look<const SIZE: u8>(&mut self, address: u32) -> u32 {
        let cycles = self.cycle_counter;
        let value = self.read::<SIZE>(address);
        self.cycle_counter = cycles;
        value
    }
}
