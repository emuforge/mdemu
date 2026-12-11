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
fn sound_that_waits_for_the_end_of_a_frame_is_the_same() {
    use md_z80::BusInterface as _;

    let (mut each, mut waits) = (start(), start());
    run(&mut each, 0..20);
    run(&mut waits, 0..20);
    let mut seed = 1_u64;
    let mut random = |below: u32| {
        seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
        ((seed >> 33) as u32) % below
    };
    let mut frames = 0;
    each.bus.mixer.start_frame();
    waits.bus.mixer.start_frame();
    while frames < 30 {
        // The Z80 is between the 68000 and everything else. It writes to both chips here, as the
        // 68000 does through the game between these frames
        let cycles = 4 + random(150);
        let write = match random(20) {
            0 => Some((0x7F11, random(256) as u8)),
            1 => Some((0x4000, 0x28 + random(0x90) as u8)),
            2 => Some((0x4001, random(256) as u8)),
            _ => None,
        };
        let effects = [(&mut each, true), (&mut waits, false)].map(|(console, always)| {
            let bus = &mut console.bus;
            let mclk = bus.cycles.record_68k_instruction(0, cycles, false, false, false);
            while bus.cycles.should_tick_z80() {
                bus.cycles.z80_cycle();
            }
            // As while the Z80 runs, the instruction has not passed yet for the PSG
            bus.running_mclk = mclk;
            if let Some((address, value)) = write {
                bus.write_memory(address, value);
            }
            bus.running_mclk = 0;
            let effect = bus.tick_components(cycles, mclk, false);
            if always {
                bus.mix_sound();
            }
            effect
        });
        assert!(effects[0] == effects[1]);
        if effects[0] == VdpTickEffect::FrameComplete {
            frames += 1;
            assert!(each.sound().len() > 1000 && each.sound().iter().any(|&s| s != 0));
            assert!(each.sound() == waits.sound(), "frame {frames}");
            assert!(each.save_state() == waits.save_state(), "frame {frames}");
            assert!(run(&mut each, 0..2) == run(&mut waits, 0..2));
            each.bus.mixer.start_frame();
            waits.bus.mixer.start_frame();
        }
    }
}

#[test]
fn words_that_are_read_together_are_those_that_are_read_one_after_another() {
    use md_m68000::BusInterface as _;

    let bus = &mut start().bus;
    for address in 0..0x10000 {
        bus.memory.write_main::<false>(address, (address.wrapping_mul(0x9E37) >> 8) as u16 & 0xFF);
    }
    let mut found = 0;
    let program = (0..0x2010).chain(0x1F_FFF0..0x20_0010);
    for address in program.chain(0xDF_FFF0..0xE0_0010).chain(0xFE_FFF0..0x100_0010) {
        (bus.open_bus, bus.stirred) = (0x1234, false);
        let Some(words) = bus.ahead(address) else { continue };
        found += 1;
        assert_eq!((bus.open_bus, bus.stirred, address & 1), (0x1234, false, 0));
        for i in 0..4 {
            let word = (words >> (16 * i)) as u16;
            bus.reads_ahead(word);
            assert_eq!(bus.open_bus, word);
            assert_eq!(bus.read_word(address + 2 * i), word, "{address:X}");
            assert_eq!((bus.open_bus, bus.stirred), (word, false));
        }
    }
    assert!(found > 0x8000, "{found}");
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

/// A game that waits in many ways. The 68000 waits for a count of vertical interrupts, for one of
/// horizontal interrupts, with STOP, and for the VDP's status. Then it takes the Z80's bus, and
/// writes a flag. The Z80 waits for that flag, writes R and to the YM2612, and waits with HALT. It has
/// an interrupt of its own.
fn waiting_game() -> Vec<u8> {
    #[rustfmt::skip]
    let program: &[u16] = &[
        0x46FC, 0x2700,                         // MOVE #$2700, SR
        0x41F9, 0x00C0, 0x0004,                 // LEA $C00004, A0
        0x30BC, 0x8014, 0x30BC, 0x8164,         // Both interrupts and the display are on
        0x30BC, 0x8A07, 0x30BC, 0x8C81, 0x30BC, 0x8F02,
        0x33FC, 0x0100, 0x00A1, 0x1200,         // The Z80 gets its program, as in the other game
        0x33FC, 0x0100, 0x00A1, 0x1100,
        0x45F9, 0x0000, 0x1000, 0x47F9, 0x00A0, 0x0000,
        0x323C, 0x004F, 0x16DA, 0x51C9, 0xFFFC,
        0x33FC, 0x0000, 0x00A1, 0x1200,
        0x33FC, 0x0000, 0x00A1, 0x1100,
        0x33FC, 0x0100, 0x00A1, 0x1200,
        0x46FC, 0x2000,                         // MOVE #$2000, SR
        // The loop
        0x3039, 0x00FF, 0x0000,                 // MOVE.w $FF0000, D0
        0xB079, 0x00FF, 0x0000, 0x67F8,         // CMP.w $FF0000, D0, and BEQ back to it
        0x3239, 0x00FF, 0x0002,                 // The same with $FF0002 and D1
        0xB279, 0x00FF, 0x0002, 0x67F8,
        0x4E72, 0x2000,                         // STOP #$2000
        0x13FC, 0x009F, 0x00C0, 0x0011,         // MOVE.b #$9F, $C00011: the PSG
        0x3410, 0x0802, 0x0003, 0x67F8,         // MOVE.w (A0), D2, BTST #3, D2, and BEQ back
        0x33FC, 0x0100, 0x00A1, 0x1100,         // Take the Z80's bus
        0x4E71, 0x4E71,
        0x13FC, 0x0001, 0x00A0, 0x1F00,         // MOVE.b #1, $A01F00
        0x33FC, 0x0000, 0x00A1, 0x1100,
        0x60BE,                                 // BRA to the loop
    ];
    let mut rom = vec![0_u8; 0x2000];
    let mut put = |at: usize, words: &[u16]| {
        for (word, bytes) in words.iter().zip(rom[at..].as_chunks_mut::<2>().0) {
            *bytes = word.to_be_bytes();
        }
    };
    for vector in 2..64 {
        put(vector * 4, &[0x0000, 0x0E00]);
    }
    put(0, &[0x00FF, 0xFE00, 0x0000, 0x0200]);
    put(28 * 4, &[0x0000, 0x0F20]);
    put(30 * 4, &[0x0000, 0x0F00]);
    put(0x200, program);
    put(0xE00, &[0x60FE]);
    put(0xF00, &[0x5279, 0x00FF, 0x0000, 0x4E73]); // ADDQ.w #1, $FF0000, and RTE
    put(0xF20, &[0x5279, 0x00FF, 0x0002, 0x4E73]);
    let z80 = [
        0xF3, 0x31, 0xF0, 0x1F, 0xED, 0x56, 0xFB, // DI, LD SP, IM 1, EI
        0x3A, 0x00, 0x1F, 0xB7, 0x28, 0xFA, // LD A, ($1F00), OR A, and JR Z back to before it
        0xAF, 0x32, 0x00, 0x1F, 0xED, 0x5F, 0x32, 0x02, 0x1F, // The flag is 0, and R at $1F02
        0x3E, 0x2B, 0x32, 0x00, 0x40, 0x76, 0x18, 0xE9, // To the YM2612, HALT, and JR back
    ];
    rom[0x1000..0x1000 + z80.len()].copy_from_slice(&z80);
    // At $38: $1F01 counts the interrupts
    let handler = [0xF5, 0x3A, 0x01, 0x1F, 0x3C, 0x32, 0x01, 0x1F, 0xF1, 0xFB, 0xC9];
    rom[0x1038..0x1038 + handler.len()].copy_from_slice(&handler);
    rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    rom[0x1F0..0x1F3].copy_from_slice(b"JUE");
    rom
}

/// The same, but the Z80 waits for the YM2612: for its timers, for the end of its busy time, and
/// with a loop that only keeps what it reads for a moment. It counts at $1F01, and writes to the YM2612.
fn game_that_waits_for_the_ym2612() -> Vec<u8> {
    let mut rom = waiting_game();
    #[rustfmt::skip]
    let z80 = [
        0xF3, 0x31, 0xF0, 0x1F, 0x21, 0x00, 0x40,       // DI, LD SP, and LD HL, $4000
        0x36, 0x24, 0x23, 0x36, 0xE0, 0x2B,             // Timer A: $24 is $E0
        0x36, 0x26, 0x23, 0x36, 0xF0, 0x2B,             // Timer B: $26 is $F0
        // The loop, at $13
        0x36, 0x27, 0x23, 0x36, 0x3F, 0x2B,             // Both start, and their flags are cleared
        0x7E, 0xE6, 0x80, 0x20, 0xFB,                   // LD A, (HL), AND $80, and JR NZ: busy
        0x7E, 0xE6, 0x01, 0x28, 0xFB,                   // AND $01, and JR Z: timer A
        0xCB, 0x4E, 0x28, 0xFC,                         // BIT 1, (HL), and JR Z: timer B
        0x3A, 0x01, 0x1F, 0x3C, 0x32, 0x01, 0x1F,       // One more at $1F01
        0x36, 0x2A, 0x23, 0x77, 0x2B,                   // It goes to the DAC
        0x18, 0xDE,                                     // JR back to the loop
    ];
    rom[0x1000..0x1050].fill(0);
    rom[0x1000..0x1000 + z80.len()].copy_from_slice(&z80);
    rom
}

#[test]
fn a_z80_that_waits_for_the_ym2612_does_the_same_as_an_exact_one() {
    for region in [Region::Americas, Region::Europe] {
        let game = game_that_waits_for_the_ym2612();
        let settings = Settings { region: Some(region), ..Settings::default() };
        let load = || MegaDrive::load(&game, None, &settings).unwrap();
        let (mut fast, mut exact) = (load(), load());
        exact.bus.exact.on = true;
        for frame in 0..90 {
            fast.run_frame(pads(frame));
            exact.run_frame(pads(frame));
            assert!(fast.sound() == exact.sound());
            assert!(fast.save_state() == exact.save_state(), "frame {frame}");
        }
        let (parked, count) = (fast.waits_passed.1, fast.bus.memory.read_sound(0x1F01));
        assert!(parked > 200 && count > 50, "{parked} {count}");
    }
}

#[test]
fn a_console_that_gets_behind_and_passes_waits_does_the_same_as_an_exact_one() {
    for region in [Region::Americas, Region::Europe] {
        for (game, waits) in [(waiting_game(), true), (game(), false)] {
            let settings = Settings { region: Some(region), ..Settings::default() };
            let load = || MegaDrive::load(&game, None, &settings).unwrap();
            let (mut fast, mut exact) = (load(), load());
            exact.bus.exact.on = true;
            for frame in 0..90 {
                fast.run_frame(pads(frame));
                exact.run_frame(pads(frame));
                assert!(fast.picture() == exact.picture() && fast.sound() == exact.sound());
                assert!(fast.save_state() == exact.save_state(), "frame {frame}");
            }
            assert_eq!(exact.waits_passed, (0, 0));
            if waits {
                let (cpu, z80) = fast.waits_passed;
                assert!(cpu > 100 && z80 > 100, "{cpu} {z80}");
                assert!(fast.ram()[0] > 80 && fast.ram()[1] > 80, "both interrupts came");
                let sound = |address| fast.bus.memory.read_sound(address);
                let (interrupts, r) = (sound(0x1F01), sound(0x1F02));
                assert!(interrupts != 0 && r != 0, "the Z80 ran: {interrupts} {r}");
            }
        }
    }
}
