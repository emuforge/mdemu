//! Cartridges: the ROM, what is between it and the console, and memory that a battery keeps.
//!
//! What a cartridge is (its wiring and chips) is hardware, and some of it is only known from the
//! cartridge's number. No game is treated in a special way beyond what its cartridge is.

mod eeprom;
mod external;

use crate::cartridge::external::ExternalMemory;
use crate::memory::four_words;
use crate::svp::Svp;
use crate::{LoadError, Region};
use forge_state::{StateIo, Stateful};
use md_bits::{GetBit, U16Ext};
use std::{array, iter, mem};

/// The largest that is read: 32 MB, which is more than any that was sold.
const MAX_LEN: usize = 32 * 1024 * 1024;

#[derive(Clone, Debug)]
struct Rom(Box<[u16]>);

impl Rom {
    fn new(bytes: &[u8]) -> Self {
        let word = |pair: &[u8]| u16::from_be_bytes([pair[0], pair.get(1).copied().unwrap_or(0)]);
        Self(bytes.chunks(2).map(word).collect())
    }

    fn read_byte(&self, address: u32) -> Option<u8> {
        self.read_word(address).map(|word| word.be_byte(address & 1))
    }

    fn read_word(&self, address: u32) -> Option<u16> {
        self.0.get((address >> 1) as usize).copied()
    }
}

#[derive(Debug, Clone, Copy)]
struct BasicMapper {
    ram_mapped: bool,
}

forge_state::state_struct!(BasicMapper { ram_mapped });

impl BasicMapper {
    #[must_use]
    fn new(initial_ram_mapped: bool) -> Self {
        Self { ram_mapped: initial_ram_mapped }
    }

    #[must_use]
    fn read_byte(self, address: u32, rom: &Rom, external: &ExternalMemory) -> Option<u8> {
        if self.ram_mapped
            && let Some(byte) = external.read_byte(address)
        {
            Some(byte)
        } else {
            rom.read_byte(address)
        }
    }

    #[must_use]
    fn read_word(self, address: u32, rom: &Rom, external: &ExternalMemory) -> Option<u16> {
        if self.ram_mapped
            && let Some(word) = external.read_word(address)
        {
            Some(word)
        } else {
            rom.read_word(address)
        }
    }

    fn write_byte(self, address: u32, value: u8, external: &mut ExternalMemory) {
        if self.ram_mapped {
            external.write_byte(address, value);
        }
    }

    fn write_word(self, address: u32, value: u16, external: &mut ExternalMemory) {
        if self.ram_mapped {
            external.write_word(address, value);
        }
    }

    fn write_register(&mut self, address: u32, value: u8) {
        if address == 0xA130F1 {
            write_ram_mapped_register(&mut self.ram_mapped, value);
        }
    }
}

fn write_ram_mapped_register(ram_mapped: &mut bool, value: u8) {
    *ram_mapped = value.bit(0);
}

#[derive(Debug, Clone, Copy)]
struct SsfMapper {
    rom_banks: [u8; 8],
    ram_mapped: bool,
}

forge_state::state_struct!(SsfMapper { rom_banks, ram_mapped });

impl SsfMapper {
    #[must_use]
    fn new(initial_ram_mapped: bool) -> Self {
        Self { rom_banks: array::from_fn(|i| i as u8), ram_mapped: initial_ram_mapped }
    }

    #[must_use]
    fn map_address(self, address: u32) -> u32 {
        let idx = (address >> 19) & 0x07;
        let bank_number: u32 = self.rom_banks[idx as usize].into();
        (bank_number << 19) | (address & 0x07FFFF)
    }

    #[must_use]
    fn read_byte(self, address: u32, rom: &Rom, external: &ExternalMemory) -> Option<u8> {
        if self.ram_mapped
            && let Some(byte) = external.read_byte(address)
        {
            Some(byte)
        } else {
            let rom_addr = self.map_address(address);
            rom.read_byte(rom_addr)
        }
    }

    #[must_use]
    fn read_word(self, address: u32, rom: &Rom, external: &ExternalMemory) -> Option<u16> {
        if self.ram_mapped
            && let Some(word) = external.read_word(address)
        {
            Some(word)
        } else {
            let rom_addr = self.map_address(address);
            rom.read_word(rom_addr)
        }
    }

    fn write_byte(self, address: u32, value: u8, external: &mut ExternalMemory) {
        if self.ram_mapped {
            external.write_byte(address, value);
        }
    }

    fn write_word(self, address: u32, value: u16, external: &mut ExternalMemory) {
        if self.ram_mapped {
            external.write_word(address, value);
        }
    }

    fn write_register(&mut self, address: u32, value: u8) {
        match address {
            0xA130F1 => write_ram_mapped_register(&mut self.ram_mapped, value),
            0xA130F3..=0xA130FF if address.bit(0) => {
                // ROM bank registers
                let idx = (address >> 1) & 7;
                self.rom_banks[idx as usize] = value;
            }
            _ => {}
        }
    }

    #[must_use]
    #[allow(clippy::missing_panics_doc)]
    fn should_use(rom: &[u8]) -> bool {
        // Enable the bank switching mapper for any cartridge that declares its system type as "SEGA SSF"
        if &rom[0x100..0x110] == b"SEGA SSF        " {
            return true;
        }

        // If ROM is larger than 4 MB but address range is specified as $000000-$3FFFFF, assume it
        // needs the SSF mapper (Super Street Fighter II, Demons of Asteborg, various homebrew)
        if rom.len() > 0x400000 {
            let rom_range_start = u32::from_be_bytes(rom[0x1A0..0x1A4].try_into().unwrap());
            let rom_range_end = u32::from_be_bytes(rom[0x1A4..0x1A8].try_into().unwrap());
            if rom_range_start == 0x000000 && rom_range_end == 0x3FFFFF {
                return true;
            }
        }

        false
    }
}

#[derive(Clone, Debug)]
enum Mapper {
    Basic(BasicMapper),
    Ssf(SsfMapper),
    Svp(Box<Svp>),
}

impl Mapper {
    fn read_byte(&mut self, address: u32, rom: &Rom, external: &ExternalMemory) -> Option<u8> {
        match self {
            Self::Basic(mapper) => mapper.read_byte(address, rom, external),
            Self::Ssf(mapper) => mapper.read_byte(address, rom, external),
            Self::Svp(svp) => {
                let word = svp.m68k_read(address, &rom.0);
                let byte = if !address.bit(0) { word.msb() } else { word.lsb() };
                Some(byte)
            }
        }
    }

    fn read_word(&mut self, address: u32, rom: &Rom, external: &ExternalMemory) -> Option<u16> {
        match self {
            Self::Basic(mapper) => mapper.read_word(address, rom, external),
            Self::Ssf(mapper) => mapper.read_word(address, rom, external),
            Self::Svp(svp) => Some(svp.m68k_read(address, &rom.0)),
        }
    }

    fn write_byte(&mut self, address: u32, value: u8, rom: &Rom, external: &mut ExternalMemory) {
        match self {
            Self::Basic(mapper) => mapper.write_byte(address, value, external),
            Self::Ssf(mapper) => mapper.write_byte(address, value, external),
            Self::Svp(svp) => svp.m68k_write_byte(address, value, &rom.0),
        }
    }

    fn write_word(&mut self, address: u32, value: u16, rom: &Rom, external: &mut ExternalMemory) {
        match self {
            Self::Basic(mapper) => mapper.write_word(address, value, external),
            Self::Ssf(mapper) => mapper.write_word(address, value, external),
            Self::Svp(svp) => svp.m68k_write_word(address, value, &rom.0),
        }
    }

    fn write_register_byte(&mut self, address: u32, value: u8, rom: &Rom) {
        match self {
            Self::Basic(mapper) => mapper.write_register(address, value),
            Self::Ssf(mapper) => mapper.write_register(address, value),
            Self::Svp(svp) => svp.m68k_write_byte(address, value, &rom.0),
        }
    }

    fn write_register_word(&mut self, address: u32, value: u16, rom: &Rom) {
        match self {
            Self::Basic(mapper) => mapper.write_register(address | 1, value as u8),
            Self::Ssf(mapper) => mapper.write_register(address | 1, value as u8),
            Self::Svp(svp) => svp.m68k_write_word(address, value, &rom.0),
        }
    }
}

/// Which one it is comes from the cartridge, and not from a state.
impl Stateful for Mapper {
    fn state(&mut self, io: &mut StateIo) {
        match self {
            Self::Basic(mapper) => mapper.state(io),
            Self::Ssf(mapper) => mapper.state(io),
            Self::Svp(svp) => {
                svp.state(io);
                if io.loading() {
                    svp.loaded();
                    if !svp.is_sane() {
                        io.fail("the SVP has values that it cannot have");
                    }
                }
            }
        }
    }
}

/// The console that a cartridge says it is for, by what its field for that has. When it is for
/// several with Europe's, and its product code ends as European ones do, it is Europe's: of
/// 1,418 releases, 25 are like this, and all were sold in Europe. Of others it is America's, and
/// then Japan's.
///
/// Many European and Japanese cartridges have "GENESIS" as their console's name, so that only
/// says something when the field does not. Before that, 23 of these releases only said that they
/// are for other consoles.
fn region(rom: &[u8]) -> Option<Region> {
    // Some have the word in the place of the letters
    if &rom[0x1F0..0x1F6] == b"EUROPE" {
        return Some(Region::Europe);
    }
    let letters = &rom[0x1F0..0x1F3];
    let mut is_for = (*b"UJE").map(|letter| letters.contains(&letter));
    if is_for == [false; 3]
        && let Some(bits) = char::from(letters[0]).to_digit(16)
    {
        // Later ones have a hexadecimal digit, with a bit for each
        is_for = [2, 0, 3].map(|bit| bits.bit(bit));
    }
    // An American and Japanese one for a 32X has this code too
    let is_european =
        &rom[0x100..0x108] != b"SEGA 32X" && rom[0x180..0x18E].trim_ascii_end().ends_with(b"-50");
    match is_for {
        [true, _, true] | [_, true, true] if is_european => Some(Region::Europe),
        [true, ..] => Some(Region::Americas),
        [_, true, _] => Some(Region::Japan),
        [.., true] => Some(Region::Europe),
        _ => (&rom[0x100..0x10C] == b"SEGA GENESIS").then_some(Region::Americas),
    }
}

/// A file's cartridge, without what copiers did to it: their header, and the order of bytes. It is
/// what identifies a game, whichever kind of file it is in.
#[must_use]
pub fn cartridge_data(file: &[u8]) -> Vec<u8> {
    if file.len() < 0x200 { file.to_vec() } else { plain_order(file.to_vec()) }
}

/// Whether a cartridge says that it is for a 32X: in its console's name, or in the header that
/// tells a 32X how to start it. Some have only one, and some only the header without its name, so
/// it can also be one whose addresses are all in the SH-2s' memory.
fn needs_32x(rom: &[u8]) -> bool {
    let Some(header) = rom.get(0x3C0..0x3F0) else { return false };
    let long =
        |i: usize| u32::from_be_bytes([header[i], header[i + 1], header[i + 2], header[i + 3]]);
    let in_memory = |address: u32| matches!(address >> 24, 0x02 | 0x06 | 0x22 | 0x26);
    let [source, destination, size] = [0x14, 0x18, 0x1C].map(long);
    let addresses = [0x20, 0x24, 0x28, 0x2C].map(long);

    &rom[0x100..0x108] == b"SEGA 32X"
        || header.starts_with(b"MARS CHECK MODE")
        || (addresses.into_iter().all(|address| in_memory(address) && address % 2 == 0)
            && (source as usize) < rom.len()
            && size % 4 == 0
            && u64::from(destination) + u64::from(size) <= 0x40000)
}

/// A cartridge in the console.
#[derive(Clone, Debug)]
pub struct Cartridge {
    rom: Rom,
    external: ExternalMemory,
    mapper: Mapper,
    region: Region,
    needs_32x: bool,
}

impl Stateful for Cartridge {
    fn state(&mut self, io: &mut StateIo) {
        let Self { rom, external, mapper, region: _, needs_32x: _ } = self;
        if !io.loading()
            && let Mapper::Svp(svp) = mapper
        {
            svp.catch_up(&rom.0);
        }
        external.state(io);
        mapper.state(io);
    }
}

const TRIPLE_PLAY_GOLD_SERIAL: &[u8] = b"T-172116";
const TRIPLE_PLAY_96_SERIAL: &[u8] = b"T-172026";

const QUACKSHOT_REV_A_SERIAL: &[u8] = b"GM 00004054-01";

impl Cartridge {
    /// Reads a file. `save` is what its memory had.
    pub fn new(file: &[u8], save: Option<&[u8]>) -> Result<Self, LoadError> {
        if file.len() < 0x200 {
            return Err(LoadError::TooShort);
        }
        if file.len() > MAX_LEN {
            return Err(LoadError::TooLong);
        }
        // Some cartridges' numbers are not their own, so all of its data says which one it is,
        // however its file has that
        let (rom, checksum) = data_and_checksum(file);
        let mut rom_bytes = repeat_to_smallest(rom);
        let region = region(&rom_bytes).unwrap_or(Region::Americas);
        let needs_32x = needs_32x(&rom_bytes);
        let external_memory = ExternalMemory::from_rom(&rom_bytes, checksum, save);

        let serial_number = &rom_bytes[0x183..0x18B];
        let is_triple_play = rom_bytes.len() >= 0x300000
            && (serial_number == TRIPLE_PLAY_GOLD_SERIAL || serial_number == TRIPLE_PLAY_96_SERIAL);
        if is_triple_play {
            fix_triple_play_rom(&mut rom_bytes);
        }

        // Initialize ram_mapped to true if external memory is present and the address range is past
        // the end of ROM, _or_ if the cartridge has EEPROM (some >2MB EEPROM games depend on this).
        // Some games with cartridge RAM will never write to $A130F1, assuming RAM is always mapped.
        //
        // Triple Play's RAM is mapped to $200000-$20FFFF while ROM is mapped
        // to $000000-$1FFFFF + $300000-$3FFFFF, and it never writes to $A130F1
        let external_present = !matches!(external_memory, ExternalMemory::None);
        let is_eeprom = matches!(external_memory, ExternalMemory::Eeprom { .. });
        let ram_start_past_rom = external_memory.address_range().start >= rom_bytes.len() as u32;
        let initial_ram_mapped =
            external_present && (ram_start_past_rom || is_eeprom || is_triple_play);

        let serial_number = &rom_bytes[0x183..0x18B];
        let mapper = if has_svp(serial_number) {
            Mapper::Svp(Box::new(Svp::new()))
        } else if SsfMapper::should_use(&rom_bytes) {
            Mapper::Ssf(SsfMapper::new(initial_ram_mapped))
        } else {
            Mapper::Basic(BasicMapper::new(initial_ram_mapped))
        };

        if rom_bytes.len() == 0x80000 && &rom_bytes[0x180..0x18E] == QUACKSHOT_REV_A_SERIAL {
            rom_bytes = fix_quackshot_rev_a_rom(&rom_bytes);
        }

        Ok(Self { rom: Rom::new(&rom_bytes), external: external_memory, mapper, region, needs_32x })
    }

    /// What is in the slot when a disc is in the drive: nothing, but maybe a 32X.
    pub fn none(region: Region, needs_32x: bool) -> Self {
        Self {
            rom: Rom::new(&[]),
            external: ExternalMemory::None,
            mapper: Mapper::Basic(BasicMapper::new(false)),
            region,
            needs_32x,
        }
    }

    /// The console that a header is for, which is as in a cartridge at the start of a disc's data.
    pub fn header_region(header: &[u8]) -> Region {
        region(header).unwrap_or(Region::Americas)
    }

    /// Whether a disc's header says that it is for a 32X. Only some discs that need one say it.
    pub fn header_needs_32x(header: &[u8]) -> bool {
        header.get(0x100..0x108) == Some(b"SEGA 32X")
    }

    /// Whether it is for a 32X.
    pub fn needs_32x(&self) -> bool {
        self.needs_32x
    }

    /// The console that it says it is for.
    pub fn region(&self) -> Region {
        self.region
    }

    /// What a battery or an EEPROM keeps. It is empty when there is nothing to keep.
    pub fn save(&self) -> &[u8] {
        if self.external.is_persistent() { self.external.get_memory() } else { &[] }
    }

    /// Puts back what was kept, and says whether it fits.
    pub fn load_save(&mut self, save: &[u8]) -> bool {
        self.external.is_persistent() && self.external.load_memory(save)
    }

    /// Whether that was written since the last time this was asked.
    pub fn take_save_written(&mut self) -> bool {
        self.external.get_and_clear_dirty_bit() && self.external.is_persistent()
    }

    #[inline]
    pub fn read<const WORD: bool>(&mut self, address: u32, open_bus: u16) -> u16 {
        if WORD {
            self.read_word(address, open_bus)
        } else {
            self.read_byte(address, open_bus).into()
        }
    }

    #[inline]
    pub fn read_byte(&mut self, address: u32, open_bus: u16) -> u8 {
        self.mapper
            .read_byte(address, &self.rom, &self.external)
            .unwrap_or_else(|| open_bus.to_be_bytes()[(address & 1) as usize])
    }

    #[inline]
    pub fn read_word(&mut self, address: u32, open_bus: u16) -> u16 {
        self.mapper.read_word(address, &self.rom, &self.external).unwrap_or(open_bus)
    }

    #[inline]
    pub fn read_word_for_dma(&mut self, address: u32, open_bus: &mut u16) -> u16 {
        // SVP cartridge memory has the same delay issue as Sega CD word RAM; Virtua Racing sets
        // DMA source address 2 higher than the "correct" address
        match &mut self.mapper {
            Mapper::Svp(svp) => mem::replace(open_bus, svp.m68k_read(address, &self.rom.0)),
            _ => {
                *open_bus = self.read_word(address, *open_bus);
                *open_bus
            }
        }
    }

    #[inline]
    pub fn write<const WORD: bool>(&mut self, address: u32, value: u16) {
        if WORD {
            self.write_word(address, value);
        } else {
            self.write_byte(address, value as u8);
        }
    }

    #[inline]
    pub fn write_byte(&mut self, address: u32, value: u8) {
        match address {
            0x000000..=0x7FFFFF => {
                self.mapper.write_byte(address, value, &self.rom, &mut self.external);
            }
            0xA13000..=0xA15FFF => {
                self.mapper.write_register_byte(address, value, &self.rom);
            }
            _ => {}
        }
    }

    #[inline]
    pub fn write_word(&mut self, address: u32, value: u16) {
        match address {
            0x000000..=0x7FFFFF => {
                self.mapper.write_word(address, value, &self.rom, &mut self.external);
            }
            0xA13000..=0xA15FFF => {
                self.mapper.write_register_word(address, value, &self.rom);
            }
            _ => {}
        }
    }

    /// The address before which there is only its program, whatever is written to it.
    pub fn plain_end(&self) -> u32 {
        let most = match self.mapper {
            Mapper::Basic(_) => 0x400000,
            Mapper::Ssf(_) => return 0,
            // The SVP's memory comes after it
            Mapper::Svp(_) => 0x200000,
        };
        let end = (self.rom.0.len() * 2).min(most) as u32;
        let is_plain = |address: &u32| {
            let byte = |address| self.external.read_byte(address).is_none();
            self.external.read_word(*address).is_none() && byte(*address) && byte(*address + 1)
        };
        (0..end).step_by(2).find(|address| !is_plain(address)).unwrap_or(end)
    }

    /// A word of its program, if it is that long.
    #[inline]
    pub fn program(&self, address: u32) -> Option<u16> {
        self.rom.read_word(address)
    }

    /// Four words of its program, if it is that long.
    #[inline]
    pub fn program_ahead(&self, address: u32) -> Option<u64> {
        four_words(&self.rom.0, address)
    }

    /// Whether reading it can change something, or what is read can change without a write.
    pub fn is_steady(&self) -> bool {
        !matches!(self.mapper, Mapper::Svp(_))
    }

    #[inline]
    pub fn tick(&mut self, m68k_cycles: u32) {
        if let Mapper::Svp(svp) = &mut self.mapper {
            svp.tick(&self.rom.0, m68k_cycles);
        }
    }
}

fn plain_order(rom: Vec<u8>) -> Vec<u8> {
    ensure_big_endian(deinterleave_rom(remove_copier_header(rom)))
}

/// A file's data, and the checksum of that. It is the same for each way that a file can have it.
fn data_and_checksum(file: &[u8]) -> (Vec<u8>, u32) {
    let data = plain_order(file.to_vec());
    let checksum = crc32(&data);
    (data, checksum)
}

fn repeat_to_smallest(mut rom: Vec<u8>) -> Vec<u8> {
    // A cartridge smaller than this repeats, as its upper address lines are not connected
    const MIN_ROM_LEN: usize = 1024;
    while rom.len() < MIN_ROM_LEN {
        rom.extend_from_within(..);
    }
    rom
}

fn remove_copier_header(rom: Vec<u8>) -> Vec<u8> {
    // Some older ROMs contain a useless 512-byte copier header; remove it if present
    if rom.len() & 0x3FF != 0x200 || rom.len() < 0x400 {
        // ROM length is not off by 512 from a reasonable number
        return rom;
    }

    // TMSS header is normally at $100-$103, would be at $303-$304 with the 512-byte header
    let tmss_header = &rom[0x300..0x304];

    // Interleaved header bytes are normally at $80-$81 for even and $2080-$2081 for odd
    // (a short one cannot be interleaved)
    let interleaved_tmss_even = rom.get(0x0280..0x0282);
    let interleaved_tmss_odd = rom.get(0x2280..0x2282);

    if tmss_header != b"SEGA"
        && tmss_header != b"ESAG"
        && !(interleaved_tmss_even == Some(b"EA") && interleaved_tmss_odd == Some(b"SG"))
    {
        // Removing the copier header would not produce a valid TMSS header
        return rom;
    }

    rom.into_iter().skip(512).collect()
}

fn ensure_big_endian(mut rom: Vec<u8>) -> Vec<u8> {
    // Every licensed game contains the ASCII string "SEGA" at $100-$104 in ROM
    // If the string "ESAG" is detected there, byteswap the ROM
    if &rom[0x100..0x104] == b"ESAG" {
        for chunk in rom.as_chunks_mut::<2>().0 {
            chunk.swap(0, 1);
        }
    }

    rom
}

fn deinterleave_rom(rom: Vec<u8>) -> Vec<u8> {
    // Some older ROM images, usually with the .smd file extension, are interleaved.
    // This format consists of 16KB blocks where each block contains 8KB of even bytes followed by
    // 8KB of odd bytes.
    if !rom.len().is_multiple_of(16 * 1024) {
        // Interleaved ROM sizes should always be a multiple of 16KB
        return rom;
    }

    if &rom[0x100..0x104] == b"SEGA" || &rom[0x100..0x104] == b"ESAG" {
        // ROM image already contains valid TMSS text; don't try to deinterleave
        return rom;
    }

    if &rom[0x0080..0x0082] != b"EA" || &rom[0x2080..0x2082] != b"SG" {
        // Deinterleaving would not produce valid TMSS text; don't try to deinterleave
        return rom;
    }

    let mut deinterleaved = vec![0; rom.len()];
    for block_addr in (0..rom.len()).step_by(0x4000) {
        for i in 0..0x2000 {
            deinterleaved[block_addr + 2 * i] = rom[block_addr + 0x2000 + i];
            deinterleaved[block_addr + 2 * i + 1] = rom[block_addr + i];
        }
    }

    deinterleaved
}

fn fix_triple_play_rom(rom: &mut Vec<u8>) {
    // Triple Play expects the third MB of the ROM to be mapped to $300000-$3FFFFF instead
    // of $200000-$2FFFFF; accomplish this by duplicating the data
    if rom.len() < 0x400000 {
        rom.extend(iter::repeat_n(0xFF, 0x400000 - rom.len()));
    }

    let (first, second) = rom.split_at_mut(0x300000);
    second[..0x100000].copy_from_slice(&first[0x200000..0x300000]);
}

fn fix_quackshot_rev_a_rom(rom: &[u8]) -> Vec<u8> {
    // QuackShot (Rev A) is a 512KB ROM with an unusual ROM address mapping:
    //   $000000-$0FFFFF: First 256KB of ROM mirrored 4x
    //   $100000-$1FFFFF: Second 256KB of ROM mirrored 4x
    // Rather than implement custom mapping logic, just remap the ROM while loading it
    let mut remapped_rom = vec![0; 0x200000];
    for i in (0x000000..0x100000).step_by(0x40000) {
        remapped_rom[i..i + 0x40000].copy_from_slice(&rom[..0x40000]);
        remapped_rom[i + 0x100000..i + 0x140000].copy_from_slice(&rom[0x40000..]);
    }

    remapped_rom
}

/// Whether the cartridge has the SVP. One game was sold with it, under two numbers.
fn has_svp(serial_number: &[u8]) -> bool {
    serial_number == b"MK-1229 " || serial_number == b"G-7001  "
}

/// The usual CRC-32, as lists of cartridges have it.
fn crc32(data: &[u8]) -> u32 {
    !data.iter().fold(!0, |crc, &byte| {
        (0..8).fold(crc ^ u32::from(byte), |c, _| (c >> 1) ^ (0xEDB8_8320 & (c & 1).wrapping_neg()))
    })
}

#[cfg(test)]
mod tests;
