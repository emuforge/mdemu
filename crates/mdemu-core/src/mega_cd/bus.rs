//! What the Mega CD's own 68000 (the sub CPU) is connected to, and what the console sees of it.

use crate::bus::Exact;
use crate::mega_cd::cdc::{self, DeviceDestination, Rchip, RchipDmaArgs};
use crate::mega_cd::cdd::CdDrive;
use crate::mega_cd::disc::Inserted;
use crate::mega_cd::font::FontRegisters;
use crate::mega_cd::graphics::GraphicsCoprocessor;
use crate::mega_cd::memory::{
    BACKUP_RAM_LEN, PRG_RAM_LEN_WORDS, RAM_CARTRIDGE_LEN, SegaCdRegisters,
};
use crate::mega_cd::rf5c164::Rf5c164;
use crate::mega_cd::sound::Sound;
use crate::mega_cd::time::Time;
use crate::mega_cd::wordram::WordRam;
use crate::mega_cd::{MASTER_CLOCK, ScdCpu, backup, boot};
use crate::memory::four_words;
use crate::video::TimingMode;
use md_bits::{GetBit, U16Ext};
use std::mem;

/// The sound of the disc, whose drive has a clock of its own. It is easier to have it follow the
/// Mega CD's.
const CD_SAMPLES: u64 = 44_100;

// RAM cartridge size byte is N in the formula 8KB * 2^N
// N=4 signals 128KB
const RAM_CARTRIDGE_SIZE_BYTE: u8 = 0x04;

const TIMER_DIVIDER: u64 = 1536;

/// How many writes of the sub CPU are kept.
const MOST_OLD_WORDS: usize = 64;

const SUB_REGISTER_ADDRESS_MASK: u32 = 0x1FF;

#[derive(Clone, Debug)]
pub struct Bus {
    pub graphics: GraphicsCoprocessor,
    pub pcm: Rf5c164,
    pub drive: CdDrive,
    pub cdc: Rchip,
    /// How much of the next of the disc's samples has passed, of the Mega CD's clock.
    sample_cycles: u64,
    prg_ram: Box<[u16; PRG_RAM_LEN_WORDS]>,
    pub word_ram: WordRam,
    /// What keeps saves: the console's memory, and then the cartridge's.
    saves: Box<[u8; backup::LEN]>,
    saves_written: bool,
    /// Whether a 128 KB backup RAM cartridge is plugged into the console's cartridge slot.
    ram_cartridge: bool,
    ram_cartridge_writes_enabled: bool,
    pub registers: SegaCdRegisters,
    font: FontRegisters,
    timer_divider: u64,
    /// What was written to the control of word RAM: where, what, and whether it is a word.
    control_writes: Vec<(u32, u16, bool)>,
    pub sound: Sound,
    /// The time of all of this and of the sub CPU.
    pub time: Time,
    /// What was in PRG RAM before the sub CPU's first writes since [`Bus::watch_prg_ram`], and how
    /// many writes there were.
    old_words: [(u32, u16); MOST_OLD_WORDS],
    prg_ram_writes: usize,
    /// The sub CPU did something else than to read what only the console, its own writes and DMA
    /// change, and to write to PRG RAM. All of these are only used while it runs.
    pub sub_did_more: bool,
    /// It changed something that can make the devices due sooner. They had the time of its step
    /// before that.
    pub sub_changed_devices: bool,
    /// It used something else than PRG RAM. Only then it can have changed the devices, be
    /// blocked by word RAM, or have written to its control.
    pub sub_used_more: bool,
    /// The level of its interrupt ([`Bus::find_interrupt`]).
    interrupt: u8,
    /// It cannot see interrupts now, as it is at a time before they were there.
    pub interrupts_held: bool,
    /// Only tests can change this. Then the sub CPU reads each word of its program by itself.
    pub exact: Exact,
    /// What the console reads where its boot code is ([`crate::firmware`]).
    pub firmware: crate::firmware::Slot,
    /// What is noted of the reads of the console's program ([`crate::firmware`]).
    pub firmware_reads: crate::firmware::Reads,
    /// Boundary watcher for sub CPU BIOS calls ([`crate::firmware::SubWatch`]).
    pub sub_watch: crate::firmware::SubWatch,
}

forge_state::state_struct!(Bus {
    graphics,
    pcm,
    drive,
    cdc,
    sample_cycles,
    prg_ram,
    word_ram,
    saves,
    saves_written,
    ram_cartridge_writes_enabled,
    registers,
    font,
    timer_divider,
    control_writes,
    sound,
} skip {
    ram_cartridge, time, old_words, prg_ram_writes, sub_did_more, sub_changed_devices, sub_used_more, interrupt, interrupts_held, exact, firmware, firmware_reads, sub_watch
});

impl Bus {
    pub fn new(disc: Option<Inserted>, timing: TimingMode, ram_cartridge: bool) -> Self {
        Self {
            graphics: GraphicsCoprocessor::new(),
            pcm: Rf5c164::new(),
            drive: CdDrive::new(disc),
            cdc: Rchip::new(),
            sample_cycles: 0,
            prg_ram: crate::boxed(),
            word_ram: WordRam::new(),
            saves: backup::formatted(),
            saves_written: false,
            ram_cartridge,
            ram_cartridge_writes_enabled: true,
            registers: SegaCdRegisters::new(),
            font: FontRegisters::new(),
            timer_divider: TIMER_DIVIDER,
            control_writes: Vec::with_capacity(5),
            sound: Sound::new(timing),
            time: Time::new(timing.master_clock(), 0, 0),
            old_words: [(0, 0); MOST_OLD_WORDS],
            prg_ram_writes: 0,
            sub_did_more: false,
            sub_changed_devices: false,
            sub_used_more: false,
            exact: Exact::default(),
            interrupt: 0,
            interrupts_held: false,
            firmware: crate::firmware::Slot::default(),
            firmware_reads: crate::firmware::Reads::default(),
            sub_watch: crate::firmware::SubWatch::default(),
        }
    }

    /// Whether a savestate gave it only values that it can have.
    pub fn is_sane(&self) -> bool {
        self.graphics.is_sane()
            && self.pcm.is_sane()
            && self.drive.is_sane()
            && self.cdc.is_sane()
            && self.word_ram.is_sane()
            && self.sound.is_sane()
            && self.sample_cycles < MASTER_CLOCK
            && self.registers.prg_ram_bank < 4
            && (1..=TIMER_DIVIDER).contains(&self.timer_divider)
            && self.control_writes.len() < 1024
            && self.time.cycles < 1 << 62
            && self.time.cycles_left < self.time.console_clock
    }

    /// What keeps saves.
    pub fn saves(&self) -> &[u8] {
        self.saves.as_slice()
    }

    /// Puts back what was kept, and says whether it fits.
    pub fn load_saves(&mut self, kept: &[u8]) -> bool {
        let fits = kept.len() == self.saves.len();
        if fits {
            self.saves.copy_from_slice(kept);
        }
        fits
    }

    /// Whether that was written since the last time this was asked.
    pub fn take_saves_written(&mut self) -> bool {
        mem::take(&mut self.saves_written)
    }

    /// The sub CPU's memory, in words.
    pub fn prg_ram(&self) -> &[u16] {
        self.prg_ram.as_slice()
    }

    #[cfg(feature = "firmware")]
    pub fn prg_ram_mut(&mut self) -> &mut [u16] {
        self.prg_ram.as_mut_slice()
    }

    /// Everything but the processor, for as long as `cycles` of the Mega CD's clock. `sub_cycles`
    /// is how many of those the sub CPU has.
    pub fn tick(&mut self, cycles: u64, sub_cycles: u64) {
        self.tick_drive(cycles);
        self.tick_timers(cycles);

        if !self.word_ram.is_sub_access_blocked() {
            self.graphics.tick(
                cycles,
                &mut self.word_ram,
                self.registers.graphics_interrupt_enabled,
            );
        }

        self.tick_pcm(sub_cycles);
    }

    /// Gives the devices the time until then.
    pub fn advance(&mut self, end: u64) {
        let (cycles, sub_cycles) = self.time.advance(end);
        self.tick(cycles, sub_cycles);
    }

    /// The sub CPU is about to see or change something of the devices that their time changes also
    /// when they are not due: they have the time of this step first. All of its instructions
    /// in a step see them as they are at its end.
    #[inline]
    fn sync(&mut self) {
        if let Some(end) = self.time.end_of_instruction_step() {
            self.advance(end);
        }
    }

    /// The same before something that can make them due sooner.
    fn sync_and_change(&mut self) {
        self.sync();
        self.sub_changed_devices = true;
    }

    fn tick_drive(&mut self, cycles: u64) {
        self.sample_cycles += cycles * CD_SAMPLES;
        while self.sample_cycles >= MASTER_CLOCK {
            self.sample_cycles -= MASTER_CLOCK;
            let sample = self.drive.clock_44100hz(
                &mut self.cdc,
                RchipDmaArgs {
                    word_ram: &mut self.word_ram,
                    prg_ram: &mut self.prg_ram,
                    // CDC DMA can only write to PRG RAM while the sub CPU is on the bus
                    prg_ram_accessible: !(self.registers.sub_cpu_busreq
                        || self.registers.sub_cpu_reset),
                    pcm: &mut self.pcm,
                },
            );
            self.sound.push_cd(sample);
        }
    }

    fn tick_pcm(&mut self, cycles: u64) {
        let sound = &mut self.sound;
        self.pcm.tick(cycles, |(left, right)| sound.push_pcm([left, right]));
    }

    /// Nothing that is not in a state is known after one was loaded.
    pub fn loaded(&mut self) {
        let Time { console_clock, cycles, cycles_left, .. } = self.time;
        self.time = Time::new(console_clock, cycles, cycles_left);
        self.sub_did_more = true;
        self.sub_changed_devices = false;
    }

    /// Finds when the devices are due, when they just had their time: when the drive's clock of
    /// 75 Hz or DMA goes on, or when a timer or the graphics chip may end. All else is only
    /// seen after [`Bus::sync`] or the console's catching up, as samples, the stopwatch and how
    /// long the decoder's interrupt lasts.
    pub fn find_due(&mut self) {
        let samples = if self.cdc.can_dma() { 1 } else { self.drive.samples_until_75hz() };
        let drive = (samples * MASTER_CLOCK - self.sample_cycles).div_ceil(CD_SAMPLES);
        let timer = match (self.registers.timer_counter, self.registers.timer_interval) {
            (0, 0) => None,
            (0, interval) => Some(u64::from(interval)),
            (counter, _) => Some(u64::from(counter) - 1),
        };
        let timer = timer.map_or(u64::MAX, |more| self.timer_divider + more * TIMER_DIVIDER);
        self.time.set_due_in(drive.min(timer).min(self.graphics.cycles_until_due()));
    }

    fn tick_timers(&mut self, mut cycles: u64) {
        while cycles >= self.timer_divider {
            cycles -= self.timer_divider;
            self.timer_divider = TIMER_DIVIDER;

            let registers = &mut self.registers;
            match registers.timer_counter {
                0 => registers.timer_counter = registers.timer_interval,
                1 => {
                    registers.timer_interrupt_pending = true;
                    registers.timer_counter = 0;
                }
                _ => registers.timer_counter -= 1,
            }
            registers.stopwatch_counter = (registers.stopwatch_counter + 1) & 0x0FFF;
        }
        self.timer_divider -= cycles;
    }

    /// The reset button.
    pub fn reset(&mut self) {
        self.drive.reset();
        self.cdc.reset();
        self.registers = SegaCdRegisters::new();
        self.pcm.disable();
    }

    // $000000-$1FFFFF: the boot code at $000000-$01FFFF, PRG RAM at $020000-$03FFFF, mirrored
    // repeatedly. After that is word RAM
    pub fn main_read<const WORD: bool>(&self, address: u32) -> u16 {
        if address & 0x200000 != 0 {
            return if WORD {
                self.word_ram.main_cpu_read_word(address)
            } else {
                self.word_ram.main_cpu_read_ram(address).into()
            };
        }
        let word = if address & 0x20000 != 0 {
            self.prg_ram[(self.registers.main_prg_ram_addr(address) >> 1) as usize]
        } else {
            // HINT vector ($000070-$000073) should read out the register value
            match address & 0x1FFFE {
                0x70 => 0xFFFF,
                0x72 => self.registers.h_interrupt_vector,
                address => self.firmware.word(address).unwrap_or_else(|| boot::read(address)),
            }
        };
        #[cfg(feature = "trace")]
        let word = {
            use crate::trace::{Reader, SUB_BIOS_END, read_bios};
            let window = self.registers.main_prg_ram_addr(address);
            match address & 0x20000 {
                0 => read_bios(Reader::Console, address & 0x1FFFF, word),
                _ if window < SUB_BIOS_END => read_bios(Reader::Window, window, word),
                _ => word,
            }
        };
        if WORD { word } else { word.be_byte(address & 1).into() }
    }

    pub fn main_write<const WORD: bool>(&mut self, address: u32, value: u16) {
        if address & 0x200000 != 0 {
            if WORD {
                self.word_ram.main_cpu_write_word(address, value);
            } else {
                self.word_ram.main_cpu_write_ram(address, value as u8);
            }
        } else if address & 0x20000 != 0 {
            let address = self.registers.main_prg_ram_addr(address);
            self.write_prg_ram::<WORD>(address, value, ScdCpu::Main);
        }
    }

    fn write_prg_ram<const WORD: bool>(&mut self, address: u32, value: u16, cpu: ScdCpu) {
        if cpu == ScdCpu::Main && !(self.registers.sub_cpu_busreq || self.registers.sub_cpu_reset) {
            // The Genesis hardware cannot write to PRG RAM while the sub CPU is on the bus.
            // Dungeon Explorer depends on this or the Z80 will trash PRG RAM while the sub CPU is using it
            return;
        }

        // PRG RAM write protection applies in multiples of $200, and only to the sub CPU
        let write_protection_boundary = u32::from(self.registers.prg_ram_write_protect) * 0x200;
        if cpu == ScdCpu::Main || address >= write_protection_boundary {
            let word = &mut self.prg_ram[(address >> 1) as usize % PRG_RAM_LEN_WORDS];
            if let Some(old) = self.old_words.get_mut(self.prg_ram_writes) {
                *old = (address >> 1, *word);
            }
            self.prg_ram_writes += 1;
            match (WORD, address.bit(0)) {
                (true, _) => *word = value,
                (false, false) => word.set_msb(value as u8),
                (false, true) => word.set_lsb(value as u8),
            }
        }
    }

    // $400000-$7FFFFF: the cartridge for saves, at odd addresses only
    pub fn read_ram_cartridge<const WORD: bool>(&self, address: u32) -> u16 {
        if !self.ram_cartridge {
            return if WORD { 0xFFFF } else { 0xFF };
        }
        let address = if WORD { address | 1 } else { address };
        if !address.bit(0) {
            return 0x00;
        }
        match (address >> 20) & 3 {
            0 => RAM_CARTRIDGE_SIZE_BYTE.into(),
            1 => 0x00,
            // Mirrored every 256KB
            2 => self.saves[ram_cartridge(address)].into(),
            _ => self.ram_cartridge_writes_enabled.into(),
        }
    }

    pub fn write_ram_cartridge<const WORD: bool>(&mut self, address: u32, value: u16) {
        if !self.ram_cartridge {
            return;
        }
        let address = if WORD { address | 1 } else { address };
        match (address >> 20) & 3 {
            2 if address.bit(0) && self.ram_cartridge_writes_enabled => {
                self.saves[ram_cartridge(address)] = value as u8;
                self.saves_written = true;
            }
            3 if address.bit(0) => self.ram_cartridge_writes_enabled = value.bit(0),
            _ => {}
        }
    }

    // $A12000-$A1202F: Sega CD gate array registers
    pub fn main_read_register<const WORD: bool>(&mut self, address: u32) -> u16 {
        let word = match address {
            0xA12000 | 0xA12001 => {
                // Initialization / reset
                (u16::from(self.registers.software_interrupt_enabled) << 15)
                    | (u16::from(self.registers.software_interrupt_pending) << 8)
                    | (u16::from(self.registers.sub_cpu_busreq) << 1)
                    | u16::from(!self.registers.sub_cpu_reset)
            }
            0xA12002 | 0xA12003 => {
                // Memory mode / write protect
                (u16::from(self.registers.prg_ram_write_protect) << 8)
                    | (u16::from(self.registers.prg_ram_bank) << 6)
                    | u16::from(self.word_ram.read_control())
            }
            0xA12004 | 0xA12005 => {
                let cdc = &self.cdc;
                let end_of_data_transfer = cdc.end_of_data_transfer();
                let data_ready = cdc.data_ready();
                let dd_bits = cdc.device_destination().to_bits();

                (u16::from(end_of_data_transfer) << 15)
                    | (u16::from(data_ready) << 14)
                    | (u16::from(dd_bits) << 8)
            }
            0xA12006 | 0xA12007 => {
                // HINT vector
                self.registers.h_interrupt_vector
            }
            0xA12008 | 0xA12009 => {
                // CDC host data
                self.cdc.read_host_data(ScdCpu::Main)
            }
            0xA1200C | 0xA1200D => {
                // Stopwatch
                self.registers.stopwatch_counter
            }
            0xA1200E | 0xA1200F => {
                // Communication flags
                u16::from_be_bytes([
                    self.registers.main_cpu_communication_flags,
                    self.registers.sub_cpu_communication_flags,
                ])
            }
            0xA12010..=0xA1201F => {
                // Communication command buffers
                self.registers.communication_commands[((address & 0xF) >> 1) as usize]
            }
            0xA12020..=0xA1202F => {
                // Communication status buffers
                self.registers.communication_statuses[((address & 0xF) >> 1) as usize]
            }
            _ => 0,
        };

        if WORD { word } else { word.be_byte(address & 1).into() }
    }

    // $A12000-$A1202F: Sega CD gate array registers
    pub fn main_write_register<const WORD: bool>(&mut self, address: u32, value: u16) {
        let value_msb = if WORD { value.msb() } else { value as u8 };
        let value_lsb = value.lsb();

        match address {
            0xA12000 | 0xA12001 => {
                // Initialization / reset
                if WORD || !address.bit(0) {
                    // Level 2 is dropped when the sub CPU has it off. Arslan Senki's console sends it
                    // then, and waits until it is not pending. ares does this too, and the base
                    // keeps it. That the hardware does so rests on these two, and not on a test of it
                    self.registers.software_interrupt_pending =
                        value_msb.bit(0) && self.registers.software_interrupt_enabled;
                }

                if WORD || address.bit(0) {
                    self.registers.sub_cpu_busreq = value_lsb.bit(1);
                    self.registers.sub_cpu_reset = !value_lsb.bit(0);
                }
            }
            0xA12002 | 0xA12003 => {
                // Memory mode / write protect
                if WORD || !address.bit(0) {
                    self.registers.prg_ram_write_protect = value_msb;
                }

                if WORD || address.bit(0) {
                    self.registers.prg_ram_bank = value_lsb >> 6;
                    self.word_ram.main_cpu_write_control(value_lsb);
                }
            }
            0xA12006 | 0xA12007 => {
                // HINT vector
                // Byte-size writes copy the byte into both halves
                self.registers.h_interrupt_vector =
                    if WORD { value } else { u16::from_ne_bytes([value as u8; 2]) };
            }
            0xA12008 | 0xA12009 => {
                // CDC host data
                self.cdc.write_host_data(ScdCpu::Main);
            }
            0xA1200E | 0xA1200F => {
                // Communication flags; only main CPU flags are writable
                // Byte-size writes always write the flags regardless of address
                self.registers.main_cpu_communication_flags = value_msb;
            }
            0xA12010..=0xA1201F => {
                // Communication command buffers
                let idx = (address & 0xF) >> 1;
                let command = &mut self.registers.communication_commands[idx as usize];
                if WORD {
                    *command = value;
                } else if !address.bit(0) {
                    command.set_msb(value as u8);
                } else {
                    command.set_lsb(value as u8);
                }
            }
            _ => {}
        }
    }

    #[allow(clippy::match_same_arms)]
    fn sub_read_register<const WORD: bool>(&mut self, address: u32) -> u16 {
        // All others have what a device does, or reading them does something
        let simple = matches!(
            address & SUB_REGISTER_ADDRESS_MASK,
            0x000..=0x003 | 0x00E..=0x033 | 0x042..=0x057
        );
        self.sub_did_more |= !simple;
        // The decoder's registers and data, and the stopwatch
        if matches!(address & SUB_REGISTER_ADDRESS_MASK, 0x006..=0x00D) {
            self.sync();
        }

        let word = match address & SUB_REGISTER_ADDRESS_MASK {
            0x000 | 0x001 => {
                // LED / reset
                // TODO version in bits 7-4
                // Bit 0 (CD drive operable) hardcoded to 1
                (u16::from(self.registers.led_green) << 9)
                    | (u16::from(self.registers.led_red) << 8)
                    | 1
            }
            0x002 | 0x003 => {
                // PRG RAM write protect / memory mode
                (u16::from(self.registers.prg_ram_write_protect) << 8)
                    | (u16::from(self.word_ram.priority_mode().to_bits()) << 3)
                    | u16::from(self.word_ram.read_control())
            }
            0x004 | 0x005 => {
                // CDC mode / register address

                let cdc = &self.cdc;
                let end_of_data_transfer = cdc.end_of_data_transfer();
                let data_ready = cdc.data_ready();
                let dd_bits = cdc.device_destination().to_bits();

                (u16::from(end_of_data_transfer) << 15)
                    | (u16::from(data_ready) << 14)
                    | (u16::from(dd_bits) << 8)
                    | u16::from(cdc.register_address())
            }
            0x006 | 0x007 if WORD || address.bit(0) => {
                // CDC register data
                self.cdc.read_register().into()
            }
            0x008 | 0x009 => {
                // CDC host data
                self.cdc.read_host_data(ScdCpu::Sub)
            }
            0x00A | 0x00B => {
                // CDC DMA address (bits 18-3)
                (self.cdc.dma_address() >> 3) as u16
            }
            0x00C | 0x00D => {
                // Stopwatch
                self.registers.stopwatch_counter
            }
            0x00E | 0x00F => {
                // Communication flags
                u16::from_be_bytes([
                    self.registers.main_cpu_communication_flags,
                    self.registers.sub_cpu_communication_flags,
                ])
            }
            0x010..=0x01F => {
                // Communication command buffers
                self.registers.communication_commands[((address & 0xF) >> 1) as usize]
            }
            0x020..=0x02F => {
                // Communication status buffers
                self.registers.communication_statuses[((address & 0xF) >> 1) as usize]
            }
            0x030 | 0x031 if WORD || address.bit(0) => {
                // Timer
                self.registers.timer_interval.into()
            }
            0x032 | 0x033 if WORD || address.bit(0) => {
                // Interrupt mask control
                (u16::from(self.registers.subcode_interrupt_enabled) << 6)
                    | (u16::from(self.registers.cdc_interrupt_enabled) << 5)
                    | (u16::from(self.registers.cdd_interrupt_enabled) << 4)
                    | (u16::from(self.registers.timer_interrupt_enabled) << 3)
                    | (u16::from(self.registers.software_interrupt_enabled) << 2)
                    | (u16::from(self.registers.graphics_interrupt_enabled) << 1)
            }
            0x034 | 0x035 => {
                // CDD fader, only bit 15 (fader processing) is readable and it's fine to always
                // set it to 0
                0
            }
            0x036 | 0x037 => {
                // CDD control
                (u16::from(!self.drive.playing_audio()) << 8)
                    | (u16::from(self.registers.cdd_host_clock_on) << 2)
            }
            0x038..=0x041 => {
                // CDD status
                let relative_addr = ((address - 8) & 0xE) as usize;
                let cdd_status = self.drive.status();
                u16::from_be_bytes([cdd_status[relative_addr], cdd_status[relative_addr + 1]])
            }
            0x042..=0x04B => {
                // CDD command
                let relative_addr = ((address - 2) & 0xE) as usize;
                let cdd_command = &self.registers.cdd_command;
                u16::from_be_bytes([cdd_command[relative_addr], cdd_command[relative_addr + 1]])
            }
            0x04C | 0x04D if WORD || address.bit(0) => {
                // Font color
                self.font.read_color().into()
            }
            0x04E | 0x04F => {
                // Font bits
                self.font.font_bits()
            }
            0x050..=0x057 => {
                // Font data
                self.font.read_font_data(address)
            }
            0x058..=0x067 => {
                // Graphics coprocessor
                self.graphics.read_register(address)
            }
            _ => 0,
        };

        if WORD { word } else { word.be_byte(address & 1).into() }
    }

    fn sub_write_register<const WORD: bool>(&mut self, address: u32, value: u16) {
        let value_msb = if WORD { value.msb() } else { value as u8 };
        let value_lsb = value.lsb();

        match address & SUB_REGISTER_ADDRESS_MASK {
            // The decoder and its DMA, the stopwatch and the timer, and the chip's start
            0x004..=0x00D | 0x030..=0x031 | 0x066..=0x067 => self.sync_and_change(),
            // What the drive plays
            0x000..=0x001 | 0x034..=0x035 | 0x042..=0x04B => self.sync(),
            // The graphics chip only works while the sub CPU can use word RAM
            0x002..=0x003 if self.graphics.is_working() => self.sync_and_change(),
            _ => {}
        }

        match address & SUB_REGISTER_ADDRESS_MASK {
            0x000 | 0x001 => {
                // LED / reset
                if WORD || !address.bit(0) {
                    self.registers.led_green = value_msb.bit(1);
                    self.registers.led_red = value_msb.bit(0);
                }

                if (WORD || address.bit(0)) && !value_lsb.bit(0) {
                    // TODO official documentation says that this reset takes about 100ms - unclear what happens during that time
                    self.drive.reset();
                }
            }
            0x002 | 0x003 => {
                // Memory mode
                self.word_ram.sub_cpu_write_control(value_lsb);
            }
            0x004 | 0x005 => {
                // CDC mode / register address
                if WORD || !address.bit(0) {
                    let device_destination = DeviceDestination::from_bits(value_msb & 7);
                    self.cdc.set_device_destination(device_destination);
                }

                if WORD || address.bit(0) {
                    let register_address = value_lsb & cdc::REGISTER_ADDRESS_MASK;
                    self.cdc.set_register_address(register_address);
                }
            }
            0x006 | 0x007 if WORD || address.bit(0) => {
                // CDC register data
                self.cdc.write_register(value_lsb);
            }
            0x008 | 0x009 => {
                // CDC host data
                self.cdc.write_host_data(ScdCpu::Sub);
            }
            0x00A | 0x00B => {
                // CDC DMA address (bits 18-3)
                let word = if WORD { value } else { u16::from_ne_bytes([value as u8; 2]) };
                let dma_address = u32::from(word) << 3;
                self.cdc.set_dma_address(dma_address);
            }
            0x00C | 0x00D => {
                // Stopwatch (12 bits)
                let word = if WORD { value } else { u16::from_ne_bytes([value as u8; 2]) };
                self.registers.stopwatch_counter = word & 0xFFF;
            }
            0x00E | 0x00F => {
                // Communication flags
                // Only low byte (sub CPU) is writable, but byte-size writes always write the flags
                self.registers.sub_cpu_communication_flags = value as u8;
            }
            0x020..=0x02F => {
                // Communication status buffers
                let idx = (address & 0xF) >> 1;
                let status = &mut self.registers.communication_statuses[idx as usize];
                if WORD {
                    *status = value;
                } else if !address.bit(0) {
                    status.set_msb(value as u8);
                } else {
                    status.set_lsb(value as u8);
                }
            }
            0x030 | 0x031 => {
                // Timer
                self.registers.timer_interval = value as u8;
                self.registers.timer_counter = value as u8;
            }
            0x032 | 0x033 if WORD || address.bit(0) => {
                // Interrupt mask control
                self.registers.subcode_interrupt_enabled = value.bit(6);
                self.registers.cdc_interrupt_enabled = value.bit(5);
                self.registers.cdd_interrupt_enabled = value.bit(4);
                self.registers.timer_interrupt_enabled = value.bit(3);
                self.registers.software_interrupt_enabled = value.bit(2);
                self.registers.graphics_interrupt_enabled = value.bit(1);

                // Disabling the graphics interrupt should clear any pending interrupt
                if !self.registers.graphics_interrupt_enabled {
                    self.graphics.acknowledge_interrupt();
                }
            }
            0x034 | 0x035 => {
                // CDD fader
                let word = if WORD { value } else { u16::from_ne_bytes([value as u8; 2]) };
                self.drive.set_fader_volume(word);
            }
            0x036 | 0x037 if WORD || address.bit(0) => {
                // CDD control
                self.registers.cdd_host_clock_on = value.bit(2);
            }
            0x042..=0x04B => {
                // CDD command
                let relative_addr = ((address - 2) & 0xF) as usize;

                if WORD {
                    self.registers.cdd_command[relative_addr] = value.msb();
                    self.registers.cdd_command[relative_addr + 1] = value.lsb();
                } else {
                    self.registers.cdd_command[relative_addr] = value as u8;
                }

                // Writes to the last byte trigger a CDD command send
                if (WORD && relative_addr == 8) || (!WORD && relative_addr == 9) {
                    self.drive.send_command(self.registers.cdd_command);
                }
            }
            0x04C | 0x04D => {
                // Font color
                self.font.write_color(value as u8);
            }
            0x04E | 0x04F => {
                // Font bits
                if WORD {
                    self.font.write_font_bits(value);
                } else if !address.bit(0) {
                    self.font.write_font_bits_msb(value as u8);
                } else {
                    self.font.write_font_bits_lsb(value as u8);
                }
            }
            0x058..=0x067 => {
                // Graphics coprocessor
                if WORD {
                    self.graphics.write_register_word(address, value);
                } else {
                    self.graphics.write_register_byte(address, value as u8);
                }
            }
            _ => {}
        }
    }

    /// Nearly all of what the sub CPU reads is PRG RAM.
    #[inline]
    fn sub_read<const WORD: bool>(&mut self, address: u32) -> u16 {
        #[cfg(feature = "trace")]
        crate::trace::read(crate::trace::Cpu::Sub, address);
        if address & 0x80000 != 0 {
            return self.sub_read_other::<WORD>(address);
        }
        let word = self.prg_ram[(address >> 1) as usize % PRG_RAM_LEN_WORDS];
        #[cfg(feature = "trace")]
        let word = {
            use crate::trace::{Reader, SUB_BIOS_END, read_bios};
            let address = address & 0x7FFFF;
            if address < SUB_BIOS_END { read_bios(Reader::Sub, address, word) } else { word }
        };
        if WORD { word } else { word.be_byte(address & 1).into() }
    }

    #[inline(never)]
    fn sub_read_other<const WORD: bool>(&mut self, address: u32) -> u16 {
        self.sub_used_more = true;
        // Only A0-A19 are connected for the sub CPU:
        //   https://gendev.spritesmind.net/forum/viewtopic.php?p=18935#p18935
        let address = address & 0xFFFFF;
        match address {
            0x80000..=0xDFFFF => {
                // Word RAM
                self.sub_did_more = true;
                if WORD {
                    self.word_ram.sub_cpu_read_word(address)
                } else {
                    self.word_ram.sub_cpu_read_ram(address).into()
                }
            }
            0xE0000..=0xEFFFF => {
                // Backup RAM (odd addresses)
                // Canonically located at $E0000-$E3FFF, mirrored up to $EFFFF
                if WORD || address.bit(0) {
                    let backup_ram_addr = (address & 0x3FFF) >> 1;
                    self.saves[backup_ram_addr as usize].into()
                } else {
                    0
                }
            }
            0xF0000..=0xF7FFF => {
                // PCM sound chip (odd addresses)
                // Canonically located at $F0000-$F3FFF, mirrored at $F4000-$F7FFF
                self.sub_did_more = true;
                self.sync();
                if WORD || address.bit(0) {
                    self.pcm.read((address & 0x3FFF) >> 1).into()
                } else {
                    0
                }
            }
            0xF8000..=0xFFFFF => {
                // Sub CPU registers
                // Canonically located at $F8000-$F81FF, mirrored up to $FFFFF
                let value = self.sub_read_register::<WORD>(address);
                self.find_interrupt();
                value
            }
            _ => unreachable!("PRG RAM is read in another place"),
        }
    }

    /// So is most of what it writes.
    #[inline]
    fn sub_write<const WORD: bool>(&mut self, address: u32, value: u16) {
        if address & 0x80000 == 0 {
            self.write_prg_ram::<WORD>(address & 0x7FFFF, value, ScdCpu::Sub);
        } else {
            self.sub_write_other::<WORD>(address, value);
        }
    }

    #[inline(never)]
    fn sub_write_other<const WORD: bool>(&mut self, address: u32, value: u16) {
        self.sub_did_more = true;
        self.sub_used_more = true;
        let address = address & 0xFFFFF;
        match address {
            0x80000..=0xDFFFF => {
                // Word RAM
                if WORD {
                    self.word_ram.sub_cpu_write_word(address, value);
                } else {
                    self.word_ram.sub_cpu_write_ram(address, value as u8);
                }
            }
            0xE0000..=0xEFFFF => {
                // Backup RAM (odd addresses)
                // Canonically located at $E0000-$E3FFF, mirrored up to $EFFFF
                if WORD || address.bit(0) {
                    let backup_ram_addr = (address & 0x3FFF) >> 1;
                    self.saves[backup_ram_addr as usize] = value as u8;
                    self.saves_written = true;
                }
            }
            0xF0000..=0xF7FFF => {
                // PCM sound chip (odd addresses)
                // Canonically located at $F0000-$F3FFF, mirrored at $F4000-$F7FFF
                self.sync();
                if WORD || address.bit(0) {
                    self.pcm.write((address & 0x3FFF) >> 1, value as u8);
                }
            }
            0xF8000..=0xFFFFF => {
                // Sub CPU registers
                // Canonically located at $F8000-$F81FF, mirrored up to $FFFFF
                let register_addr = address & SUB_REGISTER_ADDRESS_MASK;
                if matches!(register_addr, 0x002 | 0x003) {
                    // Hack: Buffer writes to the word RAM control register until the next sub CPU instruction
                    // Fixes possible crashing in Silpheed due to a race condition in its word RAM handoff code
                    self.control_writes.push((address, value, WORD));
                } else {
                    self.sub_write_register::<WORD>(address, value);
                    self.find_interrupt();
                }
            }
            _ => unreachable!("PRG RAM is written in another place"),
        }
    }

    /// From now on, the sub CPU's writes to PRG RAM are kept.
    pub fn watch_prg_ram(&mut self) {
        self.prg_ram_writes = 0;
    }

    /// Whether what the sub CPU wrote to since then is as it was. When it wrote too often to keep
    /// all of it, this says that it is not.
    pub fn prg_ram_is_as_it_was(&self) -> bool {
        let Some(old) = self.old_words.get(..self.prg_ram_writes) else { return false };
        // Only the first write to a word had what was there
        old.iter().enumerate().all(|(n, &(at, word))| {
            self.prg_ram[at as usize % PRG_RAM_LEN_WORDS] == word
                || old[..n].iter().any(|other| other.0 == at)
        })
    }

    /// The level of the sub CPU's interrupt.
    pub fn interrupt(&self) -> u8 {
        self.interrupt
    }

    /// Finds the level of the sub CPU's interrupt, before it runs. While it does, only what it does
    /// itself can change it, and that finds it again.
    pub fn find_interrupt(&mut self) {
        self.interrupt = if self.interrupts_held { 0 } else { self.pending_interrupt() };
    }

    /// The highest level of interrupt that is there, without what holds it.
    pub fn pending_interrupt(&self) -> u8 {
        if self.registers.cdc_interrupt_enabled && self.cdc.interrupt_pending() {
            // INT5: CDC interrupt
            5
        } else if self.registers.cdd_interrupt_enabled && self.drive.interrupt_pending() {
            // INT4: CDD interrupt
            4
        } else if self.registers.timer_interrupt_enabled && self.registers.timer_interrupt_pending {
            // INT3: Timer interrupt
            3
        } else if self.registers.software_interrupt_enabled
            && self.registers.software_interrupt_pending
        {
            // INT2: Software interrupt from main CPU
            2
        } else if self.registers.graphics_interrupt_enabled && self.graphics.interrupt_pending() {
            // INT1: Graphics interrupt
            1
        } else {
            0
        }
    }

    /// Whether there is something for [`Bus::flush_control_writes`].
    pub fn has_control_writes(&self) -> bool {
        !self.control_writes.is_empty()
    }

    /// What was written to the control of word RAM is there from the next instruction on.
    pub fn flush_control_writes(&mut self) {
        let mut writes = mem::take(&mut self.control_writes);
        for (address, value, word) in writes.drain(..) {
            if word {
                self.sub_write_register::<true>(address, value);
            } else {
                self.sub_write_register::<false>(address, value);
            }
        }
        self.control_writes = writes;
    }
}

/// Where the cartridge's memory for saves has an address.
fn ram_cartridge(address: u32) -> usize {
    BACKUP_RAM_LEN + (((address & 0x3FFFF) >> 1) as usize & (RAM_CARTRIDGE_LEN - 1))
}

impl md_m68000::BusInterface for Bus {
    #[inline]
    fn read_byte(&mut self, address: u32) -> u8 {
        self.firmware_reads.sub(address & 0xFFFFF, 1);
        let value = self.sub_read::<false>(address) as u8;
        self.sub_watch.note_read(address, value.into(), false);
        value
    }

    #[inline]
    fn read_word(&mut self, address: u32) -> u16 {
        self.firmware_reads.sub(address & 0xFFFFF, 2);
        let value = self.sub_read::<true>(address);
        self.sub_watch.note_read(address, value, true);
        value
    }

    /// The same as [`Self::read_word`], but for what is noted of reads of the console's program.
    #[inline]
    fn read_program(&mut self, address: u32) -> u16 {
        self.sub_read::<true>(address)
    }

    #[inline]
    fn write_byte(&mut self, address: u32, value: u8) {
        self.sub_watch.note_write(address, value.into(), false);
        self.sub_write::<false>(address, value.into());
    }

    #[inline]
    fn write_word(&mut self, address: u32, value: u16) {
        self.sub_watch.note_write(address, value, true);
        self.sub_write::<true>(address, value);
    }

    #[inline]
    fn ahead(&mut self, address: u32) -> Option<u64> {
        // Only DMA could change PRG RAM while an instruction reads. Where the devices can do that,
        // they are due, and they had their time before the step. So a sync does not do it
        if self.exact.is_on() {
            return None;
        }
        four_words(&self.prg_ram[..], address & 0xFFFFF)
    }

    fn interrupt_level(&self) -> u8 {
        self.interrupt
    }

    fn acknowledge_interrupt(&mut self, interrupt_level: u8) {
        // Unlike the Genesis VDP, the Sega CD does appear to acknowledge the correct interrupt
        // when the sub CPU acknowledges an interrupt. Not doing this causes some mcd-verificator
        // tests to fail
        self.sub_did_more = true;
        match interrupt_level {
            5 => {
                self.cdc.acknowledge_interrupt();
            }
            4 => {
                self.drive.acknowledge_interrupt();
            }
            3 => {
                self.registers.timer_interrupt_pending = false;
            }
            2 => {
                self.registers.software_interrupt_pending = false;
            }
            1 => {
                self.graphics.acknowledge_interrupt();
            }
            _ => {}
        }
        self.find_interrupt();
    }

    #[inline]
    fn halt(&self) -> bool {
        self.registers.sub_cpu_busreq
    }

    #[inline]
    fn reset(&self) -> bool {
        self.registers.sub_cpu_reset
    }
}
