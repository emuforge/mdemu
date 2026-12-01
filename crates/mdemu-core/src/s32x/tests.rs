//! Tests of the 32X, with programs that were written for them.

use crate::cartridge::Cartridge;
use crate::s32x::bus::{Hardware, Sh2Bus};
use crate::s32x::{Sega32X, WhichCpu};
use crate::video::TimingMode;
use crate::{MegaDrive, Pad, Region, Settings};
use forge_state::{StateIo, Stateful};
use md_sh2::{BusInterface, OpSize};

/// A cartridge for a 32X, with this in its header as its checksum. The master writes $12 to the
/// port at $A15128, and the slave $34 to the one after it.
fn rom(checksum: u16) -> Vec<u8> {
    let mut rom = vec![0; 0x2000];
    let mut put = |at: usize, words: &[u16]| {
        for (i, word) in words.iter().enumerate() {
            rom[at + 2 * i..][..2].copy_from_slice(&word.to_be_bytes());
        }
    };
    put(0, &[0x00FF, 0xFF00, 0x0000, 0x0400]);
    put(0x18E, &[checksum]);
    // What to copy, where to, how many bytes, where each SH-2 starts, and its vectors
    put(0x3D4, &[0, 0x1000, 0, 0x0100, 0, 0x0800]);
    put(0x3E0, &[0x0600, 0x0100, 0x0600, 0x0120, 0x0600, 0x0000, 0x0600, 0x0080]);
    for (at, value, port) in [(0x1000, 0x12, 0x4028), (0x1020, 0x34, 0x402A)] {
        // mov.l port, r1 ; mov #value, r0 ; mov.w r0, @r1 ; bra to itself ; nop ; nop ; port
        put(at, &[0xD102, 0xE000 | value, 0x2101, 0xAFFE, 0x0009, 0x0009, 0x2000, port]);
    }
    rom[0x100..0x108].copy_from_slice(b"SEGA 32X");
    rom
}

struct Machine {
    s32x: Sega32X,
    cartridge: Cartridge,
}

impl Machine {
    fn new(checksum: u16) -> Self {
        let cartridge = Cartridge::new(&rom(checksum), None).unwrap();
        let mut machine = Self { s32x: Sega32X::new(TimingMode::Ntsc, true), cartridge };
        // The 68000 turns the adapter on, and lets the SH-2s run
        machine.write(0xA15100, 3);
        machine
    }

    fn run(&mut self, mclk: u64) {
        for _ in 0..mclk / 70 {
            self.s32x.tick(70, 262, &mut self.cartridge);
        }
        self.s32x.catch_up(&mut self.cartridge);
    }

    fn write(&mut self, address: u32, value: u16) {
        self.s32x.m68k_write_register::<true>(address, value, &mut self.cartridge);
    }

    fn port(&mut self, address: u32) -> u32 {
        let mut word = |address| {
            u32::from(self.s32x.m68k_read_register::<true>(address, 0, &mut self.cartridge))
        };
        (word(address) << 16) | word(address + 2)
    }

    /// As the 68000 does when it is done with the checksum.
    fn clear_ports(&mut self) {
        for address in [0xA15128, 0xA1512A, 0xA1512C, 0xA1512E] {
            self.write(address, 0);
        }
    }
}

#[test]
fn the_boot_code_copies_the_game_and_says_so() {
    let mut machine = Machine::new(0xB61C);
    machine.run(100_000);
    assert_eq!(machine.port(0xA15120).to_be_bytes(), *b"M_OK");
    assert_eq!(machine.port(0xA15124).to_be_bytes(), *b"S_OK");
    assert_eq!(machine.port(0xA15128) >> 16, 0xB61C);
    assert_eq!(machine.s32x.sdram()[0x80..0x83], [0xD102, 0xE012, 0x2101]);
}

#[test]
fn without_a_cartridge_the_boot_code_starts_what_a_disc_sent() {
    let cartridge = Cartridge::none(Region::Americas, true);
    let mut machine = Machine { s32x: Sega32X::new(TimingMode::Ntsc, false), cartridge };
    machine.write(0xA15100, 3);
    // As discs do: what is like a cartridge's header, with an address for where to, and the
    // program after it, which is what [`rom`] has
    let mut sent = [0; 0x78 / 2];
    sent[0x14 / 2..][..6].copy_from_slice(&[0, 0, 0x0600, 0x0100, 0, 0x0040]);
    let starts = [0x0600, 0x0100, 0x0600, 0x0120, 0x0600, 0x0000, 0x0600, 0x0080];
    sent[0x20 / 2..][..8].copy_from_slice(&starts);
    let rom = rom(0);
    for (word, pair) in sent[0x38 / 2..].iter_mut().zip(rom[0x1000..].as_chunks::<2>().0) {
        *word = u16::from_be_bytes(*pair);
    }
    for (address, word) in (0x840000..).step_by(2).zip(sent) {
        machine.s32x.m68k_write_memory::<true>(address, word, &mut machine.cartridge);
    }
    // Nothing starts before the disc's program says so
    machine.write(0xA15100, 0x8003);
    machine.run(100_000);
    assert_eq!((machine.port(0xA15120), machine.port(0xA15124)), (0, 0));
    assert_eq!(machine.s32x.sdram()[0x80..0xA0], [0; 0x20]);

    machine.write(0xA15120, u16::from_be_bytes(*b"_C"));
    machine.write(0xA15122, u16::from_be_bytes(*b"D_"));
    machine.run(100_000);
    assert_eq!(machine.port(0xA15120).to_be_bytes(), *b"M_OK");
    assert_eq!(machine.port(0xA15124).to_be_bytes(), *b"S_OK");
    assert_eq!(machine.s32x.sdram()[0x80..0xA0], sent[0x38 / 2..]);
    assert_eq!(machine.port(0xA15128), 0x0012_0034);
    assert!(machine.s32x.master.cache_enabled() && machine.s32x.slave.cache_enabled());
}

#[test]
fn the_game_starts_only_when_the_68000_is_done_with_the_ports() {
    let mut machine = Machine::new(0xB61C);
    machine.run(200_000);
    assert_eq!(machine.port(0xA15128), 0xB61C_0000);
    machine.clear_ports();
    machine.run(20_000);
    assert_eq!(machine.port(0xA15128), 0x0012_0034);
}

#[test]
fn the_68000_can_be_done_with_the_ports_before_the_copy_is() {
    // With a checksum of 0 it does not wait, as that is what is in the port already
    let mut machine = Machine::new(0);
    machine.run(1_500);
    assert_ne!(machine.port(0xA15120).to_be_bytes(), *b"M_OK");
    machine.clear_ports();
    machine.run(100_000);
    assert_eq!(machine.port(0xA15120).to_be_bytes(), *b"M_OK");
    assert_eq!(machine.port(0xA15128), 0x0012_0034);
}

#[test]
fn an_sh2_that_starts_again_has_its_cache_on_and_no_reset_to_handle() {
    let mut machine = Machine::new(1);
    machine.s32x.reset(&mut machine.cartridge);
    machine.write(0xA15100, 1);
    machine.run(1_000);
    machine.write(0xA15100, 3);
    machine.run(100_000);
    let pending = |machine: &Machine| {
        let registers = &machine.s32x.hardware.registers;
        (registers.master_interrupts.reset_pending, registers.slave_interrupts.reset_pending)
    };
    assert_eq!(pending(&machine), (true, true));
    machine.clear_ports();
    machine.run(20_000);
    assert_eq!(pending(&machine), (false, false));
    assert!(machine.s32x.master.cache_enabled() && machine.s32x.slave.cache_enabled());
}

#[test]
fn nothing_runs_until_the_adapter_is_on() {
    let mut machine = Machine::new(0xB61C);
    machine.write(0xA15100, 2);
    machine.run(100_000);
    assert_eq!(machine.port(0xA15120), 0);
    machine.write(0xA15100, 3);
    machine.run(100_000);
    assert_eq!(machine.port(0xA15120).to_be_bytes(), *b"M_OK");
}

#[test]
fn the_68000s_vectors_go_to_the_cartridges_jumps_and_one_can_be_written() {
    let Machine { mut s32x, mut cartridge } = Machine::new(0);
    let mut vector = |s32x: &mut Sega32X, n: u32| {
        let mut word = |at| u32::from(s32x.m68k_read_cartridge::<true>(at, 0, &mut cartridge));
        (word(4 * n) << 16) | word(4 * n + 2)
    };
    // As in Chaotix, where the jumps at $2A2 and $2AE are for the two interrupts
    assert_eq!(vector(&mut s32x, 1), 0x88_0200);
    assert_eq!(vector(&mut s32x, 2), 0x88_0206);
    assert_eq!(vector(&mut s32x, 30), 0x88_02AE);
    assert_eq!(vector(&mut s32x, 28), 0);

    let mut cartridge = Cartridge::new(&rom(0), None).unwrap();
    s32x.m68k_write_cartridge::<true>(0x70, 0x1234, &mut cartridge);
    s32x.m68k_write_cartridge::<true>(0x72, 0x5678, &mut cartridge);
    s32x.m68k_write_cartridge::<false>(0x73, 0x9A, &mut cartridge);
    s32x.m68k_write_cartridge::<true>(0x78, 0xFFFF, &mut cartridge);
    assert_eq!(vector(&mut s32x, 28), 0x1234_569A);
    assert_eq!(vector(&mut s32x, 30), 0x88_02AE);
}

/// Runs a program of the 68000's from $880440, with the adapter on. The cartridge has memory for
/// saves at $200001.
fn run_68000(program: &[u16]) -> MegaDrive {
    let mut rom = rom(0);
    rom[0x1B0..0x1BC].copy_from_slice(b"RA\xF8\x20\x00\x20\x00\x01\x00\x20\x3F\xFF");
    // It turns the adapter on from its memory, as that takes the cartridge away from $400
    let start = [
        0x41F8, 0xF000, // lea $F000.w, a0
        0x20FC, 0x13FC, 0x0001, // move.l #..., (a0)+: move.b #1, $A15101
        0x20FC, 0x00A1, 0x5101, //
        0x20FC, 0x4EF9, 0x0088, // and jmp $880440
        0x20FC, 0x0440, 0x4E71, //
        0x4EF8, 0xF000, // jmp $F000.w
    ];
    for (at, words) in [(0x400, &start[..]), (0x440, program)] {
        for (i, word) in words.iter().enumerate() {
            rom[at + 2 * i..][..2].copy_from_slice(&word.to_be_bytes());
        }
    }
    let mut console = MegaDrive::load(&rom, None, &Settings::default()).unwrap();
    for _ in 0..3 {
        console.run_frame([Pad::default(); 2]);
    }
    console
}

#[test]
fn games_can_call_c0_to_write_with_rv_set() {
    // Without RV, nothing in the cartridge can be reached at its own address
    let console = run_68000(&[
        0x43F9, 0x0020, 0x0001, // lea $200001, a1
        0x12BC, 0x0017, // move.b #$17, (a1)
        0x43F9, 0x0020, 0x0003, // lea $200003, a1
        0x7042, // moveq #$42, d0
        0x4EB8, 0x00C0, // jsr $C0.w
        0x11F9, 0x00A1, 0x5107, 0xE002, // move.b $A15107, $E002.w
        0x31FC, 0x600D, 0xE004, // move.w #$600D, $E004.w
        0x60FE, // bra to itself
    ]);
    assert_eq!(console.save()[1], 0x42);
    assert_ne!(console.save()[0], 0x17);
    let ram = console.ram();
    // RV is clear again, so that the program goes on from the cartridge
    assert_eq!(ram[0x7001] >> 8 & 1, 0);
    assert_eq!(ram[0x7002], 0x600D);
}

#[test]
fn a_game_can_tell_that_there_is_a_32x() {
    let console = run_68000(&[
        0x21F9, 0x00A1, 0x30EC, 0xE000, // move.l $A130EC, $E000.w
        0x60FE, // bra to itself
    ]);
    assert_eq!(console.ram()[0x7000..0x7002], [0x4D41, 0x5253]);
}

#[test]
fn states_have_the_32x_only_when_it_is_there() {
    let load = |rom: &[u8]| MegaDrive::load(rom, None, &Settings::default()).unwrap();
    let mut with = load(&rom(0));
    let mut plain = rom(0);
    plain[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
    plain[0x3E0..0x3F0].fill(0);
    let mut without = load(&plain);
    assert!(with.sdram().is_some() && without.sdram().is_none());

    let (a, b) = (with.save_state(), without.save_state());
    assert_eq!(forge_state::check(&a).unwrap().last(), Some(b"32X "));
    assert_eq!(forge_state::check(&b).unwrap().last(), Some(b"BUS "));
    assert!(with.load_state(&b).is_err() && without.load_state(&a).is_err());
    assert!(with.load_state(&a).is_ok() && without.load_state(&b).is_ok());
}

#[test]
fn values_that_it_cannot_have_are_found() {
    let valid = |damage: fn(&mut Sega32X)| {
        let mut s32x = Sega32X::new(TimingMode::Ntsc, true);
        damage(&mut s32x);
        s32x.is_sane(0, 0)
    };
    assert!(valid(|_| {}));
    let damages: [fn(&mut Sega32X); 5] = [
        |s32x| s32x.global_cycles = 1 << 40,
        |s32x| s32x.slave_cycles = u64::MAX,
        |s32x| s32x.mclk_counter = 7,
        |s32x| s32x.hardware.registers.m68k_rom_bank = 4,
        |s32x| s32x.hardware.pwm.cycle_register = 0x1000,
    ];
    for damage in damages {
        assert!(!valid(damage));
    }
    // It is always where the console's own VDP is
    assert!(!Sega32X::new(TimingMode::Ntsc, true).is_sane(1, 0));
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Sega32X::new(TimingMode::Ntsc, true).state(&mut io);
    assert_eq!(io.shape_hash(), 11819798928704412434);
}

#[test]
fn looking_at_memory_changes_nothing_and_reading_it_always_takes_as_long() {
    let mut s32x = Sega32X::new(TimingMode::Ntsc, true);
    let mut cartridge = Cartridge::new(&rom(0), None).unwrap();
    // Reading the FIFO or the cartridge changes something
    s32x.hardware.registers.dma.rom_to_vram = true;
    for value in 0..8 {
        s32x.hardware.registers.dma.fifo.push(value);
    }
    let bytes = |hardware: &mut Hardware| {
        let mut io = StateIo::save();
        hardware.registers.state(&mut io);
        hardware.pwm.state(&mut io);
        hardware.stalled_on_cartridge_access.state(&mut io);
        io.into_bytes()
    };
    let before = bytes(&mut s32x.hardware);
    let mut looked = 0;
    // Each region and its mirrors, in all 29 bits, and all of the registers
    for high in 0..16 {
        for low in (0x3FF0..0x4410).chain([0, 0x3_FFFC, 0x4_0000]) {
            let address = high << 25 | low;
            let mut bus = Sh2Bus {
                hardware: &mut s32x.hardware,
                cartridge: &mut cartridge,
                other: None,
                which: WhichCpu::Master,
                cycle_counter: 0,
                cycle_limit: 1000,
            };
            if !bus.can_look::<{ OpSize::LONGWORD }>(address & !3) {
                continue;
            }
            looked += 1;
            let value = bus.look::<{ OpSize::LONGWORD }>(address & !3);
            assert_eq!(bus.cycle_counter, 0);
            assert_eq!(bus.read::<{ OpSize::LONGWORD }>(address & !3), value);
            let cycles = std::mem::take(&mut bus.cycle_counter);
            bus.read::<{ OpSize::LONGWORD }>(address & !3);
            assert_eq!(bus.cycle_counter, cycles);
            assert!(bytes(&mut s32x.hardware) == before, "{address:X}");
        }
    }
    assert!(looked > 8000, "{looked}");
}

#[test]
fn a_communication_port_can_be_looked_at_when_the_other_sh2_is_not_behind() {
    let mut s32x = Sega32X::new(TimingMode::Ntsc, true);
    let mut cartridge = Cartridge::new(&rom(0), None).unwrap();
    for (slave_cycles, expected) in [(99, false), (100, true)] {
        s32x.slave_cycles = slave_cycles;
        let bus = Sh2Bus {
            hardware: &mut s32x.hardware,
            cartridge: &mut cartridge,
            other: Some((&mut s32x.slave, &mut s32x.slave_cycles)),
            which: WhichCpu::Master,
            cycle_counter: 0,
            cycle_limit: 100,
        };
        assert_eq!(bus.can_look::<{ OpSize::WORD }>(0x4020), expected);
        assert!(!bus.can_look::<{ OpSize::WORD }>(0x4012));
    }
}

#[test]
fn a_transfer_that_was_stopped_in_the_middle_leaves_the_next_one_in_step() {
    use crate::s32x::registers::DmaFifo;

    for (pushed, popped) in (0..8).flat_map(|pushed| (0..=pushed / 4 * 4).map(move |n| (pushed, n)))
    {
        let mut fifo = DmaFifo::default();
        (0..pushed).for_each(|n| fifo.push(0x1000 + n));
        (0..popped).for_each(|n| assert_eq!(fifo.pop(), 0x1000 + n));
        fifo.clear();
        assert!(fifo.sh2_is_empty() && !fifo.is_full());
        for n in 0..4 {
            assert!(fifo.sh2_is_empty(), "{pushed} {popped}");
            fifo.push(n);
        }
        assert!(!fifo.sh2_is_empty(), "{pushed} {popped}");
        assert_eq!([0; 4].map(|_: u16| fifo.pop()), [0, 1, 2, 3]);
    }
}

#[test]
fn getting_behind_is_the_same_as_running_in_each_step() {
    let mut random = 0x1234_5678_u32;
    let mut below = |end: u32| {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        (random >> 8) % end
    };
    for round in 0..8 {
        let mut behind = Machine::new(0);
        let mut exact = Machine::new(0);
        let mut most_behind = 0;
        for step in 0..40_000 {
            let mclk = 7 * u64::from(4 + below(40));
            let scanlines = if step % 10_000 < 5_000 { 262 } else { 263 };
            behind.s32x.tick(mclk, scanlines, &mut behind.cartridge);
            exact.s32x.tick(mclk, scanlines, &mut exact.cartridge);
            exact.s32x.catch_up(&mut exact.cartridge);
            most_behind = most_behind.max(behind.s32x.pending.len());

            let (event, value) = (below(2_000), below(0x1_0000) as u16);
            let word = 2 * below(0x40);
            let outputs = [&mut behind, &mut exact].map(|Machine { s32x, cartridge }| {
                match event {
                    0..20 => s32x.m68k_read_register::<true>(0xA15100 + word, 0, cartridge),
                    20..24 => s32x.m68k_read_register::<true>(0xA15180 + word % 16, 0, cartridge),
                    24..28 => s32x.m68k_read_memory::<true>(0x840000 + word, 0, cartridge),
                    28..32 => s32x.m68k_read_memory::<true>(0x880000 + word, 0, cartridge),
                    _ => {
                        match event {
                            32..36 => {
                                s32x.m68k_write_memory::<true>(0x840000 + word, value, cartridge);
                            }
                            36..44 => {
                                let address = 0xA15120 + word % 16;
                                s32x.m68k_write_register::<true>(address, value, cartridge);
                            }
                            44..48 => {
                                let address = 0xA15130 + word % 16;
                                s32x.m68k_write_register::<true>(address, value, cartridge);
                            }
                            // Who has the frame buffer, and RV and the DMA to the SH-2s
                            48 => {
                                let value = 3 | value & 0x8000;
                                s32x.m68k_write_register::<true>(0xA15100, value, cartridge);
                            }
                            49 => {
                                let value = value & 7;
                                s32x.m68k_write_register::<true>(0xA15106, value, cartridge);
                            }
                            50 => s32x.reset(cartridge),
                            51 => drop(s32x.sound(cartridge).pop()),
                            _ => {}
                        }
                        0
                    }
                }
            });
            assert_eq!(outputs[0], outputs[1], "round {round}, step {step}");

            if below(1_000) == 0 {
                let states = [&mut behind, &mut exact].map(|Machine { s32x, cartridge }| {
                    s32x.catch_up(cartridge);
                    let mut io = StateIo::save();
                    s32x.state(&mut io);
                    io.into_bytes()
                });
                assert!(states[0] == states[1], "round {round}, step {step}");
                while behind.s32x.sound(&mut behind.cartridge).pop().is_some() {}
                while exact.s32x.sound(&mut exact.cartridge).pop().is_some() {}
            }
        }
        assert!(most_behind > 100, "{most_behind}");
    }
}
