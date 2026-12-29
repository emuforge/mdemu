//! Tests of the Mega CD, with discs and programs that were made for them.

use crate::mega_cd::cdd::CdDrive;
use crate::mega_cd::disc::{Disc, DiscTrack, Inserted, LEAD_IN, SECTOR};
use crate::mega_cd::memory::BACKUP_RAM_LEN;
use crate::mega_cd::{MegaCd, backup};
use crate::video::TimingMode;
use crate::{LoadError, MegaDrive, Pad, Region, Settings};
use forge_state::{StateIo, Stateful};

mod unpack;

/// A disc of data and then sound. Each byte of a sector says which sector it is, after the header
/// that data has.
struct Made(Vec<DiscTrack>);

impl Disc for Made {
    fn tracks(&self) -> Vec<DiscTrack> {
        self.0.clone()
    }

    fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
        bytes.fill(sector as u8);
        if sector == 0 {
            bytes[16..32].copy_from_slice(b"SEGADISCSYSTEM  ");
            bytes[16 + 0x1F0..][..16].copy_from_slice(b"E               ");
        }
        true
    }
}

fn track(number: u8, audio: bool, [pause, start, end]: [u32; 3]) -> DiscTrack {
    DiscTrack { number, audio, pause, start, end }
}

fn made() -> Box<Made> {
    Box::new(Made(vec![track(1, false, [0, 0, 300]), track(2, true, [300, 450, 1000])]))
}

fn inserted() -> Inserted {
    Inserted::new(made()).unwrap()
}

#[test]
fn a_disc_has_its_tracks_in_order_and_ends_where_one_can() {
    let wrong = |tracks: Vec<DiscTrack>| {
        assert!(Inserted::new(Box::new(Made(tracks))).is_err());
    };
    wrong(vec![]);
    wrong(vec![track(2, true, [0, 0, 10])]);
    wrong(vec![track(1, true, [1, 1, 10])]);
    wrong(vec![track(1, true, [0, 10, 10])]);
    wrong(vec![track(1, true, [0, 0, 10]), track(2, true, [11, 11, 20])]);
    wrong(vec![track(1, true, [0, 0, u32::MAX])]);
    // Longer than 80 minutes is not too long
    let long = vec![track(1, true, [0, 0, 95 * 60 * 75])];
    assert!(Inserted::new(Box::new(Made(long))).is_ok());
}

#[test]
fn the_sub_cpu_reads_the_same_words_together_as_one_after_another() {
    use md_m68000::BusInterface as _;

    let bus = &mut MegaCd::new(Some(inserted()), TimingMode::Ntsc, false).bus;
    for address in (0..0x80000).step_by(2) {
        bus.write_word(address, (address.wrapping_mul(0x9E37) >> 8) as u16);
    }
    let mut found = 0;
    for address in (0..0x10_0000).chain(0xF_FFF0..0x10_0010).chain(0xFFF7_FFF0..0xFFF8_0010) {
        bus.sub_did_more = false;
        if let Some(words) = bus.ahead(address) {
            assert!(!bus.sub_did_more && address & 1 == 0);
            let mut word = |i: u32| u64::from(bus.read_word(address + 2 * i)) << (16 * i);
            assert_eq!((0..4).map(&mut word).sum::<u64>(), words, "{address:X}");
            assert!(!bus.sub_did_more);
            found += 1;
        }
    }
    assert!(found >= 0x40000 - 3, "{found}");
}

#[test]
fn a_disc_has_sectors_before_and_after_its_tracks() {
    let mut disc = inserted();
    let mut sector = [0xAA; SECTOR];
    // The first two seconds are data that the image does not have
    disc.read(LEAD_IN - 1, &mut sector);
    assert_eq!(sector[12..18], [0x00, 0x01, 0x74, 0x01, 0, 0]);
    disc.read(LEAD_IN + 7, &mut sector);
    assert_eq!(sector, [7; SECTOR]);
    disc.read(LEAD_IN + 1000, &mut sector);
    assert_eq!(sector, [0; SECTOR]);

    let at = |time| disc.track_at(time).map(|track| track.number);
    assert_eq!([0, LEAD_IN + 299].map(at), [Some(1); 2]);
    assert_eq!([LEAD_IN + 300, disc.end()].map(at), [Some(2); 2]);
    assert_eq!(at(disc.end() + 1), None);
}

/// Sends a command, whose last digit is not looked at.
fn send(drive: &mut CdDrive, command: &[u8]) -> [u8; 10] {
    let mut bytes = [0; 10];
    bytes[..command.len()].copy_from_slice(command);
    drive.send_command(bytes);
    drive.status()
}

#[test]
fn the_drive_says_what_is_on_the_disc() {
    let mut drive = CdDrive::new(Some(inserted()));
    // How long it is: 1,000 sectors, and two seconds before and after
    assert_eq!(send(&mut drive, &[2, 0, 0, 3])[1..8], [3, 0, 0, 1, 7, 2, 5]);
    assert_eq!(send(&mut drive, &[2, 0, 0, 4])[1..6], [4, 0, 1, 0, 2]);
    // Where tracks start. The first is data
    assert_eq!(send(&mut drive, &[2, 0, 0, 5, 0, 1])[1..9], [5, 0, 0, 0, 2, 8, 0, 1]);
    let status = send(&mut drive, &[2, 0, 0, 5, 0, 2]);
    assert_eq!(status[1..9], [5, 0, 0, 0, 8, 0, 0, 2]);
    assert_eq!(status.iter().map(|&n| u32::from(n)).sum::<u32>() & 0xF, 0xF);
}

#[test]
fn no_command_stops_the_emulator() {
    let mut random = 0x1234_5678_u32;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random as u8
    };
    for disc in [true, false] {
        let mut cd = MegaCd::new(disc.then(inserted), TimingMode::Ntsc, false);
        for n in 0..3000 {
            let mut command = [0; 10].map(|_| next());
            command[0] %= 16;
            if n % 2 == 0 {
                // Digits, and often a track that is not there, such as track 0
                command[1..].iter_mut().for_each(|digit| *digit %= 10);
                command[3] %= 6;
            }
            cd.bus.drive.send_command(command);
            for _ in 0..u32::from(next()) * 8 {
                cd.tick(1000);
            }
            while cd.sound().pop().is_some() {}
            assert!(cd.is_sane());
        }
    }
}

#[test]
fn a_short_seek_is_never_before_the_disc() {
    let mut cd = MegaCd::new(Some(inserted()), TimingMode::Ntsc, false);
    send(&mut cd.bus.drive, &[2]);
    send(&mut cd.bus.drive, &[4, 0, 0, 0, 0, 3, 0, 0]);
    // Two of its seven clocks, and then to another place. That takes seven again, and not the
    // hundred of a seek from the other end of a disc
    for _ in 0..1600 {
        cd.tick(1000);
    }
    send(&mut cd.bus.drive, &[4, 0, 0, 0, 0, 4, 0, 0]);
    for _ in 0..8 * 720 {
        cd.tick(1000);
    }
    assert_eq!(send(&mut cd.bus.drive, &[0])[..8], [4, 0, 0, 0, 0, 4, 0, 0]);
}

#[test]
fn the_sub_cpu_runs_when_the_console_lets_it() {
    let mut cd = MegaCd::new(None, TimingMode::Ntsc, false);
    // Its stack, where it starts, and: move.w #$1234, $FF8020, and a jump to itself
    let program = [0x0007, 0xFF00, 0x0000, 0x0100];
    let code = [0x33FC, 0x1234, 0x00FF, 0x8020, 0x60FE];
    cd.write_register::<true>(0xA12000, 2);
    for (start, words) in [(0x20000, &program[..]), (0x20100, &code[..])] {
        for (i, &word) in words.iter().enumerate() {
            cd.write::<true>(start + 2 * i as u32, word);
        }
    }
    cd.tick(1000);
    assert_eq!(cd.read_register::<true>(0xA12020), 0);

    cd.write_register::<true>(0xA12000, 1);
    cd.tick(1000);
    assert_eq!(cd.read_register::<true>(0xA12020), 0x1234);
    // While it runs, its memory can be read and not written
    cd.write::<true>(0x20000, 0xFFFF);
    assert_eq!(cd.read::<true>(0x20000), 0x0007);
}

#[test]
fn the_console_and_the_sub_cpu_each_have_word_ram_in_turn() {
    let mut cd = MegaCd::new(None, TimingMode::Ntsc, false);
    cd.write::<true>(0x200000, 0xBEEF);
    assert_eq!(cd.read::<true>(0x200000), 0xBEEF);
    let mut open_bus = 0x1111;
    // The console's DMA gets what was read before
    assert_eq!(cd.read_word_for_dma(0x200000, &mut open_bus), 0x1111);
    assert_eq!(cd.read_word_for_dma(0x200002, &mut open_bus), 0xBEEF);

    cd.write_register::<false>(0xA12003, 2);
    cd.write::<true>(0x200000, 0);
    cd.bus.word_ram.sub_cpu_write_control(1);
    assert_eq!(cd.read::<true>(0x200000), 0xBEEF);
}

#[test]
fn saves_start_formatted_and_are_kept() {
    let load =
        |save: Option<&[u8]>| MegaDrive::load_disc(made(), save, &Settings::default()).unwrap();
    let mut console = load(None);
    assert_eq!(console.save(), backup::formatted().as_slice());
    assert_eq!(&console.save()[0x1FF0..0x2000], b"RAM_CARTRIDGE___");
    assert!(!console.take_save_written());

    let mut kept = console.save().to_vec();
    kept[5] = 0x77;
    assert_eq!(load(Some(&kept)).save(), kept);
    assert!(!console.load_save(&kept[1..]));
    assert!(console.load_save(&kept));
}

#[test]
fn a_disc_says_which_console_it_is_for() {
    let console = MegaDrive::load_disc(made(), None, &Settings::default()).unwrap();
    assert_eq!(console.region(), Region::Europe);
    let settings = Settings { region: Some(Region::Japan), ..Settings::default() };
    let console = MegaDrive::load_disc(made(), None, &settings).unwrap();
    assert_eq!(console.region(), Region::Japan);

    struct Other;
    impl Disc for Other {
        fn tracks(&self) -> Vec<DiscTrack> {
            made().tracks()
        }
        fn read(&mut self, _: u32, bytes: &mut [u8; SECTOR]) -> bool {
            bytes.fill(0);
            true
        }
    }
    let error = MegaDrive::load_disc(Box::new(Other), None, &Settings::default()).unwrap_err();
    assert_eq!(error, LoadError::NotADisc);
}

/// As [`made`], for a 32X.
struct MadeFor32X;

impl Disc for MadeFor32X {
    fn tracks(&self) -> Vec<DiscTrack> {
        made().tracks()
    }
    fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
        let read = made().read(sector, bytes);
        if sector == 0 {
            bytes[16 + 0x100..][..16].copy_from_slice(b"SEGA 32X        ");
        }
        read
    }
}

#[test]
fn a_setting_gives_a_disc_a_backup_ram_cartridge() {
    let mut without = MegaDrive::load_disc(made(), None, &Settings::default()).unwrap();
    let with_settings = Settings { ram_cartridge: true, ..Settings::default() };
    let mut with = MegaDrive::load_disc(made(), None, &with_settings).unwrap();
    let cd_without = without.bus_for_tests().mega_cd.as_mut().unwrap();
    assert_eq!(cd_without.read::<false>(0x400001), 0xFF);
    assert_eq!(cd_without.read::<true>(0x400000), 0xFFFF);
    cd_without.write::<false>(0x600001, 0xAB);
    assert!(!cd_without.take_saves_written());
    let cd_with = with.bus_for_tests().mega_cd.as_mut().unwrap();
    assert_eq!(cd_with.read::<false>(0x400001), 0x04);
    cd_with.write::<false>(0x600001, 0xAB);
    assert!(cd_with.take_saves_written());
    assert_eq!(cd_with.read::<false>(0x600001), 0xAB);
}

#[test]
fn a_setting_gives_any_disc_a_32x_and_changes_no_cartridge() {
    let settings = Settings { disc_32x: true, ..Settings::default() };
    let load = |settings| MegaDrive::load_disc(made(), None, settings).unwrap();
    let (mut without, mut with) = (load(&Settings::default()), load(&settings));
    assert!(without.sdram().is_none() && with.sdram().is_some());
    // A disc that says it needs one has one either way
    for settings in [Settings::default(), settings] {
        let console = MegaDrive::load_disc(Box::new(MadeFor32X), None, &settings).unwrap();
        assert!(console.sdram().is_some());
    }
    // They are different consoles, so one does not take the other's state
    let states = [without.save_state(), with.save_state()];
    assert!(without.load_state(&states[1]).is_err() && with.load_state(&states[0]).is_err());
    assert!(without.load_state(&states[0]).is_ok() && with.load_state(&states[1]).is_ok());

    let mut cartridge = vec![0; 0x400];
    cartridge[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    assert!(MegaDrive::load(&cartridge, None, &settings).unwrap().sdram().is_none());
}

#[test]
fn a_disc_can_bring_a_32x_which_does_not_change_what_the_mega_cd_has() {
    let load = || MegaDrive::load_disc(Box::new(MadeFor32X), None, &Settings::default()).unwrap();
    let plain = MegaDrive::load_disc(made(), None, &Settings::default()).unwrap();
    assert!(plain.sdram().is_none());
    let mut console = load();
    assert!(console.sdram().is_some() && console.prg_ram().is_some());

    let bus = console.bus_for_tests();
    let boot = bus.read_slot::<true>(0x400); // Where our BIOS starts, after what the 32X has
    assert_ne!(boot, 0);
    let mars = [0xA130EC, 0xA130EE].map(|at| bus.read_slot::<true>(at).to_be_bytes());
    assert_eq!(mars.as_flattened(), b"MARS");
    // Both add-ons get what is written to them, also once the 32X is on
    for on in [false, true] {
        if on {
            bus.write_slot::<true>(0xA15100, 1);
            assert_eq!(bus.read_slot::<true>(0xA15100) & 1, 1);
        }
        let value = 0x1234 + u16::from(on);
        bus.write_slot::<true>(0xA15120, value);
        bus.write_slot::<true>(0xA12010, !value);
        bus.write_slot::<true>(0x200000, value);
        assert_eq!(bus.read_slot::<true>(0xA15120), value);
        assert_eq!(bus.read_slot::<true>(0xA12010), !value);
        assert_eq!(bus.read_slot::<true>(0x200000), value);
        assert_eq!(bus.read_slot::<true>(0x400), boot);
    }

    // Its SH-2s know that there is no cartridge, and wait for the disc's program
    bus.write_slot::<true>(0xA15100, 3);
    console.run_frame([Pad::default(); 2]);
    console.run_frame([Pad::default(); 2]);
    let ports = [0xA15120, 0xA15122, 0xA15124, 0xA15126, 0xA15128, 0xA1512E];
    let bus = console.bus_for_tests();
    assert_eq!(ports.map(|port| bus.read_slot::<true>(port)), [0x1235, 0, 0, 0, 0, 0]);

    // A state has both, and is only for a console with both
    let mut console = load();
    console.run_frame([Pad::default(); 2]);
    let state = console.save_state();
    assert_eq!(forge_state::check(&state).unwrap()[4..], [*b"32X ", *b"MCD "]);
    let mut other = load();
    other.load_state(&state).unwrap();
    assert!(other.save_state() == state);
    let mut plain = plain;
    assert!(plain.load_state(&state).is_err());
}

#[test]
fn a_state_goes_on_the_same_and_is_only_for_a_console_with_a_disc() {
    let load = || MegaDrive::load_disc(made(), None, &Settings::default()).unwrap();
    let frame = |console: &mut MegaDrive| {
        console.run_frame([Pad::default(); 2]);
        // A frame in which the disc's sound did not come has none
        assert!(console.sound().len() > 1500);
    };
    let (mut console, mut other) = (load(), load());
    for _ in 0..5 {
        frame(&mut console);
    }
    let state = console.save_state();
    assert_eq!(forge_state::check(&state).unwrap().last(), Some(b"MCD "));
    other.load_state(&state).unwrap();
    for console in [&mut console, &mut other] {
        for _ in 0..5 {
            frame(console);
        }
    }
    assert!(console.save_state() == other.save_state());

    let mut plain = MegaDrive::load(&[0; 0x400], None, &Settings::default()).unwrap();
    assert!(plain.load_state(&state).is_err());
    assert!(console.load_state(&plain.save_state()).is_err());
}

/// A disc with the programs in `boot/test.s` or `boot/more.s`, and how many tracks it has.
struct Programs(&'static [u8], u8);

static TEST: &[u8] = include_bytes!("boot/test.bin");
static MORE: &[u8] = include_bytes!("boot/more.bin");

impl Disc for Programs {
    fn tracks(&self) -> Vec<DiscTrack> {
        let second = track(2, true, [3000, 3150, 3450]);
        let mut all =
            vec![track(1, false, [0, 0, 3000]), second, track(3, true, [3450, 3600, 4000])];
        all.extend((4..=self.1).map(|number| {
            let start = 3200 + 200 * u32::from(number);
            track(number, true, [start, start, start + 200])
        }));
        all
    }

    fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
        if sector >= 3000 {
            // The same sample in all of track 2, and nothing before and after it
            bytes.fill(if (3150..3450).contains(&sector) { 0x20 } else { 0 });
            return true;
        }
        let bcd = |n: u32| (n / 10 * 16 + n % 10) as u8;
        let time = sector + LEAD_IN;
        bytes.fill(sector as u8);
        bytes[12..16].copy_from_slice(&[bcd(time / 4500), bcd(time / 75 % 60), bcd(time % 75), 1]);
        if sector < 16 {
            let mut first = vec![0; 16 * 2048];
            first[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
            // The console's program goes on after its size here, up to the sub CPU's, as on four discs.
            // The sub CPU's is at the start of a sector, and not where this says, as on one disc
            for (at, long) in [(0x30, 0x200_u32), (0x34, 0x40), (0x40, 0xA00), (0x44, 0x7600)] {
                first[at..at + 4].copy_from_slice(&long.to_be_bytes());
            }
            first[0x200..][..self.0.len()].copy_from_slice(self.0);
            bytes[16..2064].copy_from_slice(&first[sector as usize * 2048..][..2048]);
        }
        true
    }
}

/// What $81 gave while track 2 was played, at four times.
fn blocks_were_right(console: &MegaDrive) {
    let prg = console.prg_ram().unwrap();
    let block = |n: usize| &prg[(0x14020 + 32 * n) / 2..][..16];
    let sectors = |block: &[u16], at: usize| {
        let digits = |byte: u16| u32::from(byte >> 4) * 10 + u32::from(byte & 15);
        let [minutes, seconds, parts] = [block[at] >> 8, block[at] & 0xFF, block[at + 1] >> 8];
        (digits(minutes) * 60 + digits(seconds)) * 75 + digits(parts)
    };
    for n in 0..4 {
        let block = block(n);
        // It plays, and the second byte is only 1 for data
        assert_eq!(block[0], 0x0100);
        // Where it is on the disc, and in the track, which the drive says one after the other
        let [disc, track] = [4, 6].map(|at| sectors(block, at));
        let start = 3150 + LEAD_IN;
        assert!((start..start + 300).contains(&disc), "{n}: {block:X?}");
        assert!((disc - start).abs_diff(track) < 4, "{n}: {block:X?}");
        // The first and last tracks, and where the disc ends, with the drive's pause of two seconds
        assert_eq!(block[8], 0x0103);
        assert_eq!(sectors(block, 10), 4000 + LEAD_IN + 150);
    }
    let times = [0, 1, 2, 3].map(|n| sectors(block(n), 4));
    assert!(times.windows(2).all(|two| two[0] < two[1]), "{times:?}");
    // The most that the volume can be, and what it is
    let volumes = [0, 1, 2, 3].map(|n| [block(n)[12], block(n)[13]]);
    assert_eq!(volumes, [[0x400, 0x400], [0x400, 0x200], [0x100, 0x80], [0x100, 0x400]]);
}

/// What `boot/test.s` did with the VDP and the pads.
fn console_calls_were_right(console: &mut MegaDrive) {
    let ram = |console: &MegaDrive, at: usize| console.ram()[(at & 0xFFFF) / 2];
    // Each part has 18 words
    let part = |console: &MegaDrive, n: usize| -> Vec<u16> {
        (0..18).map(|i| ram(console, 0xFF8300 + 36 * n + 2 * i)).collect()
    };
    let words = [&[0x1234; 2][..], &[0; 2], &[0x1234; 12], &[0; 2]].concat();
    assert_eq!(part(console, 0), words);
    let bytes = [&[0xABAB; 4][..], &[0; 4], &[0xABAB; 8], &[0; 2]].concat();
    assert_eq!(part(console, 1), bytes);
    let mut sent: Vec<u16> = (0x1001..0x1011).collect();
    sent.extend([0; 2]);
    assert_eq!([part(console, 2), part(console, 3)], [sent.clone(), sent]);
    // Two rows of three tiles, with 64 tiles from one to the next
    assert_eq!(part(console, 4)[..4], [0x1001, 0x1002, 0x1003, 0]);
    assert_eq!(part(console, 5)[..4], [0x1004, 0x1005, 0x1006, 0]);
    // The game's program starts at $FFFF0000
    assert_eq!([ram(console, 0xFF87A0), ram(console, 0xFF87A2)], [0xFFFF, 0]);
    // $344 does not exchange anything while the sub CPU is not ready, or is stopped. It sets bits 0
    // and 1 of the console's flag, and clears bit 1 of its copy
    let none = [0xFF8690, 0xFF8692, 0xFF8694, 0xFF8696].map(|at| ram(console, at));
    assert_eq!(none, [0xBEEF, 0x2001, 0x8310, 0xBEEF]);
    // Then it does: 8 words each way, and the sub CPU's flag. Bit 1 of both of the console's is
    // set, and bit 0 of the copy is the other one
    let words =
        |at: usize, first: u16| (0..8).all(|n| ram(console, at + 2 * n) == first + n as u16);
    assert!(words(0xFF8600, 0x2001) && words(0xFF8610, 0x3001) && words(0xFF8620, 0x3001));
    assert!([0x125D, 0x135F].contains(&ram(console, 0xFF8680)));
    assert_eq!(ram(console, 0xFF8682) >> 8, 0x17);
    // A command and its word from $35C. All 8 words are 0 after $344
    let after = [0xFF8684, 0xFF8686, 0xFF8688, 0xFF868A, 0xFF868C].map(|at| ram(console, at));
    assert_eq!(after, [0x33, 0x44, 0, 0, 0]);
    // It waits for the sub CPU's answer to the one before, whichever that is
    let late = [0xFF869C, 0xFF869E].map(|at| ram(console, at).to_be_bytes());
    assert!(late.iter().all(|[before, came]| before ^ came == 2), "{late:X?}");
    assert_eq!(late[0][0] ^ late[1][0], 2);
    // What $308 sets while it waits: games need bit 1, and one needs bit 0. The sub CPU had $344's level 2 without an exchange
    let [waits, flag] = ram(console, 0xFF869A).to_be_bytes();
    assert_eq!([waits, flag & 5], [3, 4]);
    // Two rows of three tiles of one kind
    for row in [0xFF8700, 0xFF8700 + 36] {
        let tiles = [0, 2, 4, 6].map(|n| ram(console, row + n));
        assert_eq!(tiles, [0x2222, 0x2222, 0x2222, 0]);
    }
    // Four colours from the third one on, which are wanted then. No more than 64 are there
    let colours_now = [0x80, 0x82, 0x84, 0x86, 0x88, 0x8A].map(|n| ram(console, 0xFF8700 + n));
    assert_eq!(colours_now[1..5], [0x222, 0x444, 0x666, 0x888]);
    assert_ne!([colours_now[0], colours_now[5]], [0x222, 0x888]);
    assert_eq!(ram(console, 0xFF8790) >> 8, 1);
    let end = [0xFF8792, 0xFF8794, 0xFF8796].map(|at| ram(console, at));
    assert_eq!(end, [0xAAA, 0xCCC, 0xBEEF]);
    // The colours: none are there when it is not wanted, then all 64, and then it is not wanted
    let colours = |console: &MegaDrive, n: usize| -> Vec<u16> {
        (0..64).map(|i| ram(console, 0xFF8400 + 128 * n + 2 * i)).collect()
    };
    let mut colour = 0;
    let expected: Vec<u16> = std::iter::repeat_with(|| {
        colour = (colour + 0x22) & 0xEEE;
        colour
    })
    .take(64)
    .collect();
    assert_ne!(colours(console, 0), expected);
    assert_eq!(colours(console, 1), expected);
    assert_eq!(ram(console, 0xFF801E) >> 8, 0);
    // A step of 4 is still there after that
    assert_eq!([0, 2, 4].map(|n| ram(console, 0xFF8500 + n)), [0x1111, 0, 0x2222]);
    assert!((0..64).all(|n| ram(console, 0xFF8524 + 2 * n) == expected[n]));
    // The copy of the registers: two that were set, and the picture off and on
    let copy = [0xFFFDB4 + 2 * 10, 0xFFFDB4 + 2 * 13, 0xFF8018, 0xFF801A];
    assert_eq!(copy.map(|at| ram(console, at)), [0x8A5A, 0x8D3E, 0x8124, 0x8164]);

    // It waits once for each picture
    let before = [0xFF8004, 0xFF801C].map(|at| ram(console, at));
    for _ in 0..50 {
        console.run_frame([Pad::default(); 2]);
    }
    let after = [0xFF8004, 0xFF801C].map(|at| ram(console, at));
    assert!((49..=51).contains(&(after[0] - before[0])));
    assert!((49..=51).contains(&(after[1] - before[1])), "{before:?} {after:?}");

    // The pads: what is held, and what was not held in the picture before
    let first = Pad { start: true, a: true, up: true, ..Pad::default() };
    let second = Pad { b: true, c: true, right: true, left: true, down: true, ..Pad::default() };
    let pads = |console: &MegaDrive| [0xFFFE20, 0xFFFE22].map(|at| ram(console, at));
    let mut pressed = [0; 2];
    for n in 0..4 {
        console.run_frame([first, second]);
        assert!(n == 0 || pads(console).map(|pad| pad >> 8) == [0xC1, 0x3E]);
        pressed = std::array::from_fn(|i| pressed[i] | pads(console)[i] & 0xFF);
    }
    assert_eq!(pressed, [0xC1, 0x3E]);
    assert_eq!(pads(console), [0xC100, 0x3E00]);
    console.run_frame([Pad::default(); 2]);
    console.run_frame([Pad::default(); 2]);
    assert_eq!(pads(console), [0; 2]);
    // $29C returns the 4-bit peripheral ID ($0D for each connected pad)
    assert_eq!(ram(console, 0xFF8798), 0x0D0D);
}

/// What `boot/test.s` did with saves. It says what each of these is.
fn saves_were_right(console: &mut MegaDrive) {
    for _ in 0..300 {
        if console.prg_ram().unwrap()[0x16100 / 2] == 0xAAAA {
            break;
        }
        console.run_frame([Pad::default(); 2]);
    }
    let prg = console.prg_ram().unwrap();
    assert_eq!(prg[0x16100 / 2], 0xAAAA);
    let (yes, no) = (0, 0xFFFF);
    let said = [
        125, no, yes, yes, yes, 119, yes, no, yes, yes, no, 122, yes, yes, no, yes, yes, yes, yes,
        yes, yes, 120,
    ];
    let mut said = said.to_vec();
    said.extend([yes; 2 + 10]);
    said.extend([113, yes, 114, yes]);
    said.extend((0..10).map(|n| if n == 3 { no } else { yes }));
    said.extend([yes, 14, yes, yes, yes]);
    assert_eq!(prg[0x16000 / 2..][..said.len()], said);
    // What was loaded, from where in the data, and how much of it. Nothing is written after that
    let byte = |at: usize| prg[at / 2].to_be_bytes()[at % 2];
    // 0 does not know the memory, 6 formats it, and 0 does then, with more than 0 in D0. What it
    // has is what it has without a save
    assert_eq!(prg[0x16640 / 2..][..5], [no, yes, 8, yes, 0]);
    let formatted = &backup::formatted()[BACKUP_RAM_LEN - 64..BACKUP_RAM_LEN];
    assert!((0..64).all(|n| byte(0x16600 + n) == formatted[n]));
    let loads = [
        (0x17000, 0x15000, 96),
        (0x17100, 0x15100, 128),
        (0x17300, 0x15300, 32),
        (0x17400, 0x15100, 128),
        (0x17500, 0x15200, 256),
        (0x17700, 0x15300, 32),
        (0x17800, 0x15400, 32),
    ];
    for (to, from, length) in loads {
        assert!((0..length).all(|n| byte(to + n) == byte(from + n)), "{to:X}");
        assert!((length..length + 64).all(|n| byte(to + n) == 0), "{to:X}");
    }
    // Ten files, one after the other, without the one that was deleted
    for n in 0..320 {
        let expected = if n / 32 == 3 { 0 } else { byte(0x15000 + n) };
        assert_eq!(byte(0x18000 + n), expected, "{n}");
    }
    assert!((0..0x800).all(|n| byte(0x50000 + n) == byte(0x15000 + n)));
    assert!((110 * 64..110 * 64 + 64).all(|n| byte(0x50000 + n) == 0));
    // $5F16 D0 = 7 (directory listing): overflow, wildcard + skip, and empty match
    let long = |at: usize| u32::from(prg[at / 2]) << 16 | u32::from(prg[at / 2 + 1]);
    assert_eq!((prg[0x16700 / 2] >> 8, prg[0x16702 / 2], prg[0x16706 / 2]), (0xFF, 0xFFFF, 0));
    assert_eq!((prg[0x16710 / 2] >> 8, prg[0x16712 / 2], long(0x16714)), (0, 0, 0x0002_0002));
    assert_eq!((prg[0x16720 / 2] >> 8, prg[0x16722 / 2], long(0x16724)), (0, 0, 0x0004_0000));
    let mut entries = [0u8; 32];
    for (i, slot) in entries.iter_mut().enumerate() {
        *slot = byte(0x16740 + i);
    }
    assert_eq!(&entries[..16], b"TEST_FILE_8\xFF\x00\x01\x00\x00");
    assert_eq!(&entries[16..32], b"TEST_FILE_9\xFF\x00\x01\x00\x00");
    // The memory says it too, and the app keeps it
    let footer = &console.save()[0x1FC0..0x2000];
    assert_eq!(footer[16..26], [0, 114, 0, 114, 0, 114, 0, 114, 0, 9]);
    assert_eq!(&footer[48..], b"RAM_CARTRIDGE___");
    assert!(console.take_save_written());
}

#[test]
fn our_code_starts_a_disc_and_does_what_games_call() {
    // Its saves are none that it knows, so that it has to format the memory
    let saves = vec![0x5A; backup::LEN];
    let mut console =
        MegaDrive::load_disc(Box::new(Programs(TEST, 3)), Some(&saves), &Settings::default())
            .unwrap();
    for _ in 0..700 {
        console.run_frame([Pad::default(); 2]);
    }

    // The console's program
    let ram = console.ram();
    assert_eq!([ram[0x4000], ram[0x4001]], [0x40, 0x1234]);
    assert_eq!(ram[0x4003] & 0x700, 0);
    assert_eq!(ram[0x4004] & 0x05FF, 0x04FF);
    // Its picture interrupt went on to ours, which told the sub CPU
    assert!((300..700).contains(&ram[0x4002]));

    let prg = console.prg_ram().unwrap();
    let long = |at: usize| u32::from(prg[at / 2]) << 16 | u32::from(prg[at / 2 + 1]);
    // In one block, word RAM is the console's
    assert_eq!(prg[0x14012 / 2] >> 8 & 7, 1);
    // Each of its entries ran, and the main one got to its end
    assert_eq!(prg[0x13000 / 2..][..5], [0x1111, 0x2222, 0x3333, 0x4444, 0x5555]);
    // Sector 20 is at 0:02:20. This CPU reads its time and mode, and then its data
    assert_eq!([long(0x10000), long(0x10004)], [0x0002_2001; 2]);
    assert_eq!([long(0x10008), long(0x1000C)], [0x10810, 0x10008]);
    let data = prg[0x10010 / 2..][..1024].iter();
    assert!(data.eq([0x1414; 1024].iter()));
    // With DMA, only the data
    assert_eq!(long(0x11000), 0x0002_2101);
    let data = &prg[0x20000 / 2..][..1025];
    assert!(data[..1024] == [0x1515; 1024] && data[1024] == 0);
    assert_eq!(prg[0x11004 / 2] >> 8, 0xFF);
    // All of a sector comes when it says too soon that it is done with it
    assert!(prg[0x44000 / 2..][..1024] == [0x3C3C; 1024]);
    assert!(prg[0x46000 / 2..][..1024] == [0x3D3D; 1024]);
    // It skips sector 70 without saying that it is done with it
    assert_eq!([long(0x16320), long(0x16324), long(0x16328)], [0xFFFF, 0x0002_7101, 0x0002_7101]);
    assert!(prg[0x48000 / 2..][..1024] == [0x4747; 1024]);
    // Sectors from 100 on, with all of their data
    for i in 0..12 {
        let time = 100 + LEAD_IN + i;
        let bcd = |n: u32| n / 10 * 16 + n % 10;
        let header = bcd(time / 75) << 16 | bcd(time % 75) << 8 | 1;
        let at = 0x16400 + 12 * i as usize;
        let expected = [header, header, (100 + i) * 0x0101_0101];
        assert_eq!([long(at), long(at + 4), long(at + 8)], expected, "{i}");
    }
    // Looking for a place takes the drive at least 7 of its clocks, and then 6 until it plays
    let pictures = &prg[0x16300 / 2..][..4];
    assert!(pictures.iter().all(|count| (7..30).contains(count)), "{pictures:?}");
    // Reading on from the next sector while the disc plays takes no seek, and gives that sector
    let bcd = |n: u32| n / 10 * 16 + n % 10;
    let time = 32 + LEAD_IN;
    assert_eq!(long(0x16384), bcd(time / 75) << 16 | bcd(time % 75) << 8 | 1);
    assert_eq!(long(0x4B000), 32 * 0x0101_0101);
    assert!(prg[0x16380 / 2] < 7, "{}", prg[0x16380 / 2]);
    // It says so when the drive does not have a command yet
    assert_eq!(prg[0x11006 / 2] >> 8, 0xFF);
    // None is missed, comes twice or is written over, although the disc was faster than the program
    for i in 0..30 {
        let time = 30 + LEAD_IN + i;
        let bcd = |n: u32| n / 10 * 16 + n % 10;
        let expected = bcd(time / 75) << 16 | bcd(time % 75) << 8 | 1;
        let at = 0x12000 + 8 * i as usize;
        assert_eq!([long(at), long(at + 4)], [expected, (30 + i) * 0x0101_0101], "{i}");
    }

    saves_were_right(&mut console);

    // Track 2 starts at 0:44:00, with sound. Track 1 has data, and there is no track 4
    let mut loudest = 0;
    let mut until = |console: &mut MegaDrive, place: usize, mark: u16| {
        for _ in 0..3000 {
            console.run_frame([Pad::default(); 2]);
            let loud = console.sound().iter().map(|sample| sample.unsigned_abs()).max();
            loudest = loud.unwrap_or(0);
            if console.prg_ram().unwrap()[place / 2] == mark {
                return loudest;
            }
        }
        panic!("{mark:X} did not come");
    };
    until(&mut console, 0x14008, 0x6666);
    let prg = console.prg_ram().unwrap();
    assert_eq!([prg[0x7000 + 0x3000], prg[0x7000 + 0x3001]], [0x0044, 0x0002]);
    // It looked for a place at once each time. It was paused at 0:44:00 and at sector 20 (0:02:20)
    assert_eq!([prg[0x1401A / 2], prg[0x1401C / 2]], [0x0808, 0x0808]);
    // The second byte of the state: data plays, is paused and is looked for, and music is looked for
    let second = [0x1F000, 0x1F002, 0x1F004].map(|at| prg[at / 2]);
    // It is 8 while data is looked for, 1 while it plays, and 0 for music
    assert_eq!([second[0], second[1], second[2]], [0x0100, 0x0800, 0x0805]);
    // It is also 5 when the drive is paused after $18
    assert_eq!(prg[0x1F008 / 2] >> 8, 5);
    // Bit 0 of the console's flag is set while $344 waits, keeping bit 1 as the caller left it
    assert_eq!(prg[0x1F006 / 2], 0x43FF);
    assert_eq!(prg[0x1401E / 2] >> 8, 0);
    let places = [0x140C0, 0x140C4].map(|at| [prg[at / 2], prg[at / 2 + 1] >> 8]);
    assert_eq!(places, [[0x0044, 0x00], [0x0002, 0x20]]);
    assert_eq!([prg[0x14004 / 2], prg[0x14006 / 2] >> 8], [0x00FF, 0xFF]);
    assert_eq!(prg[0x14016 / 2] >> 8, 0xFF);
    assert_eq!(prg[0x14006 / 2] & 0xFF, 0x20);
    // It is played again and again, at full volume, and then more quietly
    let full = until(&mut console, 0x1400A, 0x7777);
    let half = until(&mut console, 0x1400C, 0x8888);
    let eighth = until(&mut console, 0x1400E, 0x9999);
    let near = |value: u16, expected: u16| value.abs_diff(expected) < 40;
    assert!(full > 3000, "{full}");
    assert!(near(half, full / 2) && near(eighth, full / 8), "{full} {half} {eighth}");
    let quarter = until(&mut console, 0x14018, 0xBBBB);
    assert!(near(quarter, full / 4), "{full} {quarter}");
    // $14 plays from a time as digits: there, track 2 starts
    until(&mut console, 0x14100, 0xCCCC);
    let prg = console.prg_ram().unwrap();
    assert_eq!(prg[0x14104 / 2] >> 8, 0);
    let block = &prg[0x14120 / 2..][..16];
    assert_eq!(block[0], 0x0100);
    let digits = |byte: u16| u32::from(byte >> 4) * 10 + u32::from(byte & 15);
    let disc = (digits(block[4] >> 8) * 60 + digits(block[4] & 0xFF)) * 75 + digits(block[5] >> 8);
    let start = 3150 + LEAD_IN;
    assert!((start..start + 75).contains(&disc), "{block:X?}");
    blocks_were_right(&console);
    console_calls_were_right(&mut console);
    assert_eq!(console.stopped(), None);
    // The sub CPU had level 2 at each picture, also from the two calls. The tests of $344 send 11 more
    let pictures = console.ram()[0x4002];
    let came = console.prg_ram().unwrap()[0x14010 / 2];
    assert!(pictures > 1000 && pictures.abs_diff(came) < 20, "{pictures} {came}");
    // All but the first 100 went to the handler that it gave to $368
    assert!(pictures - console.ram()[0x4005] < 110);
}

/// What `boot/more.s` did on the console. It says what each of these is.
fn more_of_the_console_was_right(console: &MegaDrive) {
    let ram = |at: usize| console.ram()[(at & 0xFFFF) / 2];
    let long = |at: usize| u32::from(ram(at)) << 16 | u32::from(ram(at + 2));
    // As it starts: its flag ($80), what is protected, whose word RAM is, and that the sub CPU ran
    assert_eq!(ram(0xFF8000), 0x802A);
    assert_eq!(ram(0xFF8002) >> 8 & 7, 1);
    assert_eq!(long(0xFF8004), 0x1FFFF);
    assert_eq!(ram(0xFF8008), 0x4321);
    // $350, $35C and $358
    let slots = [0, 4, 8, 12].map(|n| long(0xFF8010 + n));
    assert_eq!(slots, [0x11_0022, 0x33_0044, 0, 0x55_0066]);

    // Each step of a fade from black, and of one to black. Only its three colours change
    let step =
        |at: usize, n: usize| -> [u16; 6] { std::array::from_fn(|i| ram(at + 12 * n + 2 * i)) };
    let colours = |colour: &dyn Fn(u16) -> u16| {
        let each = |all: u16| {
            [0, 4, 8].iter().map(|shift| colour(all >> shift & 0xE) << shift).sum::<u16>()
        };
        [0x7777, each(0xEEE), each(0xA40), each(0x208), 0x7777]
    };
    for n in 0..10 {
        let dark = 14_u16.saturating_sub(2 * n as u16);
        let now = step(0xFF8030, n);
        assert_eq!(now[..5], colours(&|c| c.saturating_sub(dark)), "{n}");
        assert_eq!(now[5], 0x100, "{n}");
    }
    // $390 leaves A1 pointing at the colours (after the 2-byte header)
    assert_eq!(ram(long(0xFF8020) as usize), 0x0EEE);
    assert_eq!(ram(0xFF800A), 7);
    for n in 0..7 {
        let now = step(0xFF8100, n);
        assert_eq!(now[..5], colours(&|c| c.saturating_sub(2 * (n as u16 + 1))), "{n}");
        assert_eq!(now[5], if n == 6 { 0x1FF } else { 0x100 }, "{n}");
    }

    // The 128 KB backup RAM cartridge starts formatted (carry clear, D1 = 12)
    assert_eq!((ram(0xFF800E) >> 8, long(0xFF8024)), (0, 12));

    // $310 copied its program (rounded down to longwords), and no more, and started it after its first instruction
    assert_eq!(ram(0xFF800C), 0x1234);
    assert_eq!([0xFF9000, 0xFF900C, 0xFF900E, 0xFF9010].map(ram), [0x60FE, 0x5A5A, 0x7C7C, 0]);
}

#[test]
fn our_code_does_more_of_what_games_call() {
    for (region, letter) in
        [(Region::Japan, b'J'), (Region::Americas, b'U'), (Region::Europe, b'E')]
    {
        let settings =
            Settings { region: Some(region), ram_cartridge: true, ..Settings::default() };
        let mut console =
            MegaDrive::load_disc(Box::new(Programs(MORE, 12)), None, &settings).unwrap();
        for _ in 0..1500 {
            if console.prg_ram().unwrap()[0x18020 / 2] == 0xAAAA {
                break;
            }
            console.run_frame([Pad::default(); 2]);
        }
        let prg = console.prg_ram().unwrap();
        let long = |at: usize| u32::from(prg[at / 2]) << 16 | u32::from(prg[at / 2 + 1]);
        assert_eq!(prg[0x18020 / 2], 0xAAAA, "{region:?}");
        // The region's letter, and it could not change its BIOS
        assert_eq!(prg[0x18000 / 2].to_be_bytes(), [letter, 0xFF]);

        // The console's flag was never 0 for its game
        assert_eq!(prg[0x18040 / 2] >> 8, 0);
        // $5F0A sets a jump for each entry, and no more. It keeps A0 and A1, and D0 is 0
        let other = long(0x18114);
        assert_eq!(long(0x18110), 0x18100);
        assert_eq!(long(0x18118), 0);
        let jump = |at: usize| (prg[at / 2], long(at + 2));
        assert_eq!(jump(0x18100), (0x4EF9, other + 0x120));
        assert_eq!(jump(0x18106), (0x4EF9, other + 0x220));
        assert_eq!(long(0x1810C), 0x5555_5555);

        // Data is looked for, without the times of before. It is read, and then the drive is paused
        assert_eq!([prg[0x18002 / 2], prg[0x1800C / 2], prg[0x1800E / 2]], [0x808, 0x101, 0x500]);
        assert_eq!([long(0x18004), long(0x18008), long(0x18014)], [0; 3]);
        // A sector waits as soon as the state says that it reads
        assert_eq!(prg[0x1801C / 2] >> 8, 0, "{region:?}");
        // Level 5 also came after the last sector, and $634 went on with ours each time
        // Without the one after the last sector, there are 16
        assert_eq!(prg[0x18010 / 2], 17);
        // There is no track for data, also after music
        assert_eq!(prg[0x1801A / 2], 0);
        // It is stopped after $02, also after a pause, until something else is asked for
        assert_eq!(prg[0x18012 / 2], 0);
        assert_eq!(prg[0x18018 / 2], 0x0205);
        // The disc's last track, and the track where the drive is, are plain numbers
        assert_eq!(prg[0x18050 / 2], 0x0C0C);
        // That is byte 17 of the drive's state, which games also read without asking where it is
        assert_eq!(long(0x18064), 0x5E80);
        // $5F22 matches D0's low byte, so sign-extended `moveq #$81, d0` ($FFFFFF81) also returns $5E80
        assert_eq!(long(0x18068), 0x5E80);
        // $5F22 $82 writes TOC entries read back by $83 (data bit in frame byte bit 7)
        assert_eq!(prg[0x18070 / 2].to_be_bytes(), [0, 0xFF]);
        assert_eq!(prg[0x18072 / 2] >> 8, 0);
        assert_eq!([long(0x18074), long(0x18078)], [0x0002_2501, 0x0130_5602]);
        // $5F22 $87 and $88 reset the CDC, re-enable level 5 (bit 5 of $FF8033), and clear carry
        assert_eq!(prg[0x1807C / 2] >> 8, 0);
        assert_ne!(prg[0x1807C / 2] & 0x20, 0);
        assert_eq!(prg[0x1807E / 2] >> 8, 0);
        assert_ne!(prg[0x1807E / 2] & 0x20, 0);
        // $5F22 $00 (DRVINIT) clears carry and reports reading-TOC state ($20)
        assert_eq!(prg[0x18080 / 2].to_be_bytes(), [0, 0x20]);
        // $5F22 $90 (SCDSTOP) clears carry, sets D0.b = $40, and clears bit 6 of $FF8033
        assert_eq!(prg[0x18082 / 2].to_be_bytes(), [0, 0x40]);
        assert_eq!(prg[0x18084 / 2] >> 8 & 0x40, 0);
        // $5F22 $93 (SCDPQ) clears carry and returns A1 = $5E8C (status_block + 12)
        assert_eq!(prg[0x18084 / 2] & 0xFF, 0);
        assert_eq!(long(0x18088), 0x5E8C);
        // $5F22 $96 (CDCSETMODE) sets D0.b = $58, D1.w = (D1 & $0F) << 2, and CCR = $09 (N=1, C=1)
        assert_eq!(prg[0x1808C / 2] & 0x1F, 0x09);
        assert_eq!(prg[0x1808E / 2], 0x0058);
        assert_eq!(long(0x18090), 0xFFFF_002C);
        // $5F22 $03 (MSCPAUSEON) during an active $20 read clears carry and lets $8A/$8B deliver the sector;
        // a back-to-back $8B before $8D returns carry set without dropping the second sector (41 -> 00:02:41)
        assert_eq!(prg[0x18094 / 2].to_be_bytes(), [0, 0xFF]);
        assert_eq!(long(0x18098), 0x0002_4001);
        assert_eq!(long(0x1809C), 0x0002_4101);
        // User-mode (SR bit 13 = 0) $5F22 $85/$86 calls succeed without privilege violation
        assert_eq!(prg[0x180A0 / 2], 0);
        assert_eq!(prg[0x180A2 / 2] & 0x2000, 0);
        assert_eq!(prg[0x180A4 / 2], 0x0200);
        // A level 5 that calls ours first cannot take the sector that just came, and the game can
        assert_eq!(prg[0x18052 / 2], 0);
        // Its time and mode are in the drive's state after $8D. Before, they are those of the last
        // sector that our code read when it started
        let taken = [0x18054, 0x18058, 0x1805C].map(long);
        assert_eq!(taken, [0x0002_4001, 0x0002_1501, 0x0002_4001]);
        // In a level 5, what came before a read ended, or another one started, cannot be taken
        assert_eq!(prg[0x18060 / 2], 2);
        more_of_the_console_was_right(&console);
        assert_eq!(console.stopped(), None);
    }
}

#[test]
fn level_2_is_dropped_when_the_sub_cpu_has_it_off() {
    let mut console = MegaDrive::load_disc(made(), None, &Settings::default()).unwrap();
    let mut pending = |on: bool| {
        let cd = console.bus_for_tests().mega_cd.as_mut().unwrap();
        cd.bus.registers.software_interrupt_enabled = on;
        cd.bus.main_write_register::<false>(0xA12000, 0x0101);
        let now = cd.bus.main_read_register::<true>(0xA12000);
        // It also stays when it is turned off after that
        cd.bus.registers.software_interrupt_enabled = false;
        let then = cd.bus.main_read_register::<true>(0xA12000);
        cd.bus.registers.software_interrupt_pending = false;
        [now, then].map(|value| value >> 8 & 1)
    };
    assert_eq!(pending(false), [0, 0]);
    assert_eq!(pending(true), [1, 1]);
}

/// A disc whose console calls $364 and then says so at $FF8000. Its sub CPU counts level 2 at $10000
/// and in $A12020, and does nothing else, or calls $5F22 first.
struct Licence {
    calls: bool,
}

/// How many NOPs come between sending level 2 and looking at $A12020.
const NOPS: usize = 60;

impl Disc for Licence {
    fn tracks(&self) -> Vec<DiscTrack> {
        made().tracks()
    }

    fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
        let time = sector + LEAD_IN;
        let bcd = |n: u32| (n / 10 * 16 + n % 10) as u8;
        bytes.fill(0);
        bytes[12..16].copy_from_slice(&[bcd(time / 4500), bcd(time / 75 % 60), bcd(time % 75), 1]);
        let mut first = vec![0; 16 * 2048];
        first[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
        for (at, long) in [(0x30, 0x200_u32), (0x34, 0x200), (0x40, 0xA00), (0x44, 0x600)] {
            first[at..at + 4].copy_from_slice(&long.to_be_bytes());
        }
        let mut put = |mut at: usize, words: &[u16]| {
            for word in words {
                first[at..at + 2].copy_from_slice(&word.to_be_bytes());
                at += 2;
            }
        };
        let mut console = vec![
            0x4EB9, 0x0000, 0x0364, // JSR $364
            0x33FC, 0x1234, 0x00FF, 0x8000, // MOVE #$1234, $FF8000
            0x46FC, 0x2700, // MOVE #$2700, SR
            0x303C, 0x1388, 0x51C8, 0xFFFE, // MOVE #5000, D0 and DBRA D0 to itself
            0x3239, 0x00A1, 0x2020, // MOVE $A12020, D1
            0x13FC, 0x0001, 0x00A1, 0x2000, // MOVE.B #1, $A12000
        ];
        console.extend([0x4E71; NOPS]);
        console.extend([
            0x3439, 0x00A1, 0x2020, // MOVE $A12020, D2
            0x303C, 0x1388, 0x51C8, 0xFFFE, // As above
            0x3639, 0x00A1, 0x2020, // MOVE $A12020, D3
            0x33C1, 0x00FF, 0x8002, // D1 to D3 go to $FF8002
            0x33C2, 0x00FF, 0x8004, 0x33C3, 0x00FF, 0x8006, 0x60FE, // BRA to itself
        ]);
        put(0x200, &console);
        // The table of entries is at $20: init, main and level 2
        put(0x818, &[0, 0x20]);
        put(0x820, &[0x08, 0x0A, 0x16, 0, 0x4E75]);
        let main = if self.calls {
            [0x303C, 0x0081, 0x4EB9, 0x0000, 0x5F22, 0x60FE] // MOVE #$81, D0, JSR $5F22, BRA
        } else {
            [0x60FE, 0, 0, 0, 0, 0]
        };
        put(0x82A, &main);
        // ADDQ #1 to $10000 and to $FFFF8020, and RTS
        // The end of the program, which does not move with its start
        put(0xFFE, &[0xBEEF]);
        put(0x836, &[0x5279, 0x0001, 0x0000, 0x5278, 0x8020, 0x4E75]);
        if sector < 16 {
            bytes[16..2064].copy_from_slice(&first[sector as usize * 2048..][..2048]);
        }
        true
    }
}

#[test]
fn the_japanese_licence_takes_three_seconds_unless_the_sub_cpu_calls_the_bios() {
    // How many times level 2 came before $364 came back
    let counted = |region, calls| {
        let settings = Settings { region: Some(region), ..Settings::default() };
        let mut console =
            MegaDrive::load_disc(Box::new(Licence { calls }), None, &settings).unwrap();
        for _ in 0..1000 {
            console.run_frame([Pad::default(); 2]);
            if console.ram()[0x4000] == 0x1234 {
                return (console.prg_ram().unwrap()[0x8000], console);
            }
        }
        panic!("$364 did not come back");
    };
    for (region, calls, expected) in [
        (Region::Japan, false, 185..188),
        (Region::Japan, true, 0..10),
        (Region::Americas, false, 0..10),
        (Region::Europe, false, 0..10),
        (Region::Americas, true, 0..10),
    ] {
        let (count, mut console) = counted(region, calls);
        assert!(expected.contains(&count), "{region:?} {calls} {count}");
        assert_eq!(console.prg_ram().unwrap()[0x67FE / 2], 0xBEEF);

        // The sub CPU still runs. The game's level 2 is not at once, and comes
        for _ in 0..10 {
            console.run_frame([Pad::default(); 2]);
        }
        let [before, soon, then] = [1, 2, 3].map(|n| console.ram()[0x4000 + n]);
        assert_eq!([soon, then], [before, before + 1], "{region:?} {calls}");
    }
}

#[test]
fn a_state_with_other_boot_code_is_refused_and_changes_nothing() {
    let load = || MegaDrive::load_disc(made(), None, &Settings::default()).unwrap();
    let mut console = load();
    for _ in 0..5 {
        console.run_frame([Pad::default(); 2]);
    }
    let state = console.save_state();
    let at = state.windows(4).rposition(|tag| tag == b"MCD ").unwrap();
    // After the tag are the version, the length and which code it is
    assert_eq!(state[at + 4..at + 8], [2, 0, 0, 0]);
    let mut other = state.clone();
    other[at + 16] ^= 1;
    let mut first = state.clone();
    first[at + 4] = 1;

    let mut now = load();
    now.run_frame([Pad::default(); 2]);
    let before = now.save_state();
    for wrong in [other, first] {
        let error = now.load_state(&wrong).unwrap_err();
        assert!(error.contains("another version of mdemu's Mega CD code"), "{error}");
        assert!(now.save_state() == before);
    }
    now.load_state(&state).unwrap();
    assert!(now.save_state() == state);
}

#[test]
fn values_that_it_cannot_have_are_found() {
    let valid = |damage: fn(&mut MegaCd)| {
        let mut cd = MegaCd::new(Some(inserted()), TimingMode::Ntsc, false);
        damage(&mut cd);
        cd.is_sane()
    };
    assert!(valid(|_| {}));
    let damages: [fn(&mut MegaCd); 5] = [
        |cd| cd.bus.time.cycles = u64::MAX,
        |cd| cd.bus.time.cycles_left = cd.bus.time.console_clock,
        |cd| cd.sub_cpu_wait = 1 << 20,
        |cd| cd.bus.registers.prg_ram_bank = 4,
        |cd| {
            // The last byte of the drive's state is the high one of its clock
            let mut io = StateIo::save();
            cd.bus.drive.state(&mut io);
            let mut bytes = io.into_bytes();
            *bytes.last_mut().unwrap() = 0xFF;
            cd.bus.drive.state(&mut StateIo::load(bytes));
        },
    ];
    for damage in damages {
        assert!(!valid(damage));
    }
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    MegaCd::new(None, TimingMode::Ntsc, false).state(&mut io);
    assert_eq!(io.shape_hash(), 5647547217278582682);
}

#[test]
fn sub_boot_copy_rounds_up_to_full_sector() {
    struct ShortSubSize;
    impl Disc for ShortSubSize {
        fn tracks(&self) -> Vec<DiscTrack> {
            vec![track(1, false, [0, 0, 300])]
        }
        fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
            let bcd = |n: u32| (n / 10 * 16 + n % 10) as u8;
            let time = sector + LEAD_IN;
            bytes.fill(0);
            bytes[12..16].copy_from_slice(&[
                bcd(time / 4500),
                bcd(time / 75 % 60),
                bcd(time % 75),
                1,
            ]);
            if sector < 16 {
                let mut first = vec![0u8; 16 * 2048];
                first[..16].copy_from_slice(b"SEGADISCSYSTEM  ");
                // Main program at $200 ($4 bytes), Sub program at $1000 with $44 = $061A (< $0628)
                for (at, long) in [(0x30, 0x200_u32), (0x34, 4), (0x40, 0x1000), (0x44, 0x061A)] {
                    first[at..at + 4].copy_from_slice(&long.to_be_bytes());
                }
                first[0x200..0x202].copy_from_slice(&0x60FE_u16.to_be_bytes()); // Main: bra.s .
                // Sub header at $1000 -> loaded at $6000: jump table at +$20 with init/main
                first[0x1018..0x101C].copy_from_slice(&0x20_u32.to_be_bytes());
                // init at +$28 (rts), main at +$2A (bra.s .)
                first[0x1020..0x1026].copy_from_slice(&[0x00, 0x08, 0x00, 0x0A, 0x00, 0x00]);
                first[0x1028..0x102A].copy_from_slice(&0x4E75_u16.to_be_bytes());
                first[0x102A..0x102C].copy_from_slice(&0x60FE_u16.to_be_bytes());
                // Data past $44 ($061A) inside the same $800 sector at +$628 -> $6628
                first[0x1628..0x162C].copy_from_slice(&0xCAFE_BABE_u32.to_be_bytes());
                bytes[16..2064].copy_from_slice(&first[sector as usize * 2048..][..2048]);
            }
            true
        }
    }
    let mut console =
        MegaDrive::load_disc(Box::new(ShortSubSize), None, &Settings::default()).unwrap();
    for _ in 0..120 {
        console.run_frame([Pad::default(); 2]);
    }
    let prg = console.prg_ram().unwrap();
    assert_eq!([prg[0x6628 / 2], prg[0x662A / 2]], [0xCAFE, 0xBABE]);
}

mod late;
