use super::*;

/// A game for these tests. It draws, starts the Z80 and lets it play the YM2612, and plays the PSG. In a
/// loop it counts, writes to the VDP, and copies memory there. At each frame it counts too, and
/// reads the first controller.
fn game() -> Vec<u8> {
    #[rustfmt::skip]
    let program: &[u16] = &[
        0x46FC, 0x2700,                         // MOVE #$2700, SR
        0x41F9, 0x00C0, 0x0004,                 // LEA $C00004, A0
        0x43F9, 0x00C0, 0x0000,                 // LEA $C00000, A1
        0x30BC, 0x8004, 0x30BC, 0x8174,         // MOVE.w to the VDP's registers: display, VINT, DMA
        0x30BC, 0x8230, 0x30BC, 0x8407, 0x30BC, 0x8578, 0x30BC, 0x8700,
        0x30BC, 0x8B00, 0x30BC, 0x8C81, 0x30BC, 0x8D3F, 0x30BC, 0x8F02, 0x30BC, 0x9001,
        0x20BC, 0xC000, 0x0000,                 // MOVE.l #$C0000000, (A0): write colours
        0x323C, 0x003F,                         // MOVE.w #63, D1
        0x32BC, 0x0E4A, 0x3281,                 // MOVE.w #$0E4A, (A1), then D1
        0x51C9, 0xFFF8,                         // DBF D1, back
        0x33FC, 0x0100, 0x00A1, 0x1200,         // MOVE.w #$100, $A11200: the Z80 is not in reset
        0x33FC, 0x0100, 0x00A1, 0x1100,         // MOVE.w #$100, $A11100: take its bus
        0x45F9, 0x0000, 0x1000,                 // LEA $1000, A2
        0x47F9, 0x00A0, 0x0000,                 // LEA $A00000, A3
        0x323C, 0x003F,                         // MOVE.w #63, D1
        0x16DA, 0x51C9, 0xFFFC,                 // MOVE.b (A2)+, (A3)+, and DBF D1, back
        0x33FC, 0x0000, 0x00A1, 0x1200,         // Reset it, let go of its bus, and start it
        0x33FC, 0x0000, 0x00A1, 0x1100,
        0x33FC, 0x0100, 0x00A1, 0x1200,
        0x13FC, 0x0040, 0x00A1, 0x0009,         // MOVE.b #$40, $A10009: TH is an output
        0x46FC, 0x2300,                         // MOVE #$2300, SR
        // The loop
        0x5280,                                 // ADDQ.l #1, D0
        0x23C0, 0x00FF, 0x0000,                 // MOVE.l D0, $FF0000
        0x20BC, 0x4000, 0x0001,                 // MOVE.l #$40000001, (A0): write video memory
        0x3280, 0x3280,                         // MOVE.w D0, (A1), twice
        0x13C0, 0x00C0, 0x0011,                 // MOVE.b D0, $C00011: the PSG
        0x30BC, 0x9340, 0x30BC, 0x9401,         // Copy $140 words from $FF0000 with DMA
        0x30BC, 0x9500, 0x30BC, 0x9680, 0x30BC, 0x977F,
        0x20BC, 0x4000, 0x0080,
        0x60CC,                                 // BRA to the loop
    ];
    let mut rom = vec![0u8; 0x2000];
    let mut put = |at: usize, words: &[u16]| {
        for (word, bytes) in words.iter().zip(rom[at..].as_chunks_mut::<2>().0) {
            *bytes = word.to_be_bytes();
        }
    };
    // Every exception stops, but the vertical interrupt
    for vector in 2..64 {
        put(vector * 4, &[0x0000, 0x0E00]);
    }
    put(0, &[0x00FF, 0xFE00, 0x0000, 0x0200]);
    put(30 * 4, &[0x0000, 0x0F00]);
    put(0x200, program);
    put(0xE00, &[0x60FE]); // BRA to itself
    // ADDQ.l #1, $FF0004, MOVE.b #$40, $A10003, MOVE.b $A10003, $FF0008, and RTE
    put(0xF00, &[0x52B9, 0x00FF, 0x0004, 0x13FC, 0x0040, 0x00A1, 0x0003]);
    put(0xF0E, &[0x13F9, 0x00A1, 0x0003, 0x00FF, 0x0008, 0x4E73]);
    // The Z80: LD A, $2B and $80 to the YM2612 (its DAC is on), and then $2A and a count for ever
    let z80 = [
        0x3E, 0x2B, 0x32, 0x00, 0x40, 0x3E, 0x80, 0x32, 0x01, 0x40, 0x3E, 0x2A, 0x32, 0x00, 0x40,
        0x04, 0x78, 0x32, 0x01, 0x40, 0x32, 0x00, 0x10, 0x18, 0xF6,
    ];
    rom[0x1000..0x1000 + z80.len()].copy_from_slice(&z80);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8 \0\x20\0\x01\0\x20\x3F\xFF");
    rom[0x1F0..0x1F3].copy_from_slice(b"JUE");
    rom
}

fn start() -> MegaDrive {
    MegaDrive::load(&game(), None, &Settings::default()).unwrap()
}

/// The first controller's buttons in a frame.
fn pads(frame: u32) -> [Pad; 2] {
    let pad = Pad { up: frame.is_multiple_of(3), b: frame.is_multiple_of(5), ..Pad::default() };
    [pad, Pad::default()]
}

fn run(console: &mut MegaDrive, frames: std::ops::Range<u32>) -> Vec<(Vec<Color>, Vec<i16>)> {
    let mut made = Vec::new();
    for frame in frames {
        console.run_frame(pads(frame));
        made.push((console.picture().0.to_vec(), console.sound().to_vec()));
    }
    made
}

#[test]
fn the_game_of_these_tests_does_what_it_should() {
    let mut console = start();
    let made = run(&mut console, 0..60);
    let ram = console.ram();
    assert!(ram[1] > 500, "the loop ran {} times", ram[1]);
    assert!((55..=60).contains(&ram[3]), "{} frames were counted", ram[3]);
    assert!(console.bus.memory.read_sound(0x1000) != 0, "the Z80 ran");
    // The last frame that the game counted has the buttons of one of the last two
    assert!(
        [0x7F & !0x10, 0x7F & !0x01, 0x7F, 0x7F & !0x11].contains(&(ram[4] >> 8)),
        "{:04X}",
        ram[4]
    );
    let (picture, size) = console.picture();
    assert_eq!((size.width, size.height), (320, 224));
    assert!(picture.iter().any(|color| *color != picture[0]), "there is something to see");
    assert!(made[59].1.iter().any(|&sample| sample.unsigned_abs() > 100), "and to hear");
}

#[test]
fn a_second_has_as_much_sound_as_the_rate_says() {
    let mut console = start();
    let made = run(&mut console, 0..300);
    let (samples, per) = console.sound_rate();
    let (frames, frames_per) = console.frame_rate();
    let expected = 300.0 * (frames_per as f64 / frames as f64) * (samples as f64 / per as f64);
    let made: usize = made.iter().map(|(_, sound)| sound.len() / 2).sum();
    // The first frame is shorter, as the console is turned on at the picture's first line
    assert!((made as f64 - expected).abs() < 250.0, "{made} and not {expected}");
}

#[test]
fn two_consoles_do_the_same() {
    let (mut one, mut two) = (start(), start());
    assert!(run(&mut one, 0..30) == run(&mut two, 0..30));
    assert!(one.save_state() == two.save_state());
}

#[test]
fn a_new_console_goes_on_from_a_state_as_the_old_one_does() {
    let mut old = start();
    run(&mut old, 0..20);
    let state = old.save_state();
    let mut new = start();
    run(&mut new, 100..117); // It was doing something else
    new.load_state(&state).unwrap();
    assert!(new.save_state() == state);
    assert!(run(&mut old, 20..50) == run(&mut new, 20..50));
    assert!(old.save_state() == new.save_state());
}

#[test]
fn a_state_that_cannot_be_used_changes_nothing() {
    let mut console = start();
    run(&mut console, 0..10);
    let state = console.save_state();
    run(&mut console, 10..20);
    let now = console.save_state();

    let settings = Settings { region: Some(Region::Europe), ..Settings::default() };
    let other = MegaDrive::load(&game(), None, &settings).unwrap().save_state();
    let mut newer = state.clone();
    newer[4] = 99; // The version of the first section
    let mut short = state.clone();
    short.truncate(state.len() - 1);
    for bad in [&[][..], b"nothing like a state", &short, &newer, &other] {
        assert!(console.load_state(bad).is_err());
        assert!(console.save_state() == now);
    }
}

/// Each damaged state is refused and changes nothing, or it runs. This is also checked for
/// overflow, as tests are built with those checks.
#[test]
fn no_damaged_state_can_stop_the_core() {
    let mut console = start();
    run(&mut console, 0..10);
    let good = console.save_state();
    let picture = console.bus.vdp.frame_buffer().len() * 4;
    // The picture is most of it, and anything can be there. It comes after the console's memory.
    let skipped = 0x12100..0x12100 + picture - 0x400;
    let mut random = 0x1234_5678_9ABC_DEF1_u64;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 7;
        random ^= random << 17;
        random
    };
    let (mut refused, mut ran) = (0, 0);
    for _ in 0..600 {
        let mut bad = good.clone();
        for _ in 0..1 + next() % 3 {
            let mut at = next() as usize % (good.len() - skipped.len());
            if at >= skipped.start {
                at += skipped.len();
            }
            bad[at] = [0, 0xFF, 0x80, next() as u8][next() as usize % 4];
        }
        if console.load_state(&bad).is_ok() {
            ran += 1;
            run(&mut console, 0..2);
            console.load_state(&good).unwrap();
        } else {
            refused += 1;
            assert!(console.save_state() == good, "a refused state changed something");
        }
    }
    assert!(refused > 20 && ran > 20, "{refused} were refused and {ran} ran");
}

#[test]
fn reset_starts_the_game_again_and_keeps_memory() {
    let mut console = start();
    run(&mut console, 0..10);
    let before = console.ram()[3];
    console.reset();
    run(&mut console, 0..10);
    assert!(console.ram()[3] > before, "it went on counting in the same memory");
}

#[test]
fn a_console_from_europe_is_slower() {
    let settings = Settings { region: Some(Region::Europe), ..Settings::default() };
    let console = MegaDrive::load(&game(), None, &settings).unwrap();
    let rate = |console: &MegaDrive| {
        let (frames, per) = console.frame_rate();
        frames as f64 / per as f64
    };
    assert!((rate(&console) - 49.70).abs() < 0.01);
    assert!((rate(&start()) - 59.92).abs() < 0.01);
    assert_eq!((console.region(), start().region()), (Region::Europe, Region::Americas));
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    start().state(&mut io);
    assert_eq!(io.shape_hash(), 9686376557498694508);
}
