use super::Bus;
use crate::{Disc, DiscTrack, MegaDrive, SECTOR, Settings};
use md_m68000::BusInterface;

/// A disc with one track.
struct Data;

impl Disc for Data {
    fn tracks(&self) -> Vec<DiscTrack> {
        vec![DiscTrack { number: 1, audio: false, pause: 0, start: 0, end: 300 }]
    }

    fn read(&mut self, _: u32, bytes: &mut [u8; SECTOR]) -> bool {
        bytes.fill(0);
        bytes[16..32].copy_from_slice(b"SEGADISCSYSTEM  ");
        true
    }
}

/// A cartridge, also with memory for saves after the first 2 MB, or with a 32X.
fn cartridge(kind: &[u8; 16], saves: bool) -> Vec<u8> {
    let mut rom: Vec<u8> =
        (0..0x24_0000_u32).map(|at| (at ^ (at >> 8) ^ (at >> 16)) as u8).collect();
    rom[0x100..0x200].fill(b' ');
    rom[0x100..0x110].copy_from_slice(kind);
    if saves {
        rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8 \0\x20\0\x01\0\x20\x3F\xFF");
    }
    rom
}

/// Reads all over the bus, around where its parts begin, and each of them several times.
fn compare(name: &str, load: impl Fn() -> MegaDrive) {
    let (mut program, mut expected) = (load(), load());
    let mut number = 1_u32;
    let starts = (0..0x100).map(|block| block << 16);
    let around = starts.flat_map(|start: u32| [start.wrapping_sub(2), start, start + 0x1A]);
    let random = (0..200_000).map(|_| {
        number = number.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (number >> 4) & !1
    });
    for address in around.chain(random) {
        let read = |console: &mut MegaDrive, read: fn(&mut Bus, u32) -> u16| {
            let bus = console.bus_for_tests();
            bus.stirred = false;
            (read(bus, address), bus.open_bus, bus.stirred)
        };
        assert_eq!(
            read(&mut program, |bus, address| bus.read_program(address)),
            read(&mut expected, |bus, address| bus.read_word(address)),
            "{name}: {address:08X}"
        );
    }
    assert!(program.save_state() == expected.save_state(), "{name}");
}

#[test]
fn the_program_is_read_as_any_other_word() {
    let settings = Settings::default();
    for (kind, saves) in
        [(b"SEGA MEGA DRIVE ", false), (b"SEGA MEGA DRIVE ", true), (b"SEGA 32X        ", false)]
    {
        compare(&String::from_utf8_lossy(kind), || {
            MegaDrive::load(&cartridge(kind, saves), None, &settings).unwrap()
        });
    }
    compare("Mega CD", || {
        let mut console = MegaDrive::load_disc(Box::new(Data), None, &settings).unwrap();
        for address in (0x20_0000..0x24_0000).step_by(2) {
            console.bus_for_tests().write_slot::<true>(address, (address / 2) as u16);
        }
        console
    });
}
