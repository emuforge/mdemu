//! SH7604 CPU cache
//!
//! This is a 4-way set-associative cache that uses a pseudo-LRU algorithm for cache replacement.
//!
//! Cache replacement is performed when a cached read misses. The cache is write-through, so writes
//! will only update cache if there is a cache hit.
//!
//! Games that are known to depend on CPU cache emulation (specifically data cache):
//! * WWF Raw (32X) writes to cartridge ROM addresses and expects to be able to read back the written
//!   values from CPU cache. Without cache, it won't correctly populate 32X palette RAM which causes
//!   missing graphics in menus.
//! * Pitfall: The Mayan Adventure (32X) writes to addresses around $00090000 (out-of-bounds in boot
//!   ROM area) and expects to be able to read back the written values from CPU cache. Without cache,
//!   objects/"sprites" that are partially offscreen will not display at all until they are entirely
//!   onscreen.

use crate::decoded::Op;
use md_bits::{GetBit, U16Ext};
use std::array;

const CACHE_RAM_LEN_WORDS: usize = 4 * 1024 / 2;

const WAYS: usize = 4;

// Cache lines are 16 bytes and there are 4 ways in each cache line
// 4096 / 16 / 4 = 64
const CACHE_ENTRIES: usize = 64;

#[derive(Debug, Clone, Default)]
pub struct CacheControlRegister {
    // Specifies which way is accessed when the address array is accessed directly
    pub way: u8,
    pub mode: CacheMode,
    pub disable_data_replacement: bool,
    pub disable_instruction_replacement: bool,
    pub cache_enabled: bool,
}

forge_state::state_struct!(CacheControlRegister {
    way,
    mode,
    disable_data_replacement,
    disable_instruction_replacement,
    cache_enabled
});

impl CacheControlRegister {
    fn read(&self) -> u8 {
        (self.way << 6)
            | ((self.mode as u8) << 3)
            | (u8::from(self.disable_data_replacement) << 2)
            | (u8::from(self.disable_instruction_replacement) << 1)
            | u8::from(self.cache_enabled)
    }

    fn write(&mut self, value: u8) {
        self.way = value >> 6;
        self.mode = CacheMode::from_bit(value.bit(3));
        self.disable_data_replacement = value.bit(2);
        self.disable_instruction_replacement = value.bit(1);
        self.cache_enabled = value.bit(0);
    }
}

/// The tags of a way, as they are in a state.
#[derive(Debug, Clone)]
struct Way {
    // Tag is address bits 10-28
    tags: [u32; CACHE_ENTRIES],
    valid_bits: u64,
}

forge_state::state_struct!(Way { tags, valid_bits });

impl Way {
    fn new() -> Self {
        Self { tags: array::from_fn(|_| 0), valid_bits: 0 }
    }
}

/// Set in the tag of a line that is not valid. The tag itself stays, as it can be read.
const INVALID: u32 = 1 << 31;

/// The tags of the four ways of each entry. They are next to each other, so that all four are
/// compared at once.
#[derive(Debug, Clone)]
struct Tags([[u32; WAYS]; CACHE_ENTRIES]);

impl Tags {
    fn new() -> Self {
        Self([[INVALID; WAYS]; CACHE_ENTRIES])
    }

    /// The way that has this tag. If several do, it is the highest one, and that depends on no
    /// branch.
    ///
    /// Per SH7604 documentation, all 4 ways are checked even in 2-way mode; 2-way mode only
    /// changes replacement behavior
    #[inline(always)]
    fn find(&self, entry_idx: usize, tag: u32) -> Option<usize> {
        let tags = &self.0[entry_idx];
        let found = u32::from(tags[0] == tag)
            | (u32::from(tags[1] == tag) << 1)
            | (u32::from(tags[2] == tag) << 2)
            | (u32::from(tags[3] == tag) << 3);
        if found == 0 { None } else { Some(found.ilog2() as usize) }
    }

    fn purge(&mut self, entry_idx: usize) {
        for tag in &mut self.0[entry_idx] {
            *tag |= INVALID;
        }
    }
}

impl forge_state::Stateful for Tags {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let mut ways: Box<[Way; WAYS]> = Box::new(array::from_fn(|_| Way::new()));
        for (entry, tags) in self.0.iter().enumerate() {
            for (way, &tag) in ways.iter_mut().zip(tags) {
                way.tags[entry] = tag & !INVALID;
                way.valid_bits |= u64::from(tag & INVALID == 0) << entry;
            }
        }
        ways.state(io);
        if io.loading() {
            if ways.iter().any(|way| way.tags.iter().any(|&tag| tag > tag_address(!0))) {
                io.fail("a tag in the cache is too large");
                return;
            }
            for (entry, tags) in self.0.iter_mut().enumerate() {
                for (way, tag) in ways.iter().zip(tags) {
                    let invalid = way.valid_bits & (1 << entry) == 0;
                    *tag = way.tags[entry] | if invalid { INVALID } else { 0 };
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CacheMode {
    #[default]
    FourWay = 0,
    TwoWay = 1,
}

forge_state::state_enum!(CacheMode { FourWay, TwoWay });

impl CacheMode {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::TwoWay } else { Self::FourWay }
    }
}

#[derive(Debug, Clone)]
pub struct CpuCache {
    // Store cache as u16s because the most common fetches are opcodes which are 16-bit
    ram: Box<[u16; CACHE_RAM_LEN_WORDS]>,
    tags: Box<Tags>,
    lru_bits: [u8; CACHE_ENTRIES],
    control: CacheControlRegister,
    /// This and the next are not in a state, and dropped when one is loaded.
    code: CodeLine,
    decoded: Box<Decoded>,
}

impl forge_state::Stateful for CpuCache {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let Self { ram, tags, lru_bits, control, code, decoded } = self;
        if io.loading() {
            *code = CodeLine::NONE;
            decoded.lines.fill(false);
        }
        ram.state(io);
        tags.state(io);
        lru_bits.state(io);
        control.state(io);
    }
}

/// Where the last instruction was found, as the next one is mostly in the same line. That can
/// also be the data array, which always has the same place. What is found with a tag is
/// dropped when the line could be no longer there: when any line is filled or purged, and when
/// the control register or the address array is written. It is also dropped when something is
/// written into it, and when another way of its entry is used.
#[derive(Debug, Clone)]
struct CodeLine {
    /// The highest 28 bits of its address.
    line: u32,
    /// Where its first word is in `ram`.
    start: usize,
    /// Where its tag is, or [`Self::NO_TAG`]. The way is the one that was used last of this
    /// entry's, so that using it again changes nothing.
    tag: (usize, usize),
}

impl CodeLine {
    /// No address has these 28 bits.
    const NONE: Self = Self { line: !0, start: 0, tag: Self::NO_TAG };
    const NO_TAG: (usize, usize) = (WAYS, CACHE_ENTRIES);
}

/// Instructions that were decoded, next to `ram`. Not in a state.
#[derive(Debug, Clone)]
struct Decoded {
    ops: [Op; CACHE_RAM_LEN_WORDS],
    /// Which lines have all of their words decoded as they are now.
    lines: [bool; CACHE_RAM_LEN_WORDS / 8],
}

impl Decoded {
    fn new() -> Box<Self> {
        Box::new(Self {
            ops: [Op::NOP; CACHE_RAM_LEN_WORDS],
            lines: [false; CACHE_RAM_LEN_WORDS / 8],
        })
    }
}

impl CpuCache {
    pub fn new() -> Self {
        Self {
            ram: Box::new([0; CACHE_RAM_LEN_WORDS]),
            tags: Box::new(Tags::new()),
            lru_bits: array::from_fn(|_| 0),
            control: CacheControlRegister::default(),
            code: CodeLine::NONE,
            decoded: Decoded::new(),
        }
    }

    pub fn is_sane(&self) -> bool {
        usize::from(self.control.way) < WAYS && self.lru_bits.iter().all(|&bits| bits < 0x40)
    }

    /// What says which way of each entry was used last.
    pub fn order(&self) -> &[u8] {
        &self.lru_bits
    }

    #[inline(always)]
    pub fn read_u8(&mut self, address: u32) -> Option<u8> {
        self.cache_read(address, move |cache, way_idx, entry_idx| {
            let address = cache_ram_addr(way_idx, entry_idx) | ((address as usize) & 0xF);
            cache.ram[address >> 1].to_be_bytes()[address & 1]
        })
    }

    /// Reads an instruction as [`Self::read_u16`] does, if it is in the same line as the last one.
    /// For any address.
    #[inline(always)]
    pub fn read_same_line(&mut self, address: u32) -> Option<u16> {
        if self.code.line != address >> 4 {
            return None;
        }
        Some(
            self.ram[(self.code.start + ((address as usize >> 1) & 7)) & (CACHE_RAM_LEN_WORDS - 1)],
        )
    }

    /// A word of `ram` was written.
    #[inline(always)]
    fn written(&mut self, word: usize) {
        self.decoded.lines[(word >> 3) & (CACHE_RAM_LEN_WORDS / 8 - 1)] = false;
        if self.code.start == word & !7 {
            self.code.line = !0;
        }
    }

    /// The address of the line that the last instruction was in, and its words, if reading them
    /// changes nothing.
    #[inline(always)]
    pub fn code_line(&self) -> Option<(u32, &[u16; 8])> {
        let CodeLine { line, start, .. } = self.code;
        if line == CodeLine::NONE.line {
            return None;
        }
        Some((line << 4, self.ram[start..].first_chunk()?))
    }

    /// Whether this is in the same line as the last instruction, for any address.
    #[inline(always)]
    pub fn is_code_line(&self, address: u32) -> bool {
        self.code.line == address >> 4
    }

    /// Whether the line of the last instruction has to be found again.
    #[inline(always)]
    pub fn code_is_gone(&self) -> bool {
        self.code.line == CodeLine::NONE.line
    }

    /// Where the line of the last instruction starts in `ram`.
    #[inline(always)]
    pub fn code_start(&self) -> usize {
        self.code.start
    }

    /// The decoded instruction at this address, in the line that starts at `start`.
    #[inline(always)]
    pub fn op(&self, start: usize, address: u32) -> Op {
        self.decoded.ops[(start + ((address as usize >> 1) & 7)) & (CACHE_RAM_LEN_WORDS - 1)]
    }

    /// Finds the line of an instruction as [`Self::read_u16`] does, or the data array does, and
    /// remembers it. Its instructions are decoded. Gives where it starts in `ram`.
    #[inline(always)]
    pub fn find_code(&mut self, address: u32) -> Option<usize> {
        let (start, tag) = match address >> 29 {
            0 => {
                let tag = self.cache_read(address, |_, way_idx, entry_idx| (way_idx, entry_idx))?;
                (cache_ram_addr(tag.0, tag.1) >> 1, tag)
            }
            6 => ((address as usize >> 1) & (CACHE_RAM_LEN_WORDS - 1) & !7, CodeLine::NO_TAG),
            _ => return None,
        };
        self.code = CodeLine { line: address >> 4, start, tag };
        if !self.decoded.lines[(start >> 3) & (CACHE_RAM_LEN_WORDS / 8 - 1)] {
            self.decode_line(start);
        }
        Some(start)
    }

    #[inline(never)]
    fn decode_line(&mut self, start: usize) {
        let words = &self.ram[start..][..8];
        let mut ops = array::from_fn(|i| Op::decode(words[i]));
        Op::combine(&mut ops);
        self.decoded.ops[start..][..8].copy_from_slice(&ops);
        self.decoded.lines[start >> 3] = true;
    }

    /// Reads an instruction from a line that is found as [`Self::find_code`] does.
    pub fn read_code(&mut self, address: u32) -> Option<u16> {
        let start = self.find_code(address)?;
        Some(self.ram[(start + ((address as usize >> 1) & 7)) & (CACHE_RAM_LEN_WORDS - 1)])
    }

    #[inline(always)]
    pub fn read_u16(&mut self, address: u32) -> Option<u16> {
        self.cache_read(address, move |cache, way_idx, entry_idx| {
            let address = cache_ram_addr(way_idx, entry_idx) | ((address as usize) & 0xE);
            cache.ram[address >> 1]
        })
    }

    #[inline(always)]
    pub fn read_u32(&mut self, address: u32) -> Option<u32> {
        self.cache_read(address, move |cache, way_idx, entry_idx| {
            let address = (cache_ram_addr(way_idx, entry_idx) | ((address as usize) & 0xC)) >> 1;
            let high_word = cache.ram[address];
            let low_word = cache.ram[address + 1];
            (u32::from(high_word) << 16) | u32::from(low_word)
        })
    }

    #[inline(always)]
    fn cache_read<T>(
        &mut self,
        address: u32,
        read_fn: impl FnOnce(&Self, usize, usize) -> T,
    ) -> Option<T> {
        if !self.control.cache_enabled {
            return None;
        }

        let entry_idx = cache_entry_index(address);
        let tag = tag_address(address);

        let way_idx = self.tags.find(entry_idx, tag)?;
        self.update_lru_bits(way_idx, entry_idx);
        Some(read_fn(self, way_idx, entry_idx))
    }

    #[inline]
    pub fn should_replace_instruction(&self) -> bool {
        self.control.cache_enabled && !self.control.disable_instruction_replacement
    }

    #[inline]
    pub fn should_replace_data(&self) -> bool {
        self.control.cache_enabled && !self.control.disable_data_replacement
    }

    pub fn replace(&mut self, address: u32, cache_line: [u16; 8]) -> u32 {
        self.code = CodeLine::NONE;
        let entry_idx = cache_entry_index(address);

        let lru_bits = self.lru_bits[entry_idx];
        let way_idx = match self.control.mode {
            CacheMode::FourWay => {
                usize::from(lru_bits & 0b100110 == 0b000110)
                    | (usize::from(lru_bits & 0b010101 == 0b000001) << 1)
                    | (3 * usize::from(lru_bits & 0b001011 == 0))
            }
            CacheMode::TwoWay => {
                if lru_bits.bit(0) {
                    2
                } else {
                    3
                }
            }
        };

        self.tags.0[entry_idx][way_idx] = tag_address(address);
        self.update_lru_bits(way_idx, entry_idx);

        let ram_addr = cache_ram_addr(way_idx, entry_idx) >> 1;
        self.ram[ram_addr..ram_addr + 8].copy_from_slice(&cache_line);
        self.decoded.lines[ram_addr >> 3] = false;

        let cache_line_addr = ((address >> 1) & 7 & !1) as usize;
        let high: u32 = cache_line[cache_line_addr].into();
        let low: u32 = cache_line[cache_line_addr + 1].into();
        low | (high << 16)
    }

    #[inline(always)]
    fn update_lru_bits(&mut self, way_idx: usize, entry_idx: usize) {
        if self.code.tag.1 == entry_idx && self.code.tag.0 != way_idx {
            self.code.line = !0;
        }

        let (and_mask, or_mask) = way_used(way_idx);
        self.lru_bits[entry_idx] &= and_mask;
        self.lru_bits[entry_idx] |= or_mask;
    }

    pub fn write_through_u8(&mut self, address: u32, value: u8) {
        self.cache_write_through(address, move |cache, way_idx, entry_idx| {
            let address = cache_ram_addr(way_idx, entry_idx) | ((address as usize) & 0xF);
            if !address.bit(0) {
                cache.ram[address >> 1].set_msb(value);
            } else {
                cache.ram[address >> 1].set_lsb(value);
            }
        });
    }

    pub fn write_through_u16(&mut self, address: u32, value: u16) {
        self.cache_write_through(address, move |cache, way_idx, entry_idx| {
            let address = cache_ram_addr(way_idx, entry_idx) | ((address as usize) & 0xE);
            cache.ram[address >> 1] = value;
        });
    }

    pub fn write_through_u32(&mut self, address: u32, value: u32) {
        self.cache_write_through(address, move |cache, way_idx, entry_idx| {
            let address = (cache_ram_addr(way_idx, entry_idx) | ((address as usize) & 0xC)) >> 1;
            cache.ram[address] = (value >> 16) as u16;
            cache.ram[address + 1] = value as u16;
        });
    }

    fn cache_write_through(&mut self, address: u32, set_fn: impl FnOnce(&mut Self, usize, usize)) {
        if !self.control.cache_enabled {
            return;
        }

        let entry_idx = cache_entry_index(address);
        let tag = tag_address(address);

        if let Some(way_idx) = self.tags.find(entry_idx, tag) {
            self.update_lru_bits(way_idx, entry_idx);
            self.written(cache_ram_addr(way_idx, entry_idx) >> 1);
            set_fn(self, way_idx, entry_idx);
        }
    }

    // $FFFFFE92: CCR (Cache control register)
    pub fn read_control(&self) -> u8 {
        self.control.read()
    }

    // $FFFFFE92: CCR (Cache control register)
    pub fn write_control(&mut self, value: u8) {
        self.code = CodeLine::NONE;
        self.control.write(value);

        if value.bit(4) {
            self.purge_all();
        }
    }

    pub fn purge_all(&mut self) {
        self.code = CodeLine::NONE;
        for entry_idx in 0..CACHE_ENTRIES {
            self.tags.purge(entry_idx);
        }

        self.lru_bits.fill(0);
    }

    // A29-31 = 010
    pub fn associative_purge(&mut self, address: u32) {
        self.code = CodeLine::NONE;
        // Invalidates a single cache line
        let idx = cache_entry_index(address);
        self.tags.purge(idx);

        // TODO should associative purge clear the LRU bits?
        self.lru_bits[idx] = 0;
    }

    // A29-31 = 011
    pub fn read_address_array(&self, address: u32) -> u32 {
        let entry_idx = cache_entry_index(address);
        let way_idx = self.control.way as usize;

        let tag = self.tags.0[entry_idx][way_idx];

        (u32::from(tag & INVALID == 0) << 1)
            | (u32::from(self.lru_bits[entry_idx]) << 3)
            | ((tag & !INVALID) << 10)
    }

    // A29-31 = 011
    pub fn write_address_array(&mut self, address: u32, value: u32) {
        self.code = CodeLine::NONE;
        let entry_idx = cache_entry_index(address);
        let way_idx = self.control.way as usize;
        let tag = tag_address(address);
        let valid = address.bit(1);
        let lru_bits = ((value >> 3) & 0x3F) as u8;

        self.tags.0[entry_idx][way_idx] = tag | if valid { 0 } else { INVALID };
        self.lru_bits[entry_idx] = lru_bits;
    }

    // A29-31 = 110
    pub fn read_data_array_u8(&self, address: u32) -> u8 {
        let word = self.ram[((address >> 1) as usize) & (CACHE_RAM_LEN_WORDS - 1)];
        word.to_be_bytes()[(address & 1) as usize]
    }

    // A29-31 = 110
    pub fn read_data_array_u16(&self, address: u32) -> u16 {
        self.ram[((address >> 1) as usize) & (CACHE_RAM_LEN_WORDS - 1)]
    }

    // A29-31 = 110
    pub fn read_data_array_u32(&self, address: u32) -> u32 {
        let address = ((address >> 1) as usize) & (CACHE_RAM_LEN_WORDS - 1) & !1;
        let high_word = self.ram[address];
        let low_word = self.ram[address + 1];
        (u32::from(high_word) << 16) | u32::from(low_word)
    }

    // A29-31 = 110
    pub fn write_data_array_u8(&mut self, address: u32, value: u8) {
        let word_addr = ((address >> 1) as usize) & (CACHE_RAM_LEN_WORDS - 1);
        self.written(word_addr);
        if !address.bit(0) {
            self.ram[word_addr].set_msb(value);
        } else {
            self.ram[word_addr].set_lsb(value);
        }
    }

    // A29-31 = 110
    pub fn write_data_array_u16(&mut self, address: u32, value: u16) {
        let word_addr = ((address >> 1) as usize) & (CACHE_RAM_LEN_WORDS - 1);
        self.written(word_addr);
        self.ram[word_addr] = value;
    }

    // A29-31 = 110
    pub fn write_data_array_u32(&mut self, address: u32, value: u32) {
        let address = ((address >> 1) as usize) & (CACHE_RAM_LEN_WORDS - 1) & !1;
        self.written(address);
        self.ram[address] = (value >> 16) as u16;
        self.ram[address + 1] = value as u16;
    }
}

/// What using a way does to `lru_bits`: a mask, and what is set after it.
#[inline(always)]
fn way_used(way_idx: usize) -> (u8, u8) {
    // Bit 5: 0 -> 1
    // Bit 4: 0 -> 2
    // Bit 3: 0 -> 3
    // Bit 2: 1 -> 2
    // Bit 1: 1 -> 3
    // Bit 0: 2 -> 3
    match way_idx {
        // Clear bits 5-3
        0 => (!0b111000, 0b000000),
        // Clear bits 2-1 and set bit 5
        1 => (!0b000110, 0b100000),
        // Clear bit 0 and set bits 4 and 2
        2 => (!0b000001, 0b010100),
        // Set bits 3, 1, and 0
        3 => (!0b000000, 0b001011),
        _ => panic!("Invalid way index, should be 0-3: {way_idx}"),
    }
}

#[inline(always)]
fn cache_ram_addr(way_idx: usize, entry_idx: usize) -> usize {
    (way_idx << 10) | (entry_idx << 4)
}

#[inline(always)]
fn cache_entry_index(address: u32) -> usize {
    // Cache is indexed using address bits 4-9
    ((address as usize) >> 4) & 0x3F
}

#[inline(always)]
fn tag_address(address: u32) -> u32 {
    // Cache entries are tagged using address bits 10-28
    (address & 0x1FFFFFFF) >> 10
}

#[cfg(test)]
impl CpuCache {
    pub fn forget_code(&mut self) {
        self.code = CodeLine::NONE;
    }

    pub fn damage(&mut self) {
        self.control.way = 4;
    }
}
