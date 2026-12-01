use super::*;

/// A file with a header, and each word of it after that says where it is.
fn file(len: usize) -> Vec<u8> {
    let mut file: Vec<u8> = (0..len / 2).flat_map(|word| (word as u16).to_be_bytes()).collect();
    file[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    file[0x180..0x18E].copy_from_slice(b"GM 00000000-00");
    file[0x1B0..0x1BC].fill(b' ');
    file[0x1F0..0x200].copy_from_slice(b"JUE             ");
    file
}

fn load(file: &[u8]) -> Cartridge {
    Cartridge::new(file, None).unwrap()
}

fn with_memory(kind: u8, start: u32, end: u32) -> Vec<u8> {
    let mut file = file(0x8000);
    file[0x1B0..0x1B4].copy_from_slice(&[b'R', b'A', kind, 0x20]);
    file[0x1B4..0x1B8].copy_from_slice(&start.to_be_bytes());
    file[0x1B8..0x1BC].copy_from_slice(&end.to_be_bytes());
    file
}

#[test]
fn files_that_cannot_be_a_cartridge_are_refused() {
    assert_eq!(Cartridge::new(&[0; 0x1FF], None).unwrap_err(), LoadError::TooShort);
    assert_eq!(Cartridge::new(&vec![0; MAX_LEN + 1], None).unwrap_err(), LoadError::TooLong);
}

#[test]
fn any_short_file_loads_or_is_refused() {
    // Among them are those that look as if a copier had added its 512 bytes
    for len in (0..0x1000).step_by(0x100).chain([0x2600, 0x4200, 0x4000, 0x8000]) {
        for byte in [0x00, 0xFF, b'A', b'S'] {
            let _ = Cartridge::new(&vec![byte; len], None);
        }
    }
}

#[test]
fn the_formats_of_copiers_are_the_same_cartridge() {
    let plain = file(0x8000);
    let swapped: Vec<u8> = plain.chunks(2).flat_map(|pair| [pair[1], pair[0]]).collect();
    let mut interleaved = Vec::new();
    for block in plain.chunks(0x4000) {
        interleaved.extend(block.iter().skip(1).step_by(2));
        interleaved.extend(block.iter().step_by(2));
    }
    let header = |data: &[u8]| [&[0; 0x200][..], data].concat();
    for other in [header(&plain), swapped, header(&interleaved), interleaved] {
        assert_eq!(load(&other).rom.0, load(&plain).rom.0);
        assert_eq!(cartridge_data(&other), plain);
        // Memory that only the checksum says is there
        assert_eq!(data_and_checksum(&other), (plain.clone(), crc32(&plain)));
    }
}

#[test]
fn the_region_is_the_one_that_the_header_says() {
    let region = |letters: &[u8]| {
        let mut file = file(0x400);
        file[0x1F0..0x200].fill(b' ');
        file[0x1F0..0x1F0 + letters.len()].copy_from_slice(letters);
        load(&file).region()
    };
    assert_eq!(region(b"JUE"), Region::Americas);
    assert_eq!(region(b"JE"), Region::Japan);
    assert_eq!(region(b"E"), Region::Europe);
    assert_eq!(region(b"EUROPE"), Region::Europe);
    // Digits have a bit for each
    assert_eq!(
        (region(b"4"), region(b"1"), region(b"8")),
        (Region::Americas, Region::Japan, Region::Europe)
    );
    assert_eq!(region(b"?"), Region::Americas, "a header that says nothing");

    // The console's name says nothing when the field does, and a product code only does when
    // the field has Europe and another one
    let region = |name: &[u8], code: &[u8], letters: &[u8]| {
        let mut file = file(0x400);
        for (at, length, text) in [(0x100, 16, name), (0x180, 14, code), (0x1F0, 16, letters)] {
            file[at..at + length].fill(b' ');
            file[at..at + text.len()].copy_from_slice(text);
        }
        load(&file).region()
    };
    let (genesis, other) = (b"SEGA GENESIS", b"GM T-12345 -00");
    assert_eq!(region(genesis, other, b"E"), Region::Europe);
    assert_eq!(region(genesis, other, b"J"), Region::Japan);
    assert_eq!(region(genesis, other, b"8"), Region::Europe);
    assert_eq!(region(genesis, other, b""), Region::Americas);
    let european = b"GM T-12345-50";
    for letters in [&b"JUE"[..], b"JE", b"UE", b"F", b"C", b"9"] {
        assert_eq!(region(genesis, european, letters), Region::Europe, "{letters:?}");
        assert_ne!(region(genesis, other, letters), Region::Europe, "{letters:?}");
    }
    assert_eq!(region(b"SEGA 32X", european, b"JUE"), Region::Americas);
    for (letters, expected) in [(&b"U"[..], Region::Americas), (b"J", Region::Japan)] {
        assert_eq!(region(genesis, european, letters), expected);
    }
}

#[test]
fn battery_memory_is_where_the_header_says_and_is_kept() {
    let file = with_memory(0xF8, 0x200001, 0x203FFF);
    let mut cartridge = load(&file);
    cartridge.write_byte(0x200003, 0x12);
    cartridge.write_byte(0x200002, 0x34); // An even address has nothing
    assert!(cartridge.take_save_written() && !cartridge.take_save_written());
    assert_eq!((cartridge.save().len(), &cartridge.save()[..3]), (0x2000, &[0, 0x12, 0][..]));
    let save = cartridge.save().to_vec();
    let mut again = Cartridge::new(&file, Some(&save)).unwrap();
    assert_eq!((again.read_byte(0x200003, 0), again.read_word(0x200002, 0)), (0x12, 0x1212));
    let mut later = load(&file);
    assert!(later.load_save(&save) && !later.load_save(&save[1..]));
    assert_eq!(later.save(), save);
}

#[test]
fn memory_without_a_battery_is_not_kept() {
    let mut cartridge = load(&with_memory(0xA0, 0x200000, 0x20FFFF));
    cartridge.write_word(0x200010, 0x1234);
    assert_eq!(cartridge.read_word(0x200010, 0), 0x1234);
    assert!(cartridge.save().is_empty() && !cartridge.take_save_written());
}

#[test]
fn a_header_with_memory_that_cannot_be_is_no_memory() {
    for (start, end) in [(0x203FFF, 0x200001), (0, u32::MAX), (0x200000, 0x20000000)] {
        assert!(matches!(load(&with_memory(0xF8, start, end)).external, ExternalMemory::None));
    }
    // One whose length is not a power of two has nothing where its mask goes past the end
    let mut cartridge = load(&with_memory(0xE0, 0x200000, 0x202FFE));
    for address in (0x200000..0x203000).step_by(2) {
        cartridge.write_word(address, 0xFFFF);
        cartridge.read_word(address, 0);
    }
}

#[test]
fn banks_of_512_kb_can_be_changed_but_the_first() {
    let mut data = file(0x500000);
    data[0x100..0x110].copy_from_slice(b"SEGA SSF        ");
    for bank in 0..10 {
        data[bank * 0x80000 + 0x1000] = bank as u8;
    }
    let mut cartridge = load(&data);
    assert_eq!(cartridge.read_byte(0x081000, 0), 1);
    cartridge.write_byte(0xA130F3, 9);
    assert_eq!((cartridge.read_byte(0x081000, 0), cartridge.read_byte(0x001000, 0)), (9, 0));
    // Nothing is past the end but what was on the bus
    cartridge.write_byte(0xA130F3, 0x3F);
    assert_eq!(cartridge.read_word(0x081000, 0xABCD), 0xABCD);
}

#[test]
fn a_cartridge_with_the_svp_can_be_short() {
    let mut data = file(0x400);
    data[0x183..0x18B].copy_from_slice(b"MK-1229 ");
    let mut cartridge = load(&data);
    assert!(matches!(cartridge.mapper, Mapper::Svp(_)));
    cartridge.write_word(0xA15000, 1); // It waits for this before it starts
    cartridge.tick(10_000);
    assert_eq!(cartridge.read_word(0x1FFFFE, 0), 0xFFFF);
}

#[test]
fn the_checksum_is_the_usual_one() {
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn a_cartridge_for_a_32x_is_known_by_its_name_or_either_part_of_its_header() {
    let mut plain = vec![0; 0x1000];
    plain[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    assert!(!needs_32x(&plain));

    let mut named = plain.clone();
    named[0x100..0x108].copy_from_slice(b"SEGA 32X");
    assert!(needs_32x(&named));

    let mut marked = plain.clone();
    marked[0x3C0..0x3D0].copy_from_slice(b"MARS CHECK MODE ");
    assert!(needs_32x(&marked));

    // As in Star Wars Arcade, whose header has the game's name in the place of those words
    let mut addresses = plain;
    for (i, value) in [0x854, 0, 0x548C, 0x0600_0402, 0x0600_0400, 0x0600_0200, 0x0600_0000_u32]
        .iter()
        .enumerate()
    {
        addresses[0x3D4 + 4 * i..][..4].copy_from_slice(&value.to_be_bytes());
    }
    assert!(needs_32x(&addresses));
    // One of them is not in the SH-2s' memory
    addresses[0x3E4] = 0xFF;
    assert!(!needs_32x(&addresses));
}
