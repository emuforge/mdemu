//! Implementation for external memory on the cartridge, which can be SRAM or EEPROM

mod metadata;

use crate::cartridge::eeprom::{X24C01Chip, X24C02Chip, X24C08Chip, X24C16Chip, X24C64Chip};
use crate::cartridge::external::metadata::{EepromMetadata, EepromType};
use forge_state::{StateIo, Stateful};
use md_bits::GetBit;
use std::ops::Range;

// Games that expect to have 8KB of SRAM mapped to $200001-$203FFF but don't specify that in the header
const FORCE_8KB_SRAM_CHECKSUMS: &[u32] = &[
    0x8135702C, // NHL 96 (USA, Europe)
    0xF509145F, // Might and Magic: Gates to Another World (USA, Europe)
    0x6EF7104A, // Might and Magic III: Isles of Terra (USA) (Proto)
    0x2491DF2F, // NBA Action '94 (USA) (Beta) (1994-01-04)
];

// Same as above but with 32KB of SRAM at $200001-$20FFFF
const FORCE_32KB_SRAM_CHECKSUM: &[u32] = &[
    0xA4F2F011, // Al Michaels Announces HardBall III (USA, Europe)
];

const SONIC_AND_KNUCKLES_SERIAL: &[u8] = b"GM MK-1563 ";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RamType {
    SixteenBit,
    EightBitOddAddress,
    EightBitEvenAddress,
}

#[derive(Debug, Clone)]
pub struct Ram {
    ram: Vec<u8>,
    address_mask: u32,
    ram_type: RamType,
    persistent: bool,
    dirty: bool,
    start_address: u32,
    end_address: u32,
}

/// Where it is comes from the cartridge, and not from a state.
impl Stateful for Ram {
    fn state(&mut self, io: &mut StateIo) {
        io.bytes(&mut self.ram);
        if io.loading() {
            self.dirty = true;
        }
    }
}

impl Ram {
    pub fn from_rom_header(
        mut rom: &[u8],
        checksum: u32,
        initial_ram: Option<&[u8]>,
    ) -> Option<Self> {
        // Several games have SRAM but don't declare it in the header
        if FORCE_8KB_SRAM_CHECKSUMS.contains(&checksum) {
            return Some(Self::forced_sram(8 * 1024, initial_ram));
        }

        if FORCE_32KB_SRAM_CHECKSUM.contains(&checksum) {
            return Some(Self::forced_sram(32 * 1024, initial_ram));
        }

        // Sonic & Knuckles doesn't have SRAM itself, but the locked on game might (e.g. Sonic 3)
        // S&K has 2MB of ROM so make sure the ROM is larger than that
        let serial_number = &rom[0x180..0x18B];
        if serial_number == SONIC_AND_KNUCKLES_SERIAL && rom.len() > 2 * 1024 * 1024 {
            // Skip past the first 2MB of ROM and check the header of the locked-on cartridge
            rom = &rom[2 * 1024 * 1024..];
        }

        let ram_header_bytes = &rom[0x1B0..0x1BC];

        // RAM header should always start with ASCII "RA" followed by RAM type byte and $20
        if !matches!(&ram_header_bytes[..4], &[b'R', b'A', _, 0x20]) {
            return None;
        }

        // Third byte indicates RAM type and whether or not it is persistent memory
        let (ram_type, persistent) = match ram_header_bytes[2] {
            0xA0 => (RamType::SixteenBit, false),
            0xB0 => (RamType::EightBitEvenAddress, false),
            0xB8 => (RamType::EightBitOddAddress, false),
            0xE0 => (RamType::SixteenBit, true),
            0xF0 => (RamType::EightBitEvenAddress, true),
            0xF8 => (RamType::EightBitOddAddress, true),
            _ => {
                return None;
            }
        };

        // Next 8 bytes indicate start and end addresses
        let start_address = u32::from_be_bytes([
            ram_header_bytes[4],
            ram_header_bytes[5],
            ram_header_bytes[6],
            ram_header_bytes[7],
        ]);
        let end_address = u32::from_be_bytes([
            ram_header_bytes[8],
            ram_header_bytes[9],
            ram_header_bytes[10],
            ram_header_bytes[11],
        ]);

        // The base takes any range. One that ends before it starts, or is larger than the space
        // that it is in, is not memory.
        if start_address > end_address || end_address - start_address >= 0x20_0000 {
            return None;
        }

        let ram_len = if ram_type == RamType::SixteenBit {
            end_address - start_address + 1
        } else {
            (end_address - start_address) / 2 + 1
        };

        let ram = match initial_ram {
            Some(ram) if ram.len() as u32 == ram_len => ram.to_vec(),
            _ => vec![0; ram_len as usize],
        };

        Some(Self {
            ram,
            address_mask: ram_len - 1,
            ram_type,
            persistent,
            dirty: false,
            start_address,
            end_address,
        })
    }

    fn map_address(&self, address: u32) -> Option<u32> {
        if !(self.start_address..=self.end_address).contains(&address) {
            return None;
        }

        match (self.ram_type, address.bit(0)) {
            (RamType::SixteenBit, _) => self.index(address),
            (RamType::EightBitOddAddress, false) | (RamType::EightBitEvenAddress, true) => None,
            (RamType::EightBitEvenAddress, false) | (RamType::EightBitOddAddress, true) => {
                self.index(address >> 1)
            }
        }
    }

    /// Where it is in the memory. The length is not always a power of two, and then some of the
    /// masked addresses have nothing.
    fn index(&self, address: u32) -> Option<u32> {
        Some(address & self.address_mask).filter(|&index| (index as usize) < self.ram.len())
    }

    fn read_byte(&self, address: u32) -> Option<u8> {
        self.map_address(address).map(|address| self.ram[address as usize])
    }

    fn write_byte(&mut self, address: u32, value: u8) {
        if let Some(address) = self.map_address(address) {
            self.ram[address as usize] = value;
            self.dirty = true;
        }
    }

    fn read_word(&self, address: u32) -> Option<u16> {
        let msb = self.read_byte(address);
        let lsb = self.read_byte(address.wrapping_add(1));
        match (msb, lsb) {
            (Some(msb), Some(lsb)) => Some(u16::from_be_bytes([msb, lsb])),
            (Some(msb), None) => Some(u16::from_be_bytes([msb, msb])),
            (None, Some(lsb)) => Some(u16::from_be_bytes([lsb, lsb])),
            (None, None) => None,
        }
    }

    fn write_word(&mut self, address: u32, value: u16) {
        let msb_address = self.map_address(address);
        let lsb_address = self.map_address(address.wrapping_add(1));

        let [msb, lsb] = value.to_be_bytes();
        if let Some(msb_address) = msb_address {
            self.ram[msb_address as usize] = msb;
            self.dirty = true;
        }
        if let Some(lsb_address) = lsb_address {
            self.ram[lsb_address as usize] = lsb;
            self.dirty = true;
        }

        if msb_address.is_none() && lsb_address.is_none() {}
    }

    fn forced_sram(sram_len: usize, initial_ram: Option<&[u8]>) -> Self {
        assert_ne!(sram_len, 0);

        let ram = match initial_ram {
            Some(ram) if ram.len() == sram_len => ram.to_vec(),
            _ => vec![0; sram_len],
        };

        let start_address = 0x200001;
        let end_address = 0x200001 | ((sram_len - 1) << 1);

        Self {
            ram,
            address_mask: (sram_len - 1) as u32,
            ram_type: RamType::EightBitOddAddress,
            persistent: true,
            dirty: false,
            start_address,
            end_address: end_address as u32,
        }
    }
}

#[derive(Debug, Clone)]
#[allow(clippy::large_enum_variant)]
pub enum Eeprom {
    X24C01(X24C01Chip),
    X24C02(X24C02Chip),
    X24C08(X24C08Chip),
    X24C16(X24C16Chip),
    X24C64(X24C64Chip),
}

macro_rules! match_each_eeprom {
    ($eeprom:expr, $chip:ident => $match_arm:expr) => {
        match $eeprom {
            Eeprom::X24C01($chip) => $match_arm,
            Eeprom::X24C02($chip) => $match_arm,
            Eeprom::X24C08($chip) => $match_arm,
            Eeprom::X24C16($chip) => $match_arm,
            Eeprom::X24C64($chip) => $match_arm,
        }
    };
}

impl Eeprom {
    fn handle_read(&self) -> bool {
        match_each_eeprom!(self, chip => chip.handle_read())
    }

    fn handle_data_write(&mut self, data: bool) {
        match_each_eeprom!(self, chip => chip.handle_data_write(data));
    }

    fn handle_clock_write(&mut self, clock: bool) {
        match_each_eeprom!(self, chip => chip.handle_clock_write(clock));
    }

    fn handle_dual_write(&mut self, data: bool, clock: bool) {
        match_each_eeprom!(self, chip => chip.handle_dual_write(data, clock));
    }

    fn get_and_clear_dirty_bit(&mut self) -> bool {
        match_each_eeprom!(self, chip => chip.get_and_clear_dirty_bit())
    }

    fn get_memory(&self) -> &[u8] {
        match_each_eeprom!(self, chip => chip.get_memory())
    }

    fn memory_mut(&mut self) -> &mut [u8] {
        match_each_eeprom!(self, chip => chip.memory_mut())
    }
}

#[derive(Debug, Clone)]
pub enum ExternalMemory {
    None,
    Ram(Ram),
    Eeprom {
        chip: Box<Eeprom>,
        sda_in_addr: u32,
        sda_in_bit: u8,
        sda_out_addr: u32,
        sda_out_bit: u8,
        scl_addr: u32,
        scl_bit: u8,
    },
}

impl ExternalMemory {
    pub fn from_rom(rom: &[u8], checksum: u32, initial_ram: Option<&[u8]>) -> Self {
        if let Some(ram) = Ram::from_rom_header(rom, checksum, initial_ram) {
            return Self::Ram(ram);
        }

        if let Some(eeprom_metadata) = metadata::eeprom(rom, checksum) {
            return new_eeprom(rom, initial_ram, eeprom_metadata);
        }

        Self::None
    }

    pub fn read_byte(&self, address: u32) -> Option<u8> {
        match self {
            Self::None => None,
            Self::Ram(ram) => ram.read_byte(address),
            Self::Eeprom { chip, sda_out_addr, sda_out_bit, .. } => {
                (*sda_out_addr == address).then(|| u8::from(chip.handle_read()) << *sda_out_bit)
            }
        }
    }

    pub fn read_word(&self, address: u32) -> Option<u16> {
        match self {
            Self::None => None,
            Self::Ram(ram) => ram.read_word(address),
            &Self::Eeprom { sda_out_addr, .. } => {
                if address == sda_out_addr {
                    // TODO shift left 8?
                    self.read_byte(address).map(u16::from)
                } else if address + 1 == sda_out_addr {
                    self.read_byte(address + 1).map(u16::from)
                } else {
                    None
                }
            }
        }
    }

    pub fn write_byte(&mut self, address: u32, value: u8) {
        match self {
            Self::None => {}
            Self::Ram(ram) => {
                ram.write_byte(address, value);
            }
            Self::Eeprom { chip, sda_in_addr, sda_in_bit, scl_addr, scl_bit, .. } => {
                if address == *sda_in_addr && address == *scl_addr {
                    chip.handle_dual_write(value.bit(*sda_in_bit), value.bit(*scl_bit));
                } else if address == *sda_in_addr {
                    chip.handle_data_write(value.bit(*sda_in_bit));
                } else if address == *scl_addr {
                    chip.handle_clock_write(value.bit(*scl_bit));
                }
            }
        }
    }

    pub fn write_word(&mut self, address: u32, value: u16) {
        match self {
            Self::None => {}
            Self::Ram(ram) => {
                ram.write_word(address, value);
            }
            Self::Eeprom { .. } => {
                self.write_byte(address, value as u8);
            }
        }
    }

    pub fn get_memory(&self) -> &[u8] {
        const EMPTY_SLICE: &[u8] = &[];

        match self {
            Self::None => EMPTY_SLICE,
            Self::Ram(ram) => &ram.ram,
            Self::Eeprom { chip, .. } => chip.get_memory(),
        }
    }

    /// Replaces all of its memory, if this is as long as that is.
    pub fn load_memory(&mut self, from: &[u8]) -> bool {
        let memory = match self {
            Self::None => return false,
            Self::Ram(ram) => &mut ram.ram[..],
            Self::Eeprom { chip, .. } => chip.memory_mut(),
        };
        let fits = memory.len() == from.len();
        if fits {
            memory.copy_from_slice(from);
        }
        fits
    }

    pub fn is_persistent(&self) -> bool {
        match self {
            Self::None => false,
            Self::Ram(ram) => ram.persistent,
            Self::Eeprom { .. } => true,
        }
    }

    pub fn get_and_clear_dirty_bit(&mut self) -> bool {
        match self {
            Self::None => false,
            Self::Ram(ram) => {
                let dirty = ram.dirty;
                ram.dirty = false;
                dirty
            }
            Self::Eeprom { chip, .. } => chip.get_and_clear_dirty_bit(),
        }
    }

    #[allow(clippy::range_plus_one)]
    pub fn address_range(&self) -> Range<u32> {
        match self {
            Self::None => 0..0,
            Self::Ram(ram) => ram.start_address..ram.end_address + 1,
            &Self::Eeprom { sda_in_addr, sda_out_addr, scl_addr, .. } => {
                let start = [sda_in_addr, sda_out_addr, scl_addr].into_iter().min().unwrap();
                let end = [sda_in_addr, sda_out_addr, scl_addr].into_iter().max().unwrap();
                start..end + 1
            }
        }
    }
}

fn new_eeprom(rom: &[u8], initial_ram: Option<&[u8]>, metadata: EepromMetadata) -> ExternalMemory {
    let chip = Box::new(match metadata.eeprom_type {
        EepromType::X24C01 => Eeprom::X24C01(X24C01Chip::new(initial_ram)),
        EepromType::X24C02 => Eeprom::X24C02(X24C02Chip::new(initial_ram)),
        EepromType::X24C08 => {
            if metadata::is_micro_machines_2(rom) && initial_ram.is_none() {
                // Micro Machines 2 supposedly requires EEPROM to be initialized with the string
                // "PETETEST01234567" repeatedly or it won't use chip
                let ram = "PETETEST01234567".bytes().cycle().take(1024).collect::<Vec<_>>();
                Eeprom::X24C08(X24C08Chip::new(Some(&ram)))
            } else {
                Eeprom::X24C08(X24C08Chip::new(initial_ram))
            }
        }
        EepromType::X24C16 => Eeprom::X24C16(X24C16Chip::new(initial_ram)),
        EepromType::X24C64 => Eeprom::X24C64(X24C64Chip::new(initial_ram)),
    });

    ExternalMemory::Eeprom {
        chip,
        sda_in_addr: metadata.sda_in_addr,
        sda_in_bit: metadata.sda_in_bit,
        sda_out_addr: metadata.sda_out_addr,
        sda_out_bit: metadata.sda_out_bit,
        scl_addr: metadata.scl_addr,
        scl_bit: metadata.scl_bit,
    }
}

impl Stateful for Eeprom {
    fn state(&mut self, io: &mut StateIo) {
        match_each_eeprom!(self, chip => chip.state(io));
    }
}

impl Stateful for ExternalMemory {
    fn state(&mut self, io: &mut StateIo) {
        match self {
            Self::None => {}
            Self::Ram(ram) => ram.state(io),
            Self::Eeprom { chip, .. } => chip.state(io),
        }
    }
}
