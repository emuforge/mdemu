//! Tests of the BIOS's calls that unpack tiles ($2F0, and $2EC to the VDP) and maps of them ($330),
//! and of $2A0, which clears what was drawn. What they unpack is made here, and so is what has to
//! come out.

use super::{MORE, Programs};
use crate::{MegaDrive, Pad, Settings};

const TILES: u16 = 0x2F0;
const TILES_TO_VDP: u16 = 0x2EC;
const MAP: u16 = 0x330;
const CLEAR: u16 = 0x2A0;

/// What is in memory where nothing was written.
const UNUSED: u16 = 0x5A5A;

/// A console whose program makes the calls that a test asks for (`boot/more.s`).
struct Console(MegaDrive);

/// What a call wrote, and how many bytes of the stack it used, without where it goes back to.
struct Unpacked {
    words: Vec<u16>,
    stack: usize,
}

impl Console {
    // All of these are in word RAM: what is asked for, the packed data, and where it is unpacked to
    const ASKED: u32 = 0x20_0000;
    const FROM: u32 = 0x20_1000;
    const TO: u32 = 0x22_0000;
    /// How much of it is looked at, which is more than any call here writes.
    const LEN: u32 = 0x1_1000;

    fn new() -> Self {
        Self::with(&Settings::default())
    }

    fn with_ram_cartridge() -> Self {
        Self::with(&Settings { ram_cartridge: true, ..Settings::default() })
    }

    fn with(settings: &Settings) -> Self {
        let mut program = MORE.to_vec();
        // BRA.W over the word that this changes
        assert_eq!(program[..6], [0x60, 0, 0, 4, 0, 0]);
        program[5] = 1;
        let disc = Box::new(Programs(program.leak(), 3));
        let mut console = MegaDrive::load_disc(disc, None, settings).unwrap();
        for _ in 0..300 {
            console.run_frame([Pad::default(); 2]);
        }
        Self(console)
    }

    fn write(&mut self, from: u32, words: impl IntoIterator<Item = u16>) {
        let cd = self.0.bus_for_tests().mega_cd.as_mut().unwrap();
        for (at, word) in (from..).step_by(2).zip(words) {
            cd.bus.word_ram.main_cpu_write_word(at, word);
        }
    }

    fn read(&mut self, address: u32) -> u16 {
        let cd = self.0.bus_for_tests().mega_cd.as_mut().unwrap();
        cd.bus.word_ram.main_cpu_read_word(address)
    }

    /// Sets the VDP's address in VRAM, to write or to read.
    fn vram_at(&mut self, address: u16, write: bool) {
        let vdp = &mut self.0.bus_for_tests().vdp;
        vdp.write_control(u16::from(write) << 14 | address & 0x3FFF);
        vdp.write_control(address >> 14);
    }

    fn write_vram(&mut self, address: u16, words: impl IntoIterator<Item = u16>) {
        self.vram_at(address, true);
        words.into_iter().for_each(|word| self.0.bus_for_tests().vdp.write_data(word));
        // The VDP writes them
        self.0.run_frame([Pad::default(); 2]);
    }

    fn read_vram(&mut self, address: u16, count: usize) -> Vec<u16> {
        self.vram_at(address, false);
        (0..count).map(|_| self.0.bus_for_tests().vdp.read_data()).collect()
    }

    /// Calls this place. All registers have to stay, and nothing may be written before A2. After
    /// the data, there are only zeros.
    fn unpack(&mut self, place: u16, d0: u16, data: &[u8]) -> Unpacked {
        self.call(place, d0, data, |_| {})
    }

    /// The same, but `leaves` changes the registers that the place changes, D0 to A7.
    fn call(
        &mut self,
        place: u16,
        d0: u16,
        data: &[u8],
        leaves: impl Fn(&mut [u32; 16]),
    ) -> Unpacked {
        self.call_with(place, data, |r| r[0] = 0x8192_0000 | u32::from(d0), |r, _| leaves(r))
    }

    /// Calls `place` after letting `setup` adjust initial registers D0 to A5.
    fn call_with(
        &mut self,
        place: u16,
        data: &[u8],
        setup: impl Fn(&mut [u32; 16]),
        leaves: impl Fn(&mut [u32; 16], &[u32; 16]),
    ) -> Unpacked {
        let words = |long: u32| [(long >> 16) as u16, long as u16];
        self.write(Self::FROM, [0; 0x5000]);
        let pair = |bytes: &[u8]| u16::from_be_bytes([bytes[0], *bytes.get(1).unwrap_or(&0)]);
        self.write(Self::FROM, data.chunks(2).map(pair));
        self.write(Self::TO - 0x100, vec![UNUSED; (0x100 + Self::LEN as usize) / 2]);
        let mut registers: [u32; 16] =
            std::array::from_fn(|n| 0x8192_A3B4 + 0x0101_0101 * n as u32);
        registers[8 + 1] = Self::FROM;
        registers[8 + 2] = Self::TO;
        setup(&mut registers);
        self.write(Self::ASKED + 0x10, registers[..14].iter().copied().flat_map(words));
        self.write(Self::ASKED, [place]);
        for _ in 0..1000 {
            self.0.run_frame([Pad::default(); 2]);
            if self.read(Self::ASKED) == 0 {
                break;
            }
        }
        assert_eq!(self.read(Self::ASKED), 0, "${place:X} did not come back");

        registers[8 + 6] = u32::from(place);
        registers[8 + 7] = 0xFF_7400;
        let actual: [u32; 16] = std::array::from_fn(|n| {
            let at = Self::ASKED + 0x50 + 4 * n as u32;
            u32::from(self.read(at)) << 16 | u32::from(self.read(at + 2))
        });
        leaves(&mut registers, &actual);
        for (n, register) in registers.into_iter().enumerate() {
            assert_eq!(actual[n], register, "register {n}");
        }
        assert!((1..=0x80).all(|n| self.read(Self::TO - 2 * n) == UNUSED));
        let all = (0..Self::LEN).step_by(2);
        let mut words: Vec<u16> = all.map(|at| self.read(Self::TO + at)).collect();
        let used = words.iter().rposition(|&word| word != UNUSED).map_or(0, |last| last + 1);
        words.truncate(used);
        let stack = &self.0.ram()[0x7000 / 2..0x7400 / 2];
        let unused = stack.iter().take_while(|&&word| word == 0xAAAA).count();
        assert!(unused > 0);
        Unpacked { words, stack: 0x400 - 2 * unused - 4 }
    }
}

/// Bits, from the highest one of each byte on.
#[derive(Default)]
struct Bits(Vec<bool>);

impl Bits {
    fn put(&mut self, value: usize, count: usize) {
        self.0.extend((0..count).rev().map(|bit| value >> bit & 1 != 0));
    }

    fn bytes(&self) -> Vec<u8> {
        let byte =
            |bits: &[bool]| bits.iter().rev().fold(0, |byte, &bit| byte >> 1 | u8::from(bit) << 7);
        self.0.chunks(8).map(byte).collect()
    }
}

/// An entry of a packed map. The numbers without a name are how many words it has.
enum Entry {
    Incremental(usize),
    Literal(usize),
    /// What is added after each word, and the first one.
    Inline(usize, i16, u16),
    Each(Vec<u16>),
}

/// Packs a map. `head` is as in its first bytes. Also what comes out, without a starting tile.
fn pack_map(head: (usize, usize, u16, u16), entries: &[Entry]) -> (Vec<u8>, Vec<u16>) {
    let (width, mask, mut next, literal) = head;
    let (mut bits, mut words) = (Bits::default(), vec![]);
    let put_tile = |bits: &mut Bits, tile: u16| {
        let tile = usize::from(tile);
        for flag in [4, 3, 2, 1, 0] {
            if mask & 1 << flag != 0 {
                bits.put(tile >> (11 + flag), 1);
            } else {
                assert_eq!(tile & 0x800 << flag, 0);
            }
        }
        bits.put(tile, width);
    };
    for entry in entries {
        let kind = match entry {
            Entry::Incremental(_) => (0b00, 2),
            Entry::Literal(_) => (0b01, 2),
            Entry::Inline(_, 0, _) => (0b100, 3),
            Entry::Inline(_, 1, _) => (0b101, 3),
            Entry::Inline(..) => (0b110, 3),
            Entry::Each(_) => (0b111, 3),
        };
        bits.put(kind.0, kind.1);
        match entry {
            Entry::Incremental(count) => {
                bits.put(count - 1, 4);
                words.extend((0..*count as u16).map(|n| next + n));
                next += *count as u16;
            }
            Entry::Literal(count) => {
                bits.put(count - 1, 4);
                words.extend(vec![literal; *count]);
            }
            Entry::Inline(count, step, tile) => {
                bits.put(count - 1, 4);
                put_tile(&mut bits, *tile);
                words.extend((0..*count as i16).map(|n| tile.wrapping_add_signed(n * step)));
            }
            Entry::Each(tiles) => {
                bits.put(tiles.len() - 1, 4);
                tiles.iter().for_each(|&tile| put_tile(&mut bits, tile));
                words.extend(tiles);
            }
        }
    }
    bits.put(0b111_1111, 7);
    let mut data = vec![head.0 as u8, head.1 as u8];
    data.extend([head.2.to_be_bytes(), head.3.to_be_bytes()].concat());
    data.extend(bits.bytes());
    // What is after the end does not count
    data.extend([0x9C; 8]);
    (data, words)
}

#[test]
fn maps_have_each_kind_of_entry_each_flag_and_a_starting_tile() {
    let mut console = Console::new();
    // All flags that the mask has, and half of them
    for (width, mask) in [(11, 0x1F), (9, 0x00), (3, 0x13), (10, 0x0C), (1, 0x01), (8, 0x12)] {
        let number = |n: u16| n & ((1 << width) - 1);
        let flags = (mask as u16) << 11;
        let mut each: Vec<u16> = (0..5).map(|flag| number(0x2A5) | flags & 0x800 << flag).collect();
        each.extend([number(0x55A) | flags, number(0x7FF), flags, 0]);
        let fifteen = (0..15).map(|n| number(0x123 * n) | flags & n << 11);
        let entries = [
            Entry::Incremental(3),
            Entry::Inline(1, 0, number(0x3C3) | flags & 0x5000),
            Entry::Literal(16),
            Entry::Inline(16, 1, number(0x111) | flags & 0xA800),
            Entry::Incremental(16),
            Entry::Each(each),
            Entry::Inline(5, -1, number(0x305) | flags),
            Entry::Inline(16, 0, number(0x6F6) | flags & 0x9000),
            Entry::Literal(1),
            // One less would be the end
            Entry::Each(fifteen.collect()),
            Entry::Incremental(1),
            Entry::Each(vec![number(0x777) | flags]),
            Entry::Inline(2, -1, 0),
        ];
        let (data, words) = pack_map((width, mask, 0x41FE, 0x9234), &entries);
        for start in [0, 0x1000, 0xE5F7] {
            let unpacked = console.unpack(MAP, start, &data);
            let expected: Vec<u16> = words.iter().map(|word| word.wrapping_add(start)).collect();
            assert!(unpacked.words == expected, "{width} {mask:X} {start:X}");
            assert_eq!(unpacked.stack, 56);
        }
    }
    // Nothing at all
    assert!(console.unpack(MAP, 1, &pack_map((7, 0x1F, 1, 2), &[]).0).words.is_empty());
}

#[test]
fn a_map_without_an_end_stops_after_64_kb() {
    let mut console = Console::new();
    // Zeros are the incremental word, once
    let unpacked = console.unpack(MAP, 0x10, &[11, 0, 0x12, 0x34]);
    let expected = (0..0x8000).map(|n: u16| n.wrapping_add(0x1244));
    assert!(unpacked.words.iter().copied().eq(expected));
}

/// A code, how many bits it has, and how many dots of which colour it is for.
type Code = (usize, usize, usize, u8);

/// The first word and the codes of packed tiles.
fn pack_codes(first: u16, codes: &[Code]) -> Vec<u8> {
    let mut data = first.to_be_bytes().to_vec();
    let mut colour = None;
    for &(code, bits, dots, of) in codes {
        if colour != Some(of) {
            data.push(0x80 | of);
            colour = Some(of);
        }
        data.extend([((dots - 1) << 4 | bits) as u8, code as u8]);
    }
    data.push(0xFF);
    data
}

/// The dots of tiles as words.
fn rows(dots: &[u8]) -> Vec<u16> {
    dots.chunks(4).map(|of| of.iter().fold(0, |word, &dot| word << 4 | u16::from(dot))).collect()
}

/// Packs tiles with the longest runs that there are, also over the ends of rows. Those without a
/// code are written out.
fn pack_tiles(xor: bool, codes: &[Code], dots: &[u8]) -> Vec<u8> {
    let difference = |n: usize| dots[n] ^ if xor && n >= 8 { dots[n - 8] } else { 0 };
    let packed: Vec<u8> = (0..dots.len()).map(difference).collect();
    let (mut bits, mut at) = (Bits::default(), 0);
    while at < packed.len() {
        let colour = packed[at];
        let run = packed[at..].iter().take(8).take_while(|&&dot| dot == colour).count();
        match codes.iter().find(|code| (code.2, code.3) == (run, colour)) {
            Some(&(code, count, ..)) => bits.put(code, count),
            None => bits.put(0b111111 << 7 | (run - 1) << 4 | usize::from(colour), 13),
        }
        at += run;
    }
    let mut data = pack_codes((dots.len() / 64) as u16 | u16::from(xor) << 15, codes);
    data.extend(bits.bytes());
    data.extend([0x9C; 8]);
    data
}

/// Codes with 1 to 8 bits. No other one could be added.
const CODES: [Code; 12] = [
    (0b0, 1, 8, 0),
    (0b100, 3, 1, 0),
    (0b110, 3, 1, 5),
    (0b1010, 4, 2, 5),
    (0b1110, 4, 8, 5),
    (0b10110, 5, 3, 10),
    (0b11110, 5, 1, 10),
    (0b101110, 6, 4, 15),
    (0b111110, 6, 1, 15),
    (0b1011110, 7, 7, 1),
    (0b10111110, 8, 5, 8),
    (0b10111111, 8, 6, 8),
];

/// Tiles whose dots are in runs of 1 to 20, so that there are some of each code, others, and some
/// that go on in the next row and tile. The numbers look random and are always the same.
fn some_tiles(count: usize) -> Vec<u8> {
    let mut seed = 1_u32;
    let mut next = |below: u32| {
        seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        (seed >> 16) % below
    };
    let mut dots = vec![];
    while dots.len() < 64 * count {
        let run = if next(8) == 0 { 1 + next(20) } else { 1 + next(8) };
        let colour = if next(4) == 0 { next(16) } else { [0, 5, 10, 15, 1, 8][next(6) as usize] };
        dots.extend(vec![colour as u8; run as usize]);
    }
    dots.truncate(64 * count);
    dots
}

#[test]
fn tiles_have_codes_of_all_lengths_others_written_out_and_rows_as_differences() {
    let mut console = Console::new();
    for xor in [false, true] {
        for count in [1, 40] {
            let dots = some_tiles(count);
            // Each code is for something that is there
            let data = pack_tiles(xor, &CODES, &dots);
            let unpacked = console.unpack(TILES, 0x1234, &data);
            assert!(unpacked.words == rows(&dots), "{xor} {count}");
            // A node for each code, as none could be added
            assert_eq!(unpacked.stack, 64 + 2 * CODES.len());

            // No codes: everything is written out
            let unpacked = console.unpack(TILES, 0, &pack_tiles(xor, &[], &dots));
            assert!(unpacked.words == rows(&dots), "{xor} {count}");
            assert_eq!(unpacked.stack, 64 + 2 * 6);
        }
    }
    let runs = |code: &Code| {
        let dots = some_tiles(40);
        let run = |at: usize| dots[at..].iter().take_while(|&&dot| dot == code.3).count();
        (1..dots.len()).any(|at| dots[at - 1] != code.3 && run(at) == code.2)
    };
    assert!(CODES.iter().all(runs));
    // No tiles
    assert!(console.unpack(TILES, 0, &pack_tiles(false, &CODES, &[])).words.is_empty());
}

#[test]
fn tiles_go_to_the_vdp_where_the_game_set_its_address() {
    let mut console = Console::new();
    const AT: u16 = 0xD000;
    for (xor, count) in [(false, 40), (true, 40), (true, 1), (false, 0)] {
        let dots = some_tiles(count);
        let words = rows(&dots);
        let data = pack_tiles(xor, &CODES, &dots);
        let to_memory = console.unpack(TILES, 0x1234, &data);
        assert!(to_memory.words == words, "{xor} {count}");
        console.write_vram(AT - 2, vec![UNUSED; words.len() + 2]);
        // As Dark Wizard does before each call. That A2 is not where they go is checked below
        console.vram_at(AT, true);
        let unpacked = console.unpack(TILES_TO_VDP, 0x1234, &data);
        assert!(unpacked.words.is_empty(), "{xor} {count}");
        assert_eq!(unpacked.stack, to_memory.stack);
        console.0.run_frame([Pad::default(); 2]);
        let vram = console.read_vram(AT - 2, words.len() + 2);
        assert!(vram[1..=words.len()] == words, "{xor} {count}");
        assert_eq!([vram[0], vram[words.len() + 1]], [UNUSED; 2], "{xor} {count}");
    }
}

#[test]
fn runs_go_on_in_the_next_row_and_the_first_row_is_as_it_is() {
    let mut console = Console::new();
    // Runs of 5, 8, 8, 8, 8, 8, 8 and 8 dots, and the last one is longer than the tile
    for (xor, rows) in [
        (0, [0x1111_1222, 0x2222_2333, 0x3333_3444, 0x4444_4555]),
        (0x8000, [0x1111_1222, 0x3333_3111, 0x0000_0555, 0x4444_4000]),
    ] {
        let mut bits = Bits::default();
        for (dots, colour) in (1..=8).map(|colour| (if colour == 1 { 5 } else { 8 }, colour)) {
            bits.put(0b111111 << 7 | (dots - 1) << 4 | colour, 13);
        }
        bits.put(0b111111 << 7 | 7 << 4 | 9, 13);
        let data = [pack_codes(1 | xor, &[]), bits.bytes()].concat();
        let unpacked = console.unpack(TILES, 0, &data).words;
        assert_eq!(unpacked.len(), 16);
        let first: Vec<u32> =
            unpacked[..8].chunks(2).map(|of| u32::from(of[0]) << 16 | u32::from(of[1])).collect();
        assert_eq!(first, rows);
    }
}

/// One code for each colour and number of dots, with 8 bits and 7, when `first` is 4.
fn many_codes(first: usize, count: usize) -> Vec<Code> {
    let code = |n: usize| if n < first { (n, 8) } else { (first / 2 + n - first, 7) };
    (0..count).map(|n| (code(n).0, code(n).1, 1 + n % 8, (n / 8 % 16) as u8)).collect()
}

#[test]
fn there_is_room_for_a_code_for_each_run() {
    let mut console = Console::new();
    let codes = many_codes(4, 128);
    assert_eq!(codes[127].0, 0b1111101);
    let dots = some_tiles(10);
    let unpacked = console.unpack(TILES, 0, &pack_tiles(false, &codes, &dots));
    assert!(unpacked.words == rows(&dots));
    // Nothing is written out, which would use 8 bytes more
    assert_eq!(unpacked.stack, 64 + 2 * 128 - 8);
}

#[test]
fn unused_bits_above_a_code_do_not_count() {
    let mut console = Console::new();
    let dots = some_tiles(4);
    let mut data = pack_tiles(false, &CODES, &dots);
    // The second byte of the first pair
    assert_eq!(data[2..5], [0x80, 0x71, 0]);
    data[4] = 0xFE;
    assert!(console.unpack(TILES, 0, &data).words == rows(&dots));
}

#[test]
fn bad_tiles_write_nothing_or_as_much_as_they_say_and_end() {
    let mut console = Console::new();
    let mut nothing = |codes: &[Code]| {
        let data = [pack_codes(1, codes), vec![0; 40]].concat();
        let unpacked = console.unpack(TILES, 0, &data);
        assert!(unpacked.stack <= 64 + 2 * 128);
        unpacked.words.is_empty()
    };
    // Codes without bits and with 9, too many nodes, and a list that does not end soon
    assert!(nothing(&[(0, 0, 1, 1)]) && nothing(&[(0, 9, 1, 1)]));
    assert!(nothing(&many_codes(252, 252)));
    assert!(nothing(&[(0, 1, 1, 1); 600]));
    assert!(!nothing(&[(0, 1, 1, 1); 500]));
    let colours = |count| [vec![0, 1], vec![0x81; count], vec![0x01, 0, 0xFF]].concat();
    assert_eq!(console.unpack(TILES, 0, &colours(600)).words, []);
    assert_eq!(console.unpack(TILES, 0, &colours(500)).words, [0x1111; 16]);

    // Codes that are the start of others, also of 111111, and that are there twice
    let mut codes = CODES;
    codes.reverse();
    let wrong = [(0b10, 2, 1, 1), (0b1011111, 7, 2, 2), (0b1111, 4, 3, 3), (0b11111111, 8, 3, 3)];
    for codes in [[&codes[..], &wrong].concat(), [&wrong, &codes[..], &codes].concat()] {
        for byte in [0x00, 0x55, 0x9C, 0xB7, 0xFF] {
            let data = [pack_codes(3, &codes), vec![byte; 600]].concat();
            let unpacked = console.unpack(TILES, 0, &data);
            assert!(unpacked.words.len() <= 3 * 16, "{byte:X}");
            assert!(unpacked.stack <= 64 + 2 * 128);
        }
    }
}

#[test]
fn the_planes_the_window_and_the_sprites_are_cleared_where_the_registers_say() {
    let mut console = Console::new();
    console.write_vram(0, vec![UNUSED; 0x8000]);
    {
        let vdp = &mut console.0.bus_for_tests().vdp;
        vdp.write_control(0x4000);
        vdp.write_control(0x0010);
        for _ in 0..40 {
            vdp.write_data(0x0321);
        }
    }
    for _ in 0..20 {
        console.0.run_frame([Pad::default(); 2]);
    }
    console.call_with(
        CLEAR,
        &[],
        |_| {},
        |expected, actual| {
            expected[0] = 0x4000_0080;
            expected[1] = 0x0000_FFFF;
            expected[2] = 0;
            expected[3] = actual[3];
            expected[8 + 6] = 0x00C0_0004;
            assert_eq!(actual[3] >> 16, 0x94FF);
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    let vram = console.read_vram(0, 0x8000);
    assert!(vram.iter().all(|&word| word == 0), "all 64 KB of VRAM should be cleared by $2A0");
    let vdp = &mut console.0.bus_for_tests().vdp;
    vdp.write_control(0x0000);
    vdp.write_control(0x0010);
    let vsram: Vec<u16> = (0..40).map(|_| vdp.read_data() & 0x03FF).collect();
    assert!(vsram.iter().all(|&word| word == 0), "all VSRAM should be cleared by $2A0");
}

#[test]
fn dma_call_forces_write_bit_for_vram_commands_without_bit_30() {
    let mut console = Console::new();
    let src = 0xFF_8200_u32;
    for i in 0_u16..16 {
        console
            .0
            .bus_for_tests()
            .memory
            .write_main::<true>(src + 2 * u32::from(i), 0x1200 + i);
    }
    // Arcus I, II, III calls $2D0 with D0 = $38000003 (VRAM $F800 without bit 30 set)
    console.call_with(
        0x2D0,
        &[],
        |r| {
            r[0] = 0x3800_0003;
            r[1] = src;
            r[2] = 16;
        },
        |expected, _| {
            expected[0] = 0x7800_0083;
            expected[1] = ((src >> 1) >> 16) | ((src >> 1) << 16);
            expected[3] =
                0x9600_9700 | (((src >> 9) & 0xFF) << 16) | ((src >> 17) & 0x7F);
            expected[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    let vram = console.read_vram(0xF800, 16);
    assert_eq!(vram, (0_u16..16).map(|i| 0x1200 + i).collect::<Vec<_>>());
}

#[test]
fn fade_step_uses_byte_offset_and_clamps_darkness_at_zero() {
    let mut console = Console::new();
    // Byte offset $20 = palette 1 ($FFFBA0), 2 colours (count - 1 = 1)
    let table: [u8; 6] = [0x20, 0x01, 0x0E, 0xC8, 0x02, 0x46];
    console.call_with(
        0x390,
        &table,
        |_| {},
        |expected, _| {
            expected[8 + 1] = Console::FROM + 2;
        },
    );
    // Sentinel at $FFFBC0 (where doubling $20 would wrongly write) must stay untouched
    console.0.bus_for_tests().memory.write_main::<true>(0xFBC0, 0x0AAA);
    for _ in 0..9 {
        console.call_with(0x38C, &table, |_| {}, |_, _| {});
    }
    assert_eq!(console.0.ram()[0xFBA0 / 2], 0x0EC8);
    assert_eq!(console.0.ram()[0xFBA2 / 2], 0x0246);
    assert_eq!(console.0.ram()[0xFBC0 / 2], 0x0AAA);
    assert_eq!(console.0.ram()[0xFE48 / 2], 0);
}

#[test]
fn cd_command_writes_slot_0_and_leaves_d0_and_d3() {
    let mut console = Console::new();
    let talk = |console: &MegaDrive| {
        let ram = console.ram();
        u32::from(ram[0xFDE0 / 2]) << 16 | u32::from(ram[0xFDE2 / 2])
    };
    // No-argument commands write only the command word, leave it in D3 and clear D0.w
    for (code, cmd) in [(0x02_u16, 0x02_u32), (0x04, 0x03), (0x06, 0x04)] {
        console.call(0x378, code, &[], |regs| {
            regs[0] &= 0xFFFF_0000;
            regs[3] = cmd;
        });
        assert_eq!(talk(&console.0) >> 16, cmd, "{code:X}");
    }
    // Commands with a word argument in D1.w write (cmd << 16) | D1.w and leave it in D3
    for (code, cmd, d0_low) in [
        (0x16_u16, 0x12_u32, 0x00FF_u32),
        (0x18, 0x13, 0x00FF),
        (0x30, 0x85, 0x0000),
        (0x32, 0x86, 0x0000),
        (0x50, 0x19, 0x00FF),
    ] {
        let d1_low = 0xA4B5_u32;
        console.call(0x378, code, &[], |regs| {
            regs[0] = regs[0] & 0xFFFF_0000 | d0_low;
            regs[3] = cmd << 16 | d1_low;
        });
        assert_eq!(talk(&console.0), cmd << 16 | d1_low, "{code:X}");
    }
}

#[test]
fn line_interrupt_calls_set_and_clear_the_handler_and_vdp_enable() {
    let mut console = Console::new();
    let jump_target = |c: &MegaDrive| {
        let ram = c.ram();
        u32::from(ram[0xFD0E / 2]) << 16 | u32::from(ram[0xFD10 / 2])
    };
    let line_vector = |c: &mut MegaDrive| {
        c.bus_for_tests().mega_cd.as_mut().unwrap().bus.main_read_register::<true>(0xA12006)
    };

    // $294 sets the jump at $FFFD0C to A1, points $A12006 to $FD0C, and sets bit 4 of VDP reg 0
    console.call(0x294, 0, &[], |_| {});
    assert_eq!(jump_target(&console.0), Console::FROM);
    assert_eq!(line_vector(&mut console.0), 0xFD0C);
    assert_eq!(console.0.ram()[0xFDB4 / 2] & 0x0010, 0x0010);

    // $318 clears bit 4 of VDP reg 0 in the copy and the VDP
    console.call(0x318, 0, &[], |_| {});
    assert_eq!(console.0.ram()[0xFDB4 / 2] & 0x0010, 0);

    // $314 writes A1's low word directly to $A12006 as well as to $FFFD0E, and turns bit 4 on
    console.call(0x314, 0, &[], |_| {});
    assert_eq!(jump_target(&console.0), Console::FROM);
    assert_eq!(line_vector(&mut console.0), Console::FROM as u16);
    assert_eq!(console.0.ram()[0xFDB4 / 2] & 0x0010, 0x0010);
}

#[test]
fn tilemap_rectangle_calls_draw_bytes_row_seq_and_col_seq() {
    let mut console = Console::new();
    // Set plane size register 16 to 64x32 (stride = 128 bytes = 64 words = 0x0080_0000 in VDP cmd)
    let list = [0x90_u8, 0x01, 0x8F, 0x02, 0, 0];
    console.call(0x2B0, 0, &list, |r| {
        r[0] = 0;
        r[1] = r[1] & 0xFFFF_0000 | 0x8F02;
        r[8 + 1] = Console::FROM + 4;
        r[8 + 2] = 0xFFFF_FDB4;
    });
    // Start at VRAM $C000 -> VDP write command $4000_0003
    let cmd = 0x4000_0003_u32;
    let stride = 0x0080_0000_u32;

    // $2C8: 3x2 rectangle from byte array with base tile $8100
    let bytes = [0x11_u8, 0x22, 0x33, 0x44, 0x55, 0x66];
    console.write_vram(0xC000, [UNUSED; 0x100]);
    console.call_with(
        0x2C8,
        &bytes,
        |r| {
            r[0] = cmd;
            r[1] = 0x1111_0002; // 3 cols - 1
            r[2] = 0x2222_0001; // 2 rows - 1
            r[3] = 0x3333_8100;
        },
        |r, _| {
            r[0] = cmd + 2 * stride;
            r[2] = 0x2222_FFFF;
            r[3] = 0x3333_8166;
            r[5] = r[5] & 0xFFFF_0000 | 0xFFFF;
            r[8 + 1] = Console::FROM + 6;
            r[8 + 5] = 0x00C0_0000;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0xC000, 3), [0x8111, 0x8122, 0x8133]);
    assert_eq!(console.read_vram(0xC080, 3), [0x8144, 0x8155, 0x8166]);

    // $36C: 3x2 row-major sequential fill starting at $2080
    console.write_vram(0xC000, [UNUSED; 0x100]);
    console.call_with(
        0x36C,
        &[],
        |r| {
            r[0] = cmd;
            r[1] = 0x1111_0002; // 3 cols - 1
            r[2] = 0x2222_0001; // 2 rows - 1
            r[3] = 0x3333_2080;
        },
        |r, _| {
            r[0] = cmd + 2 * stride;
            r[2] = 0x2222_FFFF;
            r[3] = 0x3333_2086;
            r[5] = r[5] & 0xFFFF_0000 | 0xFFFF;
            r[8 + 5] = 0x00C0_0000;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0xC000, 3), [0x2080, 0x2081, 0x2082]);
    assert_eq!(console.read_vram(0xC080, 3), [0x2083, 0x2084, 0x2085]);

    // $334: 3x2 column-major sequential fill starting at $0400 (rows = 2)
    console.write_vram(0xC000, [UNUSED; 0x100]);
    console.call_with(
        0x334,
        &[],
        |r| {
            r[0] = cmd;
            r[1] = 0x1111_0002; // 3 cols - 1
            r[2] = 0x2222_0001; // 2 rows - 1
            r[3] = 0x3333_0400;
        },
        |r, _| {
            r[0] = cmd + 2 * stride;
            r[2] = 0x2222_FFFF;
            r[3] = 0x3333_0402;
            r[5] = r[5] & 0xFFFF_0000 | 0x0407; // 0x0400 + 1 + 3*2
            r[6] = r[6] & 0xFFFF_0000 | 0x0002; // rows = 2
            r[8 + 5] = 0x00C0_0000;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0xC000, 3), [0x0400, 0x0402, 0x0404]);
    assert_eq!(console.read_vram(0xC080, 3), [0x0401, 0x0403, 0x0405]);
}

#[test]
fn vram_and_dma_calls_copy_transfer_and_clear_as_expected() {
    let mut console = Console::new();
    // Set VDP reg 1 = $64 (display on, DMA off) and reg 15 = $02 (auto-inc 2)
    let regs = [0x81_u8, 0x64, 0x8F, 0x02, 0, 0];
    console.call(0x2B0, 0, &regs, |r| {
        r[0] = 0;
        r[1] = r[1] & 0xFFFF_0000 | 0x8F02;
        r[8 + 1] = Console::FROM + 4;
        r[8 + 2] = 0xFFFF_FDB4;
    });

    // $374: VRAM-to-VRAM DMA copy (copy 4 bytes from $2000 to $3000)
    console.write_vram(0x2000, [0x1234, 0x5678]);
    console.write_vram(0x3000, [UNUSED, UNUSED]);
    console.call_with(
        0x374,
        &[],
        |r| {
            r[0] = 0x7000_0000; // VRAM $3000
            r[1] = 0x0000_2000; // VRAM source $2000
            r[2] = 0x0000_0004; // 4 bytes
        },
        |r, actual| {
            r[0] = 0x7000_00C0;
            assert_eq!(actual[3] >> 16, 0x9620);
            r[3] = actual[3];
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    // VRAM-to-VRAM DMA copies byte-addressed VRAM in Mega Drive VDP
    assert_ne!(console.read_vram(0x3000, 2), [UNUSED, UNUSED]);

    // $30C: DMA sprite table ($0140 words) from RAM $FFF900 to VRAM $B800
    console.write_vram(0xB800, [UNUSED; 4]);
    let mem = &mut console.0.bus_for_tests().memory;
    mem.write_main::<true>(0xF900, 0x0130);
    mem.write_main::<true>(0xF902, 0x0E01);
    mem.write_main::<true>(0xF904, 0x42FF);
    mem.write_main::<true>(0xF906, 0x00D8);
    console.call_with(
        0x30C,
        &[],
        |_| {},
        |r, _| {
            r[4] = r[4] & 0xFFFF_0000 | 0x8174;
            r[8 + 4] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0xB800, 4), [0x0130, 0x0E01, 0x42FF, 0x00D8]);

    // $2D0: DMA from main RAM to VRAM
    let mem = &mut console.0.bus_for_tests().memory;
    mem.write_main::<true>(0xB000, 0x1234);
    mem.write_main::<true>(0xB002, 0x5678);
    mem.write_main::<true>(0xB004, 0x9ABC);
    mem.write_main::<true>(0xB006, 0xDEF0);
    console.write_vram(0x4200, [UNUSED; 4]);
    let ram_src = 0x00FF_B000_u32;
    let shifted_ram = ram_src >> 1;
    console.call_with(
        0x2D0,
        &[],
        |r| {
            r[0] = 0x4200_0001;
            r[1] = ram_src;
            r[2] = 4;
        },
        |r, _| {
            r[0] = 0x4200_0081;
            r[1] = shifted_ram.rotate_right(16);
            r[3] = (0x9600 | ((shifted_ram >> 8) & 0xFF)) << 16
                | (0x9700 | ((shifted_ram >> 16) & 0x7F));
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0x4200, 4), [0x1234, 0x5678, 0x9ABC, 0xDEF0]);

    // $2D4: DMA from word RAM to VRAM (keeps D0 with bit 30 set and writes first two words directly)
    let wram_src = Console::FROM + 0xC200;
    console.write(wram_src, [0xCAFE, 0xBABE, 0xDEAD, 0xBEEF]);
    console.write_vram(0x4300, [UNUSED; 4]);
    let shifted_wram = (wram_src + 2) >> 1;
    console.call_with(
        0x2D4,
        &[],
        |r| {
            r[0] = 0x4300_0001;
            r[1] = wram_src;
            r[2] = 4;
        },
        |r, _| {
            r[1] = shifted_wram.rotate_right(16);
            r[3] = (0x9600 | ((shifted_wram >> 8) & 0xFF)) << 16
                | (0x9700 | ((shifted_wram >> 16) & 0x7F));
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0x4300, 4), [0xCAFE, 0xBABE, 0xDEAD, 0xBEEF]);

    // $2D4 without bit 30 (like Dune passing $1F400000): still writes all words including first two
    console.write(wram_src, [0x1122, 0x3344, 0x5566, 0x7788]);
    console.write_vram(0x1F40, [UNUSED; 4]);
    console.call_with(
        0x2D4,
        &[],
        |r| {
            r[0] = 0x1F40_0000;
            r[1] = wram_src;
            r[2] = 4;
        },
        |r, _| {
            r[0] = 0x5F40_0000;
            r[1] = shifted_wram.rotate_right(16);
            r[3] = (0x9600 | ((shifted_wram >> 8) & 0xFF)) << 16
                | (0x9700 | ((shifted_wram >> 16) & 0x7F));
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0x1F40, 4), [0x1122, 0x3344, 0x5566, 0x7788]);

    // $394: word RAM DMA list (2 entries, 0-terminated)
    let src_a = Console::FROM + 0xC000;
    let src_b = Console::FROM + 0xC100;
    console.write(src_a, [0xAA01, 0xBB02, 0xCC03, 0xDD04]);
    console.write(src_b, [0x1111, 0x2222, 0x3333, 0x4444]);
    console.write_vram(0x4000, [UNUSED; 4]);
    console.write_vram(0x4100, [UNUSED; 4]);
    let mut list = Vec::new();
    // Entry 1: 4 words -> VRAM $4000 ($4000_0001) from src_a
    list.extend_from_slice(&4_u16.to_be_bytes());
    list.extend_from_slice(&0x4000_0001_u32.to_be_bytes());
    list.extend_from_slice(&src_a.to_be_bytes());
    // Entry 2: 4 words -> VRAM $4100 ($4100_0001) from src_b
    list.extend_from_slice(&4_u16.to_be_bytes());
    list.extend_from_slice(&0x4100_0001_u32.to_be_bytes());
    list.extend_from_slice(&src_b.to_be_bytes());
    // Terminator
    list.extend_from_slice(&0_u16.to_be_bytes());
    let shifted_b = (src_b + 2) >> 1;
    let d1_out = shifted_b.rotate_right(16);
    let d3_out = (0x9600 | ((shifted_b >> 8) & 0xFF)) << 16 | (0x9700 | ((shifted_b >> 16) & 0x7F));
    console.call_with(
        0x394,
        &list,
        |_| {},
        |r, _| {
            r[0] = 0x4100_0001;
            r[1] = d1_out;
            r[2] &= 0xFFFF_0000;
            r[3] = d3_out;
            r[8 + 1] = Console::FROM + 22;
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0x4000, 4), [0xAA01, 0xBB02, 0xCC03, 0xDD04]);
    assert_eq!(console.read_vram(0x4100, 4), [0x1111, 0x2222, 0x3333, 0x4444]);

    // $2A4: clears first sprite in RAM $FFF900 and VRAM $B800, plus $C000/$E000/$A000 regions
    console.write_vram(0xB800, [UNUSED; 4]);
    console.write_vram(0xC000, [UNUSED; 4]);
    console.write_vram(0xE000, [UNUSED; 4]);
    console.write_vram(0xA000, [UNUSED; 4]);
    console.call_with(
        0x2A4,
        &[],
        |_| {},
        |r, actual| {
            r[0] = 0x6000_0082;
            r[1] = r[1] & 0xFFFF_0000 | 0x0DFF;
            r[2] = 0;
            assert_eq!(actual[3] >> 16, 0x940D);
            r[3] = actual[3];
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.0.ram()[0xF900 / 2..0xF904 / 2], [0, 0]);
    assert_eq!(console.read_vram(0xB800, 4), [0, 0, UNUSED, UNUSED]);
    assert_eq!(console.read_vram(0xC000, 4), [0; 4]);
    assert_eq!(console.read_vram(0xE000, 4), [0; 4]);
    assert_eq!(console.read_vram(0xA000, 4), [0; 4]);
}

#[test]
fn default_vdp_registers_call_sets_all_15_defaults_and_copy() {
    let mut console = Console::new();
    // Dirty some VDP registers first so $2AC has to overwrite them
    let dirty = [0x81_u8, 0x64, 0x83, 0x34, 0x85, 0x6C, 0x8A, 0xFF, 0x8D, 0x2E, 0x90, 0x01, 0, 0];
    console.call(0x2B0, 0, &dirty, |r| {
        r[0] = 0;
        r[1] = r[1] & 0xFFFF_0000 | 0x9001;
        r[8 + 1] = Console::FROM + 12;
        r[8 + 2] = 0xFFFF_FDB4;
    });
    console.call_with(
        0x2AC,
        &[],
        |_| {},
        |r, actual| {
            r[0] = 0;
            r[1] = r[1] & 0xFFFF_0000 | 0x9200;
            // A1 points to the terminating 0 word of default_vdp_list in BIOS ROM
            assert_eq!(crate::mega_cd::boot::read(actual[8 + 1]), 0);
            r[8 + 1] = actual[8 + 1];
            r[8 + 2] = 0xFFFF_FDB4;
        },
    );
    let ram = console.0.ram();
    let expected = [
        (0, 0x8004),
        (1, 0x8124),
        (2, 0x8230),
        (3, 0x8328),
        (4, 0x8407),
        (5, 0x855C),
        (7, 0x8700),
        (10, 0x8A00),
        (11, 0x8B00),
        (12, 0x8C81),
        (13, 0x8D2F),
        (15, 0x8F02),
        (16, 0x9011),
        (17, 0x9100),
        (18, 0x9200),
    ];
    for (reg, word) in expected {
        assert_eq!(ram[0xFDB4 / 2 + reg], word, "VDP reg {reg}");
    }

    // On PAL/Europe consoles, $2AC sets Window nametable (reg 3) to $D000 ($8334) and $2A4 clears $D000
    let mut pal =
        Console::with(&Settings { region: Some(crate::Region::Europe), ..Settings::default() });
    pal.call_with(
        0x2AC,
        &[],
        |_| {},
        |r, actual| {
            r[0] = 0;
            r[1] = r[1] & 0xFFFF_0000 | 0x9200;
            assert_eq!(crate::mega_cd::boot::read(actual[8 + 1]), 0);
            r[8 + 1] = actual[8 + 1];
            r[8 + 2] = 0xFFFF_FDB4;
        },
    );
    assert_eq!(pal.0.ram()[0xFDB4 / 2 + 3], 0x8334);
    pal.write_vram(0xD000, [UNUSED; 4]);
    pal.call_with(
        0x2A4,
        &[],
        |_| {},
        |r, actual| {
            r[0] = 0x5000_0083;
            r[1] = r[1] & 0xFFFF_0000 | 0x0DFF;
            r[2] = 0;
            assert_eq!(actual[3] >> 16, 0x940D);
            r[3] = actual[3];
            r[8 + 6] = 0x00C0_0004;
        },
    );
    assert_eq!(pal.read_vram(0xD000, 4), [0; 4]);
}

#[test]
fn prng_call_advances_state_and_returns_product_and_sum() {
    let mut console = Console::new();
    console.0.bus_for_tests().memory.write_main::<true>(0xFE2A, 0xFDD9);
    for (expected_d0, expected_state) in [
        (0xFF8B_ED66_u32, 0xED66_u16),
        (0xFC11_102B, 0x102B),
        (0x0368_0368 & 0xFFFF | (0x102B_i16 as i32 * 0x3619_i32) as u32 & 0xFFFF_0000, 0x0368),
    ] {
        console.call_with(
            0x33C,
            &[],
            |_| {},
            |r, _| {
                r[0] = expected_d0;
            },
        );
        assert_eq!(console.0.ram()[0xFE2A / 2], expected_state);
    }
}

#[test]
fn ascii_font_and_print_calls_expand_glyphs_and_draw_strings() {
    let mut console = Console::new();
    let regs = [0x8F_u8, 0x02, 0x90, 0x11, 0, 0];
    console.call(0x2B0, 0, &regs, |r| {
        r[0] = 0;
        r[1] = r[1] & 0xFFFF_0000 | 0x9011;
        r[8 + 1] = Console::FROM + 4;
        r[8 + 2] = 0xFFFF_FDB4;
    });

    // $328 loads 96 tiles ($20..$7F) to VRAM $0400 with colour 1 on 0 (D1 = $00011011)
    console.write_vram(0x0400, [UNUSED; 0x600]);
    console.call_with(
        0x328,
        &[],
        |_| {},
        |r, actual| {
            r[0] = 0x4400_0000;
            r[1] = 0x0001_1011;
            r[2] = r[2] & 0xFFFF_0000 | 0xFFFF;
            r[3] = 0;
            r[4] = 0;
            r[8 + 1] = actual[8 + 1];
            r[8 + 5] = 0x00C0_0000;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    // Tile $20 (space) at $0400 is all 0; tile $48 ('H') at $0400 + ($48 - $20) * 32 = $0900 has row 0 = 0x66 -> 0x01100110
    assert_eq!(console.read_vram(0x0400, 16), [0; 16]);
    assert_eq!(console.read_vram(0x0900, 2), [0x0110, 0x0110]);

    // $324 loads the same font to custom VDP command D0 ($A000) and custom 2-pixel colour LUT D1 ($999AA9AA)
    console.write_vram(0xA000, [UNUSED; 16]);
    console.call_with(
        0x324,
        &[],
        |r| {
            r[0] = 0x6000_0002;
            r[1] = 0x999A_A9AA;
        },
        |r, actual| {
            r[2] = r[2] & 0xFFFF_0000 | 0xFFFF;
            r[3] = 0;
            r[4] = 0;
            r[8 + 1] = actual[8 + 1];
            r[8 + 5] = 0x00C0_0000;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    // Space tile ($20) at $A000 uses bg colour 9 everywhere
    assert_eq!(console.read_vram(0xA000, 4), [0x9999; 4]);
    // 'H' at $A000 + ($48 - $20) * 32 = $A500 has row 0 = 0x66 (0110_0110) -> 9AA9_9AA9
    assert_eq!(console.read_vram(0xA500, 2), [0x9AA9, 0x9AA9]);

    // $31C prints multi-line ASCII string with $00 newline and $FF terminator
    let msg = b"HI\0CD\xFF";
    console.write_vram(0xC200, [UNUSED; 0x100]);
    console.call_with(
        0x31C,
        msg,
        |r| {
            r[0] = 0x4200_0003;
            r[1] = 0x0001_1011;
        },
        |r, _| {
            r[0] = 0x4280_0003;
            r[1] = 0x0001_0000;
            r[2] = 0x0000_00FF;
            r[8 + 1] = Console::FROM + 6;
            r[8 + 5] = 0x00C0_0000;
            r[8 + 6] = 0x00C0_0004;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0xC200, 2), [0x0048, 0x0049]);
    assert_eq!(console.read_vram(0xC280, 2), [0x0043, 0x0044]);
}

#[test]
fn set_fade_stores_fade_state_and_advances_a1_past_header() {
    let mut console = Console::new();
    let list = [0x02_u8, 0x0F, 0x0E, 0xEE, 0x00, 0xE0];
    console.call(0x390, 0, &list, |r| {
        r[8 + 1] = Console::FROM + 2;
    });
    let ram = console.0.ram();
    assert_eq!(ram[0xFE46 / 2], 0x020F);
    assert_eq!(ram[0xFE48 / 2], 0x000E);
    let target = u32::from(ram[0xFE4A / 2]) << 16 | u32::from(ram[0xFE4C / 2]);
    assert_eq!(target, Console::FROM + 2);
}

#[test]
fn pad_calls_read_buttons_and_identify_peripherals() {
    let mut console = Console::new();
    // $298 leaves A5 = $FFFFFE24 (sign-extended), A6 = $00A10005, D6 = pad 2 held, D7 = pad 2 new
    console.call_with(
        0x298,
        &[],
        |_| {},
        |r, _| {
            r[6] = 0;
            r[7] = 0;
            r[8 + 5] = 0xFFFF_FE24;
            r[8 + 6] = 0x00A1_0005;
        },
    );
    assert_eq!(console.0.ram()[0xFE20 / 2..0xFE24 / 2], [0, 0]);

    // $29C takes the port in A6, which `more.s` overwrites with the call target; trampoline via $FFF800
    let mem = &mut console.0.bus_for_tests().memory;
    for (i, word) in [0x2C48_u16, 0x4EB8, 0x029C, 0x4E75].into_iter().enumerate() {
        mem.write_main::<true>(0xF800 + (i as u32) * 2, word);
    }
    // Returns $0D for connected pads ($A10003, $A10005) and $0F for the empty EXT port ($A10007)
    for (port, expected_id) in
        [(0x00A1_0003_u32, 0x0D_u32), (0x00A1_0005, 0x0D), (0x00A1_0007, 0x0F)]
    {
        console.call_with(
            0xF800,
            &[],
            |r| {
                r[7] = 0xFFFF_00B4;
                r[8] = port;
            },
            |r, _| {
                r[7] = expected_id;
                r[8 + 6] = port;
            },
        );
    }
}

#[test]
fn cartridge_saves_report_no_cartridge_when_unattached() {
    let mut console = Console::new();
    let buf_addr = Console::FROM + 0xC100;
    {
        let mem = &mut console.0.bus_for_tests().memory;
        for (i, word) in
            [0x4EB8_u16, 0xFDAE, 0x40F9, 0x00FF, 0xF810, 0x4E75].into_iter().enumerate()
        {
            mem.write_main::<true>(0xF800 + (i as u32) * 2, word);
        }
    }
    console.call_with(
        0xF800,
        &[],
        |r| {
            r[0] = 0;
            r[1] = 0x1234_5678;
            r[8 + 1] = buf_addr;
        },
        |r, _| {
            r[0] = 0;
            r[1] = 0x1234_0000;
            r[8 + 6] = 0xFFFF_F800;
        },
    );
    let sr = console.0.ram()[0xF810 / 2];
    assert_eq!(sr & 0x1F, 0x01, "D0=0 without cart sets C=1, Z=0: sr={sr:04X}");

    // D0 = 1 (stat) without cart: D0.l = $0000FFFF, D1.w = $FFFF (keeping upper word), C=1, Z=0
    console.call_with(
        0xF800,
        &[],
        |r| {
            r[0] = 0x0011_0001;
            r[1] = 0x0C13_0000;
            r[8 + 1] = buf_addr;
        },
        |r, _| {
            r[0] = 0x0000_FFFF;
            r[1] = 0x0C13_FFFF;
            r[8 + 6] = 0xFFFF_F800;
        },
    );
    let sr = console.0.ram()[0xF810 / 2];
    assert_eq!(sr & 0x1F, 0x01, "D0=1 without cart sets C=1, Z=0: sr={sr:04X}");

    // D0 = 2 (search) without cart: D0.w = 0, D1.w = 0, C=1, Z=0
    console.call_with(
        0xF800,
        &[],
        |r| {
            r[0] = 0x0022_0002;
            r[1] = 0x0C13_FFFF;
            r[8] = buf_addr;
        },
        |r, _| {
            r[0] = 0x0022_0000;
            r[1] = 0x0C13_0000;
            r[8 + 6] = 0xFFFF_F800;
        },
    );
    let sr = console.0.ram()[0xF810 / 2];
    assert_eq!(sr & 0x1F, 0x01, "D0=2 without cart sets C=1, Z=0: sr={sr:04X}");

    // D0 = 7 (dir) without cart: D0.w = 0, D1 = (max << 16) | 0, C=0, Z=0
    console.call_with(
        0xF800,
        &[],
        |r| {
            r[0] = 0x0000_0007;
            r[1] = 0x0000_0064;
            r[8] = buf_addr;
            r[8 + 1] = buf_addr + 0x100;
        },
        |r, _| {
            r[0] = 0;
            r[1] = 0x0064_0000;
            r[8 + 6] = 0xFFFF_F800;
        },
    );
    let sr = console.0.ram()[0xF810 / 2];
    assert_eq!(sr & 0x1F, 0x00, "D0=7 without cart sets C=0, Z=0: sr={sr:04X}");
}

#[test]
fn cartridge_saves_support_init_stat_write_read_dir_verify_delete_and_format() {
    let mut console = Console::with_ram_cartridge();
    let header_addr = Console::FROM + 0xC000;
    let buf_addr = Console::FROM + 0xC100;
    let read_addr = Console::FROM + 0xC200;
    let dir_addr = Console::FROM + 0xC300;
    let write_bytes = |c: &mut Console, addr: u32, bytes: &[u8]| {
        let mut padded = bytes.to_vec();
        if !padded.len().is_multiple_of(2) {
            padded.push(0);
        }
        let words: Vec<u16> =
            padded.as_chunks::<2>().0.iter().map(|&w| u16::from_be_bytes(w)).collect();
        c.write(addr, words);
    };
    let read_bytes = |c: &mut Console, addr: u32, len: usize| -> Vec<u8> {
        let mut out = Vec::with_capacity(len);
        for off in (0..len as u32).step_by(2) {
            out.extend_from_slice(&c.read(addr + off).to_be_bytes());
        }
        out.truncate(len);
        out
    };

    // D0 = 0 (init): returns D0 = 4 (128 KB), D1 = 12, copies "SEGA_CD_ROM\0" to (A1)
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 0;
            r[1] = 0x1234_5678;
            r[8] = header_addr;
            r[8 + 1] = buf_addr;
        },
        |r, _| {
            r[0] = 4;
            r[1] = 12;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
    assert_eq!(&read_bytes(&mut console, buf_addr, 12), b"SEGA_CD_ROM\0");

    // D0 = 1 (stat): returns D0.w = $07FD (2045 free blocks), D1.w = 0 files, caches $07FD x4 at $FFFEDE,
    // and leaves X = 1, Z = 1, C = 0 in SR (Sonic CD and Yumimi Mix save SR immediately after D0 = 1).
    // Trampoline at $FFF800: jsr ($FDAE).w; move.w %sr, ($FFF810).l; rts
    {
        let mem = &mut console.0.bus_for_tests().memory;
        for (i, word) in
            [0x4EB8_u16, 0xFDAE, 0x40F9, 0x00FF, 0xF810, 0x4E75].into_iter().enumerate()
        {
            mem.write_main::<true>(0xF800 + (i as u32) * 2, word);
        }
    }
    console.call_with(
        0xF800,
        &[],
        |r| {
            r[0] = 1;
            r[1] = 0x001F_0004;
            r[8 + 1] = buf_addr;
        },
        |r, _| {
            r[0] = 0x07FD;
            r[1] = 0x001F_0000;
            r[8 + 6] = 0xFFFF_F800;
        },
    );
    assert_eq!(console.0.ram()[0xFEDE / 2..0xFEE6 / 2], [0x07FD; 4]);
    assert_eq!(console.0.ram()[0xF810 / 2] & 0x1F, 0x14, "D0=1 must leave X=1, Z=1, C=0");

    // D0 = 2 (search): missing file clears D0.w and D1.w while keeping upper words
    write_bytes(&mut console, header_addr, b"TESTFILE_01\0\x00\x02");
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 0x0023_0002;
            r[1] = 0x0000_000E;
            r[8] = header_addr;
        },
        |r, _| {
            r[0] = 0x0023_0000;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );

    // D0 = 4 (write): 2 blocks (flag = 0 -> 128 bytes)
    let payload: Vec<u8> = (0..128_u8).map(|i| i.wrapping_mul(7).wrapping_add(3)).collect();
    write_bytes(&mut console, buf_addr, &payload);
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 4;
            r[1] = 0;
            r[8] = header_addr;
            r[8 + 1] = buf_addr;
        },
        |r, _| {
            r[0] = 2;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );

    // D0 = 1 (stat): 1 file, 2043 free blocks ($07FB)
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 1;
            r[1] = 0;
            r[8 + 1] = read_addr;
        },
        |r, _| {
            r[0] = 0x07FB;
            r[1] = 1;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );

    // D0 = 2 (search) & D0 = 3 (read) & D0 = 8 (verify)
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 2;
            r[1] = 0;
            r[8] = header_addr;
        },
        |r, _| {
            r[0] = 2;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 3;
            r[1] = 0;
            r[8] = header_addr;
            r[8 + 1] = read_addr;
        },
        |r, _| {
            r[0] = 2;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
    assert_eq!(read_bytes(&mut console, read_addr, 128), payload);

    // D0 = 7 (dir): wildcard "TEST*" matches 1 file out of 31 slots -> D1 = (30 << 16) | 1
    write_bytes(&mut console, dir_addr, b"TEST*      ");
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 7;
            r[1] = 0x0000_001F;
            r[8] = dir_addr;
            r[8 + 1] = dir_addr + 0x20;
        },
        |r, _| {
            r[0] = 0;
            r[1] = 0x001E_0001;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
    let entry = read_bytes(&mut console, dir_addr + 0x20, 16);
    assert_eq!(&entry[..12], b"TESTFILE_01\0");
    assert_eq!(&entry[12..16], &[0x00, 0x02, 0x00, 0x00]);

    // D0 = 8 (verify): succeeds on identical buffer
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 8;
            r[1] = 0;
            r[8] = header_addr;
            r[8 + 1] = read_addr;
        },
        |r, _| {
            r[0] = 0;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );

    // D0 = 5 (delete): restores 0 files, 2045 free blocks ($07FD)
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 5;
            r[1] = 0;
            r[8] = header_addr;
        },
        |r, _| {
            r[0] = 0;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 1;
            r[1] = 0;
            r[8 + 1] = read_addr;
        },
        |r, _| {
            r[0] = 0x07FD;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );

    // D0 = 6 (format): keeps cartridge formatted with $07FD free blocks and 0 files
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 6;
            r[1] = 0;
        },
        |r, _| {
            r[0] = 0;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
    console.call_with(
        0xFDAE,
        &[],
        |r| {
            r[0] = 1;
            r[1] = 0;
            r[8 + 1] = read_addr;
        },
        |r, _| {
            r[0] = 0x07FD;
            r[1] = 0;
            r[8 + 6] = 0xFFFF_FDAE;
        },
    );
}

#[test]
fn run_objects_invokes_handlers_and_builds_clipped_sprites() {
    let mut console = Console::new();
    // Handler at Word RAM + $C000: sets 0x08(%a0) = $0180 (X) and 0x0C(%a0) = $00F8 (Y), then rts
    //   move.w #0x0180, 8(%a0)  -> 317C 0180 0008
    //   move.w #0x00F8, 12(%a0) -> 317C 00F8 000C
    //   rts                     -> 4E75
    let handler_addr = Console::FROM + 0xC000;
    console.write(handler_addr, [0x317C, 0x0180, 0x0008, 0x317C, 0x00F8, 0x000C, 0x4E75]);

    // Routine table at Word RAM + $C020 (indexed by 0(%a0) & $7FFC, so entry +4 points to handler)
    let table_addr = Console::FROM + 0xC020;
    console.write(table_addr, [0x0000, 0x0000, (handler_addr >> 16) as u16, handler_addr as u16]);
    // Set OBJ_TABLE ($FFFE34) = table_addr
    {
        let mem = &mut console.0.bus_for_tests().memory;
        mem.write_main::<true>(0xFE34, (table_addr >> 16) as u16);
        mem.write_main::<true>(0xFE36, table_addr as u16);
    }

    // Piece table at Word RAM + $C040: 3 pieces (count-1 = 2, pad = 0):
    //   piece 0: Y=-8 ($F8), size=$0F, tile=$2800, X=+16 ($10), Xflip=-48 ($D0) -> visible
    //   piece 1: Y=+8 ($08), size=$05, tile=$2810, X=+64 ($40 -> $01C0 clipped), Xflip=-32 ($E0 -> $0160 visible)
    //   piece 2: Y=+0 ($00), size=$03, tile=$2018, X=-16 ($F0), Xflip=+8 ($08) -> visible
    let pieces_addr = Console::FROM + 0xC040;
    console.write(
        pieces_addr,
        [
            0x0200, // 3 pieces
            0xF80F, 0x2800, 0x10D0, // piece 0
            0x0805, 0x2810, 0x40E0, // piece 1
            0x0003, 0x2018, 0xF008, // piece 2
        ],
    );

    // 4 object slots at Word RAM + $C100 (stride $40):
    //   obj 0: id=4 (calls handler -> X=$0180, Y=$00F8), flags=0, pieces=pieces_addr, attr=$8000
    //   obj 1: id=0 (inactive, skipped)
    //   obj 2: id=4, flags=$0200 (bit 1 hidden -> handler runs, no sprites drawn)
    //   obj 3: id=4, flags=0, pieces=pieces_addr, attr=$8800 (H-flip bit 11 -> byte 5 X offsets)
    let objs = Console::FROM + 0xC100;
    let p_hi = (pieces_addr >> 16) as u16;
    let p_lo = pieces_addr as u16;
    // Obj 0
    console.write(objs, [0x0004, 0x0000, p_hi, p_lo]);
    console.write(objs + 0x18, [0x8000]);
    // Obj 1: zeroed
    console.write(objs + 0x40, [0x0000; 16]);
    // Obj 2: hidden
    console.write(objs + 0x80, [0x0004, 0x0200, p_hi, p_lo]);
    console.write(objs + 0x80 + 0x18, [0x8000]);
    // Obj 3: H-flipped (piece 0: X=$0150, piece 1: X=$0160 visible, piece 2: X=$0188)
    console.write(objs + 0xC0, [0x0004, 0x0000, p_hi, p_lo]);
    console.write(objs + 0xC0 + 0x18, [0x8800]);

    let sprites = 0xFFFF_F900_u32;
    console.call_with(
        0x02F4,
        &[],
        |r| {
            r[0] = 3; // 4 objects (count - 1)
            r[1] = 0x0040; // stride
            r[8] = objs;
            r[8 + 1] = sprites;
        },
        |r, _| {
            r[0] = 0x0000_FFFF;
            r[2] = 0x0000_00F8;
            r[3] = 0x0000_0180;
            r[4] = 0x0000_0188 - 0x0041;
            r[6] = 6; // 5 sprites written -> next link = 6
            r[8] = objs + 4 * 0x40;
            r[8 + 1] = pieces_addr + 2 + 3 * 6;
            r[8 + 2] = sprites + 5 * 8;
        },
    );

    let ram = console.0.ram();
    // Obj 0 produced 2 sprites (piece 1 clipped at X=$01C0), Obj 3 produced 3 sprites = 5 total
    let got: Vec<[u16; 4]> = (0..5)
        .map(|i| {
            let base = (0xF900 + i * 8) / 2;
            [ram[base], ram[base + 1], ram[base + 2], ram[base + 3]]
        })
        .collect();
    assert_eq!(
        got,
        vec![
            [0x00F0, 0x0F01, 0xA800, 0x0190], // obj 0 piece 0
            [0x00F8, 0x0302, 0xA018, 0x0170], // obj 0 piece 2
            [0x00F0, 0x0F03, 0xB000, 0x0150], // obj 3 piece 0 (Xflip=-48 -> $0150)
            [0x0100, 0x0504, 0xB010, 0x0160], // obj 3 piece 1 (Xflip=-32 -> $0160)
            [0x00F8, 0x0300, 0xA818, 0x0188], // obj 3 piece 2 (link terminated = 0)
        ]
    );
    // $FFFE30 = end pointer, $FFFE38 = next link
    assert_eq!(ram[0xFE30 / 2], 0xFFFF);
    assert_eq!(ram[0xFE32 / 2], 0xF928);
    assert_eq!(ram[0xFE38 / 2], 6);
}

#[test]
fn draw_tiles_uses_64_cell_stride_for_128_wide_plane_register() {
    let mut console = Console::new();
    // Set VDP register 16 to $9003 (128x32 planes); Sega's $2C4 still steps rows by $0080 (64 cells)
    console.call(0x2B0, 0, &[0x90, 0x03, 0x00, 0x00], |r| {
        r[0] = 0;
        r[1] = r[1] & 0xFFFF_0000 | 0x9003;
        r[8 + 1] = Console::FROM + 2;
        r[8 + 2] = 0xFFFF_FDB4;
    });
    console.write_vram(0xC000, [UNUSED; 4]);
    console.write_vram(0xC080, [UNUSED; 4]);
    console.write_vram(0xC100, [UNUSED; 4]);
    let tiles = [0x00, 0x11, 0x00, 0x22, 0x00, 0x33, 0x00, 0x44];
    console.call_with(
        0x2C4,
        &tiles,
        |r| {
            r[0] = 0x4000_0003; // VRAM $C000
            r[1] = 1; // 2 tiles per row
            r[2] = 1; // 2 rows
        },
        |r, _| {
            r[0] = 0x4100_0003; // $C000 + 2 * $0080
            r[2] = r[2] & 0xFFFF_0000 | 0xFFFF;
            r[3] = r[3] & 0xFFFF_0000 | 0xFFFF;
            r[8 + 1] = Console::FROM + 8;
            r[8 + 5] = 0x00C0_0000;
        },
    );
    console.0.run_frame([Pad::default(); 2]);
    assert_eq!(console.read_vram(0xC000, 2), [0x0011, 0x0022]);
    assert_eq!(console.read_vram(0xC080, 2), [0x0033, 0x0044]);
    assert_eq!(console.read_vram(0xC100, 2), [UNUSED, UNUSED]);
}
