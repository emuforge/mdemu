//! What is done later than it happens, against everything in each step.

use super::inserted;
use crate::mega_cd::cdc::DeviceDestination;
use crate::mega_cd::{Late, MASTER_CLOCK, MegaCd, SUB_CPU_DIVIDER};
use crate::video::TimingMode;
use forge_state::{StateIo, Stateful};

/// Numbers that look random, and are the same each time.
struct Random(u64);

impl Random {
    fn below(&mut self, n: u64) -> u16 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        ((self.0 >> 20) % n) as u16
    }

    fn of<T: Copy>(&mut self, all: &[T]) -> T {
        all[usize::from(self.below(all.len() as u64))]
    }
}

/// All of it in each step, without anything that is late.
fn exact_tick(cd: &mut MegaCd, mclk_cycles: u64) {
    cd.cycles_left += mclk_cycles * MASTER_CLOCK;
    let cycles = cd.cycles_left / cd.console_clock;
    cd.cycles_left %= cd.console_clock;
    let before = cd.cycles / SUB_CPU_DIVIDER;
    cd.cycles += cycles;
    let mut left = cd.cycles / SUB_CPU_DIVIDER - before;
    cd.bus.tick(cycles, left);
    cd.late = Late::new(cd.cycles);

    if cd.bus.word_ram.sub_performed_blocked_access() {
        return;
    }
    while left >= cd.sub_cpu_wait {
        cd.bus.flush_control_writes();
        left -= cd.sub_cpu_wait;
        cd.sub_cpu_wait = cd.sub_cpu.execute_instruction(&mut cd.bus).into();
        if cd.bus.word_ram.sub_performed_blocked_access() {
            return;
        }
    }
    cd.sub_cpu_wait -= left;
}

fn state(cd: &mut MegaCd) -> Vec<u8> {
    let mut io = StateIo::save();
    cd.state(&mut io);
    io.into_bytes()
}

/// Memory that the sub CPU has a program for. A register's address is a short one, at $8000.
fn program(random: &mut Random) -> Vec<u16> {
    // The stack, the start at $200, and a handler at $100 for everything else
    let mut words = vec![0, 0x7000, 0, 0x200];
    words.resize(0x100, 0);
    (2..64).for_each(|vector| words[vector * 2 + 1] = 0x100);
    // It counts, and sometimes has the timer again: addq.w #1,$4000.w; rte
    words[0x80..0x83].copy_from_slice(&[0x5278, 0x4000, 0x4E73]);
    // Which interrupts there are, the timer, and the chip's picture of a few dots
    for (register, value) in [
        (0x8032, random.below(0x80) | 8),
        (0x8030, 1 + random.below(6)),
        (0x8036, 4),
        (0x8062, 1 + random.below(24)),
        (0x8064, 1 + random.below(6)),
    ] {
        words.extend([0x31FC, value, register]);
    }
    words.extend([0x46FC, 0x2000 | (random.below(4) << 8)]);
    let start = words.len();
    for _ in 0..=random.below(5) {
        for _ in 0..random.below(5) {
            let value = random.below(0x100);
            let register = 0x8000 | random.of(&[0x20, 0x22, 0x0E, 0x10, 0x0C, 0x36, 0x58]);
            match random.below(16) {
                // addq.w #1,d1 and $4100.w
                0..=1 => words.push(0x5241),
                2 => words.extend([0x5278, 0x4100]),
                // move.w d1,register.w, and the other way
                3..=4 => words.extend([0x31C1, 0x8020 | (random.below(8) * 2)]),
                5..=6 => words.extend([0x3238, register]),
                // The graphics chip starts, and who has word RAM
                7..=8 => words.extend([0x31FC, value << 2, 0x8066]),
                9..=10 => words.extend([0x31FC, random.below(8), 0x8002]),
                // move.w d1,$80000 and the other way
                11 => words.extend([0x33C1, 0x0008, value & !1]),
                12 => words.extend([0x3239, 0x0008, value & !1]),
                // The PCM chip, the timer, and which interrupts there are
                13 => words.extend([0x13FC, value, 0x000F, 1 + 2 * random.below(9)]),
                14 => words.extend([0x31FC, 1 + random.below(9), 0x8030]),
                _ => words.extend([0x31FC, value & 0x7F | 8, 0x8032]),
            }
        }
        // Waits: for a register or memory, for an interrupt, or for nothing
        let bit = 1 << random.below(4);
        let what = random.of(&[
            0x800E, 0x8010, 0x8010, 0x8012, 0x8002, 0x4000, 0x4000, 0x4200, 0x800C, 0x8036, 0x8058,
            0x8004,
        ]);
        match random.below(10) {
            // move.w what.w,d0; andi.w #bit,d0; beq.s or bne.s back
            0..=4 => {
                let branch = random.of(&[0x67F6, 0x66F6]);
                words.extend([0x3038, what, 0x0240, bit, branch]);
            }
            // The same with a nop, and a jump over the one out of it
            5 => {
                words.extend([0x3038, what, 0x4E71, 0x0240, bit, 0x6602, 0x60F2]);
            }
            // stop #$2000 or more
            6 => words.extend([0x4E72, 0x2000 | (random.below(3) << 8)]),
            // moveq #n,d2; dbra d2 back
            7..=8 => words.extend([0x7400 | random.below(60), 0x51CA, 0xFFFE]),
            _ => {}
        }
    }
    let back = (start as i32 - (words.len() as i32 + 1)) * 2;
    words.extend([0x6000, back as u16]);
    words
}

/// What the console does between two steps. Says what it saw.
fn console(cd: &mut MegaCd, action: u16, value: u16) -> u16 {
    match action {
        0..=3 => cd.write_register::<true>(0xA12010 | u32::from(value & 2), value >> 2),
        4 => cd.write_register::<false>(0xA1200E, value),
        // It sends an interrupt, or also takes the bus, or holds it in reset
        5..=6 => cd.write_register::<true>(0xA12000, 0x0101),
        7 if value & 7 == 0 => cd.write_register::<true>(0xA12000, 0x0000),
        7 => cd.write_register::<true>(0xA12000, 0x0003),
        8..=9 => cd.write_register::<true>(0xA12000, 0x0001),
        10..=11 => cd.write_register::<false>(0xA12003, value & 2),
        12..=13 => return cd.read_register::<true>(0xA12000 + u32::from(value & 0x2E)),
        14 => return cd.read::<true>(0x200000 + u32::from(value)),
        15 => cd.write::<true>(0x200000 + u32::from(value & !1), value),
        // PRG RAM, with the start of its reset and what it waits for
        16 => return cd.read::<true>(0x024000 + u32::from(value & 0x200)),
        17 => cd.write::<true>(0x024200, value),
        // As what starts DMA of a few bytes to what it waits for, or to word RAM
        18 => {
            cd.before_write();
            let to = if value & 1 == 0 { 0b101 } else { 0b111 };
            let cdc = &mut cd.bus.cdc;
            cdc.set_device_destination(DeviceDestination::from_bits(to));
            cdc.set_dma_address(0x4200);
            for (register, value) in [(1, 0x42), (2, 5), (3, 0), (4, value as u8), (5, 0), (6, 0)] {
                cdc.set_register_address(register);
                cdc.write_register(value);
            }
        }
        _ => {}
    }
    0
}

#[test]
fn what_is_late_is_as_if_it_was_done_in_each_step() {
    let mut random = Random(0x0123_4567_89AB_CDEF);
    let (mut waited, mut steps) = (0, 0);
    for number in 0..60 {
        let words = program(&mut random);
        let timing = random.of(&[TimingMode::Ntsc, TimingMode::Pal]);
        let made = || {
            let mut cd = MegaCd::new(Some(inserted()), timing);
            cd.write_register::<true>(0xA12000, 0x0002);
            for (i, &word) in words.iter().enumerate() {
                cd.write::<true>(0x020000 + 2 * i as u32, word);
            }
            // It had what is in its memory when it starts
            cd.write_register::<true>(0xA12000, 0x0000);
            cd
        };
        let (mut cd, mut exact) = (made(), made());
        for at in 0..200 {
            let long = random.below(8) == 0;
            for _ in 0..random.below(if long { 300 } else { 30 }) {
                let cycles = 7 * u64::from(4 + random.below(if long { 170 } else { 20 }));
                cd.tick(cycles);
                exact_tick(&mut exact, cycles);
                steps += 1;
                waited += usize::from(cd.late.wait.is_some());
                // DMA and the app can look at any time, also when nothing catches up
                assert!(cd.prg_ram()[0x2000..0x2200] == exact.prg_ram()[0x2000..0x2200]);
            }
            // At first, it is not held in reset for long
            let action = if at == 0 { 8 } else { random.below(26) };
            let value = random.below(0x400);
            let name = format!("program {number}, {at}: {action} with {value}");
            let seen = [&mut cd, &mut exact].map(|cd| console(cd, action, value));
            assert_eq!(seen[0], seen[1], "{name}");
            if action >= 23 {
                let now = state(&mut cd);
                assert!(now == state(&mut exact), "{name}");
                if action == 25 {
                    // Something else is in it first
                    (0..value).for_each(|_| cd.tick(500));
                    cd.state(&mut StateIo::load(now));
                }
            }
            for cd in [&mut cd, &mut exact] {
                while cd.sound().pop().is_some() {}
            }
        }
        assert!(state(&mut cd) == state(&mut exact), "program {number}");
        assert!(cd.prg_ram() == exact.prg_ram(), "program {number}");
    }
    // It was late often, and also ran often
    assert!(waited * 10 > steps && waited * 10 < steps * 9, "{waited} of {steps} steps");
}
