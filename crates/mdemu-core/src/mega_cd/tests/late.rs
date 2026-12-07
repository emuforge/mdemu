//! What is done later than it happens, against everything in each step.

use super::inserted;
use crate::mega_cd::cdc::DeviceDestination;
use crate::mega_cd::time::Time;
use crate::mega_cd::{MASTER_CLOCK, MegaCd, SUB_CPU_DIVIDER, Waits};
use crate::video::TimingMode;
use forge_state::{StateIo, Stateful};
use std::iter::from_fn;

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
    let Time { console_clock, cycles: before, cycles_left, .. } = cd.bus.time;
    let console = cycles_left + mclk_cycles * MASTER_CLOCK;
    let now = before + console / console_clock;
    let mut left = now / SUB_CPU_DIVIDER - before / SUB_CPU_DIVIDER;
    cd.bus.tick(now - before, left);
    cd.bus.time = Time::new(console_clock, now, console % console_clock);
    (cd.sub_cycles, cd.waits) = (now / SUB_CPU_DIVIDER, Waits::default());

    if cd.bus.word_ram.sub_performed_blocked_access() {
        return;
    }
    while left >= cd.sub_cpu_wait {
        cd.bus.flush_control_writes();
        cd.bus.find_interrupt();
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
            // What the decoder's registers start and stop, and its DMA
            let decoder = random.of(&[0x01, 0x02, 0x04, 0x06, 0x0A, 0x0F]);
            let (part, digit) = (2 * random.below(5), random.below(8) << 8 | random.below(10));
            match random.below(32) {
                // addq.w #1,d1 and $4100.w
                0..=1 => words.push(0x5241),
                2 => words.extend([0x5278, 0x4100]),
                // move.w d1,$C0000 and the other way
                16 => words.extend([0x33C1, 0x000C, value & !1]),
                17 => words.extend([0x3239, 0x000C, value & !1]),
                // The PCM chip with two channels, or where its channels are: move.w $F0020,d1
                18 => {
                    for (register, value) in [(7, 0xC0), (8, 0xFC), (5, value)] {
                        words.extend([0x13FC, value, 0x000F, register * 2 + 1]);
                    }
                }
                19 => words.extend([0x3239, 0x000F, 0x0020 | value & 0xE]),
                // The decoder: its register, where DMA goes to, what it has, and the next word
                20 => words.extend([0x13FC, decoder, 0x000F, 0x8005]),
                21 => words.extend([0x13FC, random.of(&[2, 3, 4, 5, 7]), 0x000F, 0x8004]),
                22..=23 => words.extend([0x13FC, value, 0x000F, 0x8007]),
                24 => words.extend([0x3238, 0x8006]),
                25 => words.extend([0x3238, 0x8008 | (value & 2)]),
                // All of DMA at once: where to ($4200), how it goes on, how long, and its start
                26 => {
                    words.extend([0x31FC, random.of(&[0x0401, 0x0501, 0x0701]), 0x8004]);
                    words.extend([0x31FC, 0x4200 >> 3, 0x800A]);
                    for value in [0x42, value & 0x7F, 0, value, 0, 0] {
                        words.extend([0x13FC, value, 0x000F, 0x8007]);
                    }
                }
                // What the drive has to do, how loud it is, and its reset
                27 => words.extend([0x31FC, digit, 0x8042 + part, 0x31FC, 0x0F0F, 0x804A]),
                28 => words.extend([0x31FC, value << 6, 0x8034, 0x31FC, value & 1, 0x8000]),
                // The stopwatch, and saves: move.b d1,$E0001
                29 => words.extend([0x31C1, 0x800C, 0x13C1, 0x000E, value | 1]),
                // Several of them in one instruction: movem.l d0-d3,$8060.w, and d0-d2 to $8000.w
                // or back from $8008.w
                30 => words.extend([0x48F8, 0x000F, 0x8060 - (value & 8)]),
                31 if value & 1 == 0 => words.extend([0x48F8, 0x0007, 0x8000]),
                31 => words.extend([0x4CF8, 0x0007, 0x8008]),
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
        let count = random.below(64) << random.below(10);
        let what = random.of(&[
            0x4300, 0x800E, 0x8010, 0x8010, 0x8012, 0x8002, 0x4000, 0x4000, 0x4200, 0x800C, 0x8036,
            0x8058, 0x8004,
        ]);
        match random.below(15) {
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
            // move.w #count,d2; dbra d2 back
            7..=8 => words.extend([0x343C, count, 0x51CA, 0xFFFE]),
            // The first one with subroutines: bra.s over this one: move.w what.w,d0; rts, which is
            // called twice: bsr.s; bsr.s; andi.w #bit,d0; beq.s back
            10..=11 => {
                words.extend([0x6006, 0x3038, what, 0x4E75, 0x61F8, 0x61F6, 0x0240, bit, 0x67F6])
            }
            // It writes twice to $4300: move.w #3,$4300.w; move.w what.w,d0; andi.w #bit,d0;
            // move.w d0,$4300.w; beq.s back
            12 => {
                words.extend([0x31FC, 3, 0x4300, 0x3038, what, 0x0240, bit, 0x31C0, 0x4300, 0x67EC])
            }
            // It can only be interrupted in a part of it: move.w #$2700,sr; move.w what.w,d0;
            // andi.w #bit,d0; move.w d0,d2; move.w #$2000,sr; nop; tst.w d2; beq.s back
            13..=14 => words.extend([
                0x46FC, 0x2700, 0x3038, what, 0x0240, bit, 0x3400, 0x46FC, 0x2000, 0x4E71, 0x4A42,
                0x67E8,
            ]),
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
        // Word RAM in both halves, also for DMA
        14 => return cd.read::<true>(0x200000 | u32::from(value) << 8 | u32::from(value)),
        15 => cd.write::<true>(0x200000 | u32::from(value & 0x21) << 12 | 0x3E, value),
        26 => cd.write::<false>(0x200000 + u32::from(value), value),
        27..=28 => {
            let mut open_bus = value;
            let address = 0x200000 | u32::from(value & 0x31) << 12 | u32::from(value & 0xFE);
            return cd.read_word_for_dma(address, &mut open_bus) ^ open_bus;
        }
        // The stopwatch, the decoder's data, and what it does
        29 => return cd.read_register::<true>(0xA1200C),
        30 => return cd.read_register::<true>(0xA12008),
        31 => return cd.read_register::<true>(0xA12004),
        // The reset button
        32 if value < 20 => cd.reset(),
        // PRG RAM, with the start of its reset and what it waits for
        16 => return cd.read::<true>(0x024000 + u32::from(value & 0x300)),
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
    let (mut waited, mut late, mut steps) = (0, 0, 0);
    for number in 0..120 {
        let words = program(&mut random);
        let timing = random.of(&[TimingMode::Ntsc, TimingMode::Pal]);
        let made = || {
            let mut cd = MegaCd::new(Some(inserted()), timing, false);
            cd.write_register::<true>(0xA12000, 0x0002);
            for (i, &word) in words.iter().enumerate() {
                cd.write::<true>(0x020000 + 2 * i as u32, word);
            }
            // It had what is in its memory when it starts
            cd.write_register::<true>(0xA12000, 0x0000);
            cd
        };
        let (mut cd, mut exact) = (made(), made());
        exact.bus.exact.on = true;
        for at in 0..200 {
            let long = random.below(8) == 0;
            for _ in 0..random.below(if long { 300 } else { 30 }) {
                let cycles = 7 * u64::from(4 + random.below(if long { 170 } else { 20 }));
                cd.tick(cycles);
                exact_tick(&mut exact, cycles);
                steps += 1;
                waited += usize::from(cd.waits.cycles.is_some());
                late += usize::from(cd.bus.time.has_steps());
            }
            // At first, it is not held in reset for long
            let action = if at == 0 { 8 } else { random.below(36) };
            let value = random.below(0x400);
            let name = format!("program {number}, {at}: {action} with {value}");
            let seen = [&mut cd, &mut exact].map(|cd| console(cd, action, value));
            assert_eq!(seen[0], seen[1], "{name}");
            if action >= 33 {
                // The app can look when a frame ends
                cd.end_frame();
                assert!(cd.prg_ram()[0x2000..0x2200] == exact.prg_ram()[0x2000..0x2200], "{name}");
                assert!(cd.saves() == exact.saves(), "{name}");
            }
            if (23..26).contains(&action) {
                let now = state(&mut cd);
                assert!(now == state(&mut exact), "{name}");
                if action == 25 {
                    // Something else is in it first
                    (0..value).for_each(|_| cd.tick(500));
                    cd.state(&mut StateIo::load(now));
                }
            }
            if action.is_multiple_of(2) {
                let samples = |cd: &mut MegaCd| from_fn(|| cd.sound().pop()).collect::<Vec<_>>();
                assert_eq!(samples(&mut cd), samples(&mut exact), "{name}");
            }
        }
        assert!(state(&mut cd) == state(&mut exact), "program {number}");
        assert!(cd.prg_ram() == exact.prg_ram(), "program {number}");
    }
    // It waited often, and was late in other steps often
    println!("in {steps} steps, it waited in {waited}, and had others to run in {late}");
    assert!(waited * 10 > steps && late * 10 > steps);
}
