//! Tests that compare what is fast with the exact rules: random programs run on two processors.
//! One uses [`Sh2::run`]. The other runs each slice, looks for each instruction with its tag, runs
//! its function, and looks at interrupts after each one.

use crate::wait::Mode;
use crate::{BusInterface, Sh2};
use forge_state::StateIo;

/// Memory that repeats, and what the rest of a console does.
#[derive(Clone, PartialEq, Debug)]
struct Outside {
    bytes: Vec<u8>,
    level: u8,
    reset: bool,
    request: bool,
    cycles: u64,
    limit: u64,
}

impl Outside {
    const LEN: u32 = 0x4000;
    /// Reading here counts, so it cannot be looked at.
    const COUNTS: u32 = 0x3F00;
    /// Writing here sets the level of the interrupt.
    const LEVEL: u32 = 0x3E00;
}

struct Bus<'a, const EXACT: bool>(&'a mut Outside);

impl<const EXACT: bool> BusInterface for Bus<'_, EXACT> {
    fn read<const SIZE: u8>(&mut self, address: u32) -> u32 {
        self.0.cycles += 1 + u64::from(address >> 13 & 3);
        let start = (address & (Outside::LEN - 1)) as usize & !((1 << SIZE) - 1);
        if start as u32 >= Outside::COUNTS {
            self.0.bytes[start] = self.0.bytes[start].wrapping_add(1);
        }
        self.0.bytes[start..start + (1 << SIZE)]
            .iter()
            .fold(0, |value, &byte| (value << 8) | u32::from(byte))
    }

    fn read_cache_line(&mut self, address: u32) -> [u16; 8] {
        std::array::from_fn(|i| self.read_word(address + 2 * i as u32))
    }

    fn write<const SIZE: u8>(&mut self, address: u32, value: u32) {
        self.0.cycles += 2;
        let start = (address & (Outside::LEN - 1)) as usize & !((1 << SIZE) - 1);
        let length = 1 << SIZE;
        for i in 0..length {
            self.0.bytes[start + i] = (value >> (8 * (length - 1 - i))) as u8;
        }
        if start as u32 & !0xFF == Outside::LEVEL {
            self.0.level = value as u8 & 15;
        }
    }

    fn can_look<const SIZE: u8>(&self, address: u32) -> bool {
        address & (Outside::LEN - 1) < Outside::COUNTS
    }

    fn look<const SIZE: u8>(&mut self, address: u32) -> u32 {
        let cycles = self.0.cycles;
        let value = self.read::<SIZE>(address);
        self.0.cycles = cycles;
        value
    }

    fn reset(&self) -> bool {
        self.0.reset
    }

    fn interrupt_level(&self) -> u8 {
        self.0.level
    }

    fn dma_request_0(&self) -> bool {
        self.0.request
    }

    fn dma_request_1(&self) -> bool {
        self.0.request
    }

    fn acknowledge_dreq_1(&mut self) {
        self.0.request = false;
    }

    fn serial_rx(&mut self) -> Option<u8> {
        None
    }

    fn serial_tx(&mut self, _value: u8) {}

    fn increment_cycle_counter(&mut self, cycles: u64) {
        self.0.cycles += cycles;
    }

    fn should_stop_execution(&self) -> bool {
        self.0.cycles >= self.0.limit
    }

    fn cycles(&self) -> u64 {
        self.0.cycles
    }

    fn cycles_left(&self) -> u64 {
        self.0.limit.saturating_sub(self.0.cycles)
    }

    fn can_pass(&self) -> bool {
        !EXACT
    }

    fn instruction_starts(&mut self, cpu: &mut Sh2) {
        if EXACT {
            cpu.cache.forget_code();
        }
    }

    fn instruction_ended(&mut self, cpu: &mut Sh2, _opcode: u16) {
        if EXACT {
            cpu.look_again = true;
        }
    }
}

fn state(cpu: &mut Sh2) -> Vec<u8> {
    let mut io = StateIo::save();
    io.io(cpu);
    io.into_bytes()
}

struct Random(u32);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        self.0
    }

    fn below(&mut self, end: u32) -> u32 {
        (self.next() >> 8) % end
    }
}

/// Two processors that have to stay the same, with what is outside of each.
struct Both {
    fast: Sh2,
    exact: Sh2,
    outside: [Outside; 2],
    /// How many runs were passed.
    passed: u32,
}

impl Both {
    fn new(mut bytes: Vec<u8>, setup: impl Fn(&mut Sh2, &mut Bus<true>)) -> Self {
        bytes[..8].copy_from_slice(&[0, 0, 4, 0, 0, 0, 0x2F, 0xF0]);
        let mut outside =
            Outside { bytes, level: 0, reset: false, request: false, cycles: 0, limit: 0 };
        let mut cpu = Sh2::new();
        cpu.execute(1, &mut Bus::<true>(&mut outside));
        setup(&mut cpu, &mut Bus(&mut outside));
        Self { fast: cpu.clone(), exact: cpu, outside: [outside.clone(), outside], passed: 0 }
    }

    fn run(&mut self, cycles: u64, slice: u64) {
        let [fast, exact] = &mut self.outside;
        for outside in [&mut *fast, &mut *exact] {
            outside.limit += cycles;
        }
        self.passed += u32::from(self.fast.wait.mode == Mode::Known);
        self.fast.run(slice, &mut Bus::<false>(fast));
        while exact.cycles < exact.limit {
            self.exact.execute(slice, &mut Bus::<true>(exact));
        }
        self.fast.tick_peripherals(cycles, &mut Bus::<false>(fast));
        self.exact.tick_peripherals(cycles, &mut Bus::<true>(exact));
        assert!(self.outside[0] == self.outside[1]);
        assert!(state(&mut self.fast) == state(&mut self.exact));
    }
}

/// Loops that can wait: the first value is the address in R1, and the rest are instructions.
/// Those with two instructions after the branch have a delay slot.
const LOOPS: [&[u32]; 25] = [
    // MOV.L @R1,R0 ; TST R0,R0 ; BT to it
    &[0x0000_0800, 0x6012, 0x2008, 0x89FC],
    &[0x2000_0800, 0x6012, 0x2008, 0x89FC],
    &[0x2000_3F00, 0x6012, 0x2008, 0x89FC],
    &[0xFFFF_FE92, 0x6010, 0x2008, 0x8BFC],
    &[0xC000_0100, 0x6011, 0x2008, 0x89FC],
    // MOV.W @R1,R0 ; CMP/EQ R0,R2 ; BF/S to it ; ADD #0,R3
    &[0x2000_2802, 0x6011, 0x3200, 0x8FFC, 0x7300],
    // The same with NOPs, and with BRA and a slow delay slot: MOV.L @R1,R0
    &[0x0000_0800, 0x0009, 0x0009, 0x6011, 0x0009, 0x3200, 0x8FF9, 0x0009],
    &[0x2000_6800, 0x0009, 0xAFFD, 0x6012],
    // BRA to itself ; NOP
    &[0, 0xAFFE, 0x0009],
    // SLEEP
    &[0, 0x001B],
    // ADD #1,R3 ; ADD #-1,R3 ; BRA ; MOV.B R0,@R1, which is no wait
    &[0x2000_0800, 0x7301, 0x73FF, 0xAFFC, 0x2100],
    // MOV.L @R1,R0 ; MOV.L @R4,R0 (another way of the same entry) ; TST R5,R5 ; BT to it
    &[0x0000_0800, 0x6012, 0x6042, 0x2558, 0x89FB],
    // Loops that count with R3. DT R3 ; BF to it
    &[0, 0x4310, 0x8BFD],
    // NOP ; DT R3 ; BF, and DT R3 ; BF/S ; NOP
    &[0, 0x0009, 0x4310, 0x8BFC],
    &[0, 0x4310, 0x8FFD, 0x0009],
    // ADD #-3,R3 ; CMP/PL R3 ; BT
    &[0, 0x73FD, 0x4315, 0x89FC],
    // CMP/PZ R3 ; BT/S ; ADD #-1,R3
    &[0, 0x4311, 0x8DFD, 0x73FF],
    // ADD #2,R3 ; TST R3,R3 ; CMP/PZ R3 ; BF
    &[0, 0x7302, 0x2338, 0x4311, 0x8BFB],
    // MOV.L @R1,R0 ; TST R0,R0 ; BF out of it ; DT R3 ; BF to the start
    &[0x2000_0800, 0x6012, 0x2008, 0x8B01, 0x4310, 0x8BFA],
    // ADD #5,R3 ; CMP/GE R3,R4 ; BT, and ADD #-1,R3 ; CMP/HS R4,R3 ; BT, and
    // ADD #1,R3 ; ADD #1,R7 ; CMP/EQ R3,R7 ; BF
    &[0, 0x7305, 0x3433, 0x89FC],
    &[0, 0x73FF, 0x3342, 0x89FC],
    &[0, 0x7301, 0x7701, 0x3730, 0x8BFB],
    // These use what counts: ADD R3,R2 ; DT R3 ; BF, and MOV.B @R3,R0 ; DT R3 ; BF, and
    // ADD #-1,R0 ; MOV.B R2,@(R0,R1) ; TST R0,R0 ; BF
    &[0, 0x323C, 0x4310, 0x8BFC],
    &[0, 0x6030, 0x4310, 0x8BFC],
    &[0x0000_0800, 0x70FF, 0x0124, 0x2008, 0x8BFB],
];

#[test]
fn a_wait_that_is_passed_ends_as_one_that_is_run() {
    let mut random = Random(0x1357_9BDF);
    let mut passed = [0; LOOPS.len()];
    for round in 0..8 * LOOPS.len() {
        let (i, code) = (round % LOOPS.len(), LOOPS[round % LOOPS.len()]);
        let mut bytes = vec![0; Outside::LEN as usize];
        // Other instructions, then the loop, and a branch back after it. R3 gets a value with up
        // to 8, 16 or 32 bits and any sign: MOV #,R3 ; SHLL8 R3 or SHLL16 R3 ; ADD #,R3
        let mut program = vec![0x7601_u16; random.below(8) as usize];
        program.push(0xE300 | random.below(256) as u16);
        program.push([0x0009, 0x4318, 0x4328][random.below(3) as usize]);
        program.push(0x7300 | random.below(256) as u16);
        program.extend(code[1..].iter().map(|&word| word as u16));
        let back = program.len() as i32 + 2;
        program.extend([0xA000 | (-back & 0xFFF) as u16, 0x7701]);
        for (at, word) in (0x400..).step_by(2).zip(program) {
            bytes[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
        // Each interrupt goes to RTE ; NOP
        for vector in 64..72 {
            bytes[4 * vector + 2] = 0x03;
        }
        bytes[0x300..0x304].copy_from_slice(&[0x00, 0x2B, 0x00, 0x09]);
        // The code can be read from the cache, or around it
        let around = if random.below(3) == 0 { 0x2000_0000 } else { 0 };
        let control = [0, 1, 1, 9][random.below(4) as usize];
        let mask = [0, 15][random.below(2) as usize];
        let mut both = Both::new(bytes, |cpu, bus| {
            cpu.cache.write_control(control);
            cpu.registers.pc |= around;
            cpu.registers.next_pc |= around;
            cpu.registers.gpr[1] = code[0];
            cpu.registers.gpr[2] = 1;
            cpu.registers.gpr[4] = 0x0000_0C00;
            cpu.registers.sr.interrupt_mask = mask;
            // Channel 1 copies a byte to a part that is not used when it is asked to
            for (address, value) in [
                (0xFFFF_FF90, 0x2000_0900),
                (0xFFFF_FF94, 0x2000_0A00),
                (0xFFFF_FF98, 0xFF_FFFF),
                (0xFFFF_FF9C, 0x0000_0001),
                (0xFFFF_FFB0, 1),
            ] {
                cpu.write_internal_register_longword(address, value, bus);
            }
        });
        let longest = [4, 40, 400][random.below(3) as usize];
        for _ in 0..400 {
            let event = random.below(80);
            let at = (code[0] & (Outside::LEN - 1)) as usize + random.below(4) as usize;
            let value = [0, 0, 1][random.below(3) as usize];
            for outside in &mut both.outside {
                outside.reset = event == 4;
                match event {
                    0 | 1 => outside.bytes[at] = value,
                    2 => outside.level = 6,
                    3 => outside.level = 0,
                    5 => outside.request = true,
                    _ => {}
                }
            }
            if event == 6 {
                let mut io = StateIo::load(state(&mut both.exact));
                io.io(&mut both.fast);
                assert_eq!(io.failed(), None);
            }
            let cycles = 1 + u64::from(random.below(longest));
            both.run(cycles, 50);
        }
        passed[i] += both.passed;
    }
    // Reading at $3F00 counts, the one after it uses a register of the processor, and the one
    // with the byte writes. Others use a register that counts for something else.
    for (i, &passed) in passed.iter().enumerate() {
        assert_eq!(
            passed != 0,
            ![2, 3, 10, 22, 23, 24].contains(&i),
            "loop {i} was passed {passed} times"
        );
    }
}

#[test]
fn random_programs_are_the_same_without_anything_that_is_fast() {
    let mut random = Random(0x2468_ACE1);
    for _ in 0..150 {
        let mut bytes: Vec<u8> = (0..Outside::LEN).map(|_| random.next() as u8).collect();
        // Many stores, loads, writes to SR and short branches
        for at in (0x400..0x3000).step_by(2) {
            let word = match random.below(16) {
                0..=1 => 0x2000 | (random.next() & 0xFF2),
                2..=4 => 0x6000 | (random.next() & 0xFF2),
                5 => 0x400E | (random.next() & 0xF00),
                6 => 0x8900 | (random.next() & 0x1F),
                7 => 0xAF00 | (random.next() & 0xFF),
                8..=12 => 0x7000 | (random.next() & 0xFFF),
                _ => random.next(),
            };
            bytes[at..at + 2].copy_from_slice(&(word as u16).to_be_bytes());
        }
        let control = random.next() as u8 & 0xE9 | 1;
        let registers: [u32; 16] = std::array::from_fn(|_| {
            let region = [0, 0, 0, 1, 2, 3, 6, 6][random.below(8) as usize];
            let value = random.next();
            // Near the code, or near the level of the interrupt
            let near = if value >> 31 == 0 { 0x400 + (value & 0x3FC) } else { 0x3E00 };
            region << 29 | near
        });
        let in_array = random.below(4) == 0;
        let mut both = Both::new(bytes, |cpu, _| {
            cpu.cache.write_control(control);
            cpu.registers.gpr = registers;
            cpu.registers.sr.interrupt_mask = 3;
            if in_array {
                for address in 0..0x400 {
                    let word = (address * 0x9E37_u32).wrapping_mul(0x85EB_CA6B) >> 12;
                    let word = 0x7000 | (word as u16 & 0xFFF);
                    cpu.cache.write_data_array_u16(0xC000_0000 | (address * 2), word);
                }
                cpu.registers.pc = 0xC000_0400;
                cpu.registers.next_pc = 0xC000_0402;
            }
        });
        for _ in 0..200 {
            both.run(1 + u64::from(random.below(60)), 2 + u64::from(random.below(49)));
            if random.below(16) == 0 {
                let level = random.below(16) as u8;
                for outside in &mut both.outside {
                    outside.level = level;
                }
            }
        }
    }
}

#[test]
fn a_short_loop_is_passed_until_the_branch_is_not_taken_or_a_slice_could_stop() {
    // NOP ; DT R3 ; BF to the NOP, and DT R3 ; BF/S to it ; ADD #2,R7
    for (program, cycles) in [([0x0009, 0x4310, 0x8BFC], 5), ([0x4310, 0x8FFD, 0x7702], 4)] {
        for (count, ticks, limit) in [(30, 300, 999), (u32::MAX, 31, 999), (900, 300, 41)] {
            let mut bytes = vec![0; Outside::LEN as usize];
            for (at, word) in (0x400..).step_by(2).zip(program) {
                bytes[at..at + 2].copy_from_slice(&u16::to_be_bytes(word));
            }
            let mut both = Both::new(bytes, |cpu, _| {
                cpu.cache.write_control(1);
                cpu.registers.gpr[3] = count.wrapping_add(1);
            });
            // Until the branch is taken
            let [outside, _] = &mut both.outside;
            outside.limit = 1000;
            let mut bus = Bus::<false>(outside);
            let delayed = u64::from(program[0] != 0x0009);
            both.fast.execute(3 - delayed, &mut bus);
            bus.0.limit = bus.0.cycles + limit;
            let passed = both.fast.pass_short_loop(ticks, &mut bus);
            let most = (u64::from(count) - 1).min(ticks / 3).min((limit - 1) / cycles);
            assert_eq!(passed, 3 * most);
            assert_eq!(both.fast.registers.gpr[3], count - most as u32);
            assert_eq!(both.fast.registers.gpr[7], 2 * (delayed * most) as u32);
        }
    }
}

#[test]
fn each_instruction_that_is_decoded_does_what_its_function_does() {
    let mut random = Random(0x0BAD_CAFE);
    for i in 0..0x3000_u32 {
        // Each of bits 15 to 12 and 7 to 0 three times, with a random register. After it comes a
        // conditional branch, or another random instruction, and so on
        let opcode = ((i & 0xF00) << 4 | (random.next() & 0xF) << 8 | i & 0xFF) as u16;
        let mut bytes: Vec<u8> = (0..Outside::LEN).map(|_| random.next() as u8).collect();
        let start = 0x400 + 2 * random.below(8) as usize;
        let mut program = vec![opcode];
        for _ in 0..6 {
            program.push(match random.below(4) {
                0 => 0x8900 | (random.below(4) << 9 | random.below(32)) as u16,
                1 => 0x0009,
                2 => 0x7000 | (random.next() as u16 & 0xFFF),
                _ => random.next() as u16,
            });
        }
        for (at, word) in (start..).step_by(2).zip(program) {
            bytes[at..at + 2].copy_from_slice(&word.to_be_bytes());
        }
        let registers: [u32; 16] = std::array::from_fn(|_| match random.below(4) {
            0 => random.next(),
            region => ([0, 0, 1, 6][region as usize] << 29) | (0x400 + random.below(0x100)),
        });
        let (pr, gbr, mac) = (random.below(0x800) * 2, 0x400 + random.below(0x80), random.next());
        let (sr, in_array) = (random.next() & 0x3F3, random.below(4) == 0);
        let warm = random.below(2) == 0;
        let mut both = Both::new(bytes.clone(), |cpu, bus| {
            cpu.cache.write_control(1);
            if warm {
                // The code and what is near it are in the cache
                for address in (0x400..0x500).step_by(16) {
                    cpu.read_longword(address, bus);
                }
            }
            cpu.registers.gpr = registers;
            (cpu.registers.pr, cpu.registers.gbr) = (pr, gbr);
            (cpu.registers.mach, cpu.registers.macl) = (mac, mac ^ 0x5555);
            cpu.registers.sr = sr.into();
            let mut pc = start as u32;
            if in_array {
                for (at, pair) in (0xC000_0000..).step_by(2).zip(bytes[..0x1000].as_chunks().0) {
                    cpu.cache.write_data_array_u16(at, u16::from_be_bytes(*pair));
                }
                pc |= 0xC000_0000;
            }
            (cpu.registers.pc, cpu.registers.next_pc) = (pc, pc + 2);
        });
        for _ in 0..4 {
            both.run(1 + u64::from(random.below(10)), 1 + u64::from(random.below(50)));
        }
    }
}
