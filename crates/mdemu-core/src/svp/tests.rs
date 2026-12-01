use super::*;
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

    fn word(&mut self) -> u16 {
        self.below(0x10000)
    }

    /// A register that can be written without a jump.
    fn register(&mut self) -> u16 {
        // Those that are external are more likely: the status, and memory
        [1, 2, 3, 4, 5, 7, 8, 8, 8, 9, 10, 11, 11, 12, 14, 15][self.below(16) as usize]
    }

    /// An instruction, without those that jump.
    fn instruction(&mut self, program: &mut Vec<u16>) {
        let (d, s) = (self.register() << 4, self.register());
        let (bank, pointer) = (self.below(2) << 8, self.below(16));
        let alu = [0x2000, 0x6000, 0x8000, 0xA000, 0xC000, 0xE000][self.below(6) as usize];
        let condition = [0x0000, 0x0050, 0x0150, 0x0070, 0x0170][self.below(5) as usize];
        match self.below(32) {
            0..=3 => program.push(d | s),
            4 => program.push(if self.below(2) == 0 { d } else { s }),
            5..=7 => program.push(0x0200 | bank | d | pointer),
            8 => program.push(0x0400 | bank | d | pointer),
            9 => program.push(0x0E00 | self.below(0x200)),
            10 => program.push(0x0A00 | bank | d | pointer),
            11..=12 => program.push(0x0600 | self.below(0x200)),
            13..=14 => program.extend([0x0800 | d, self.word()]),
            15 => program.push(0x1800 | (self.word() & 0x07FF)),
            16 => program.push(0x1200 | bank | d | (pointer & 3)),
            17..=18 => program.push(0x9000 | condition | [2, 3, 6, 7][self.below(4) as usize]),
            19 => program
                .push([0x3700, 0x9700, 0xB700][self.below(3) as usize] | (self.word() & 0x00FF)),
            20..=23 => program.push(alu | s),
            24..=26 => program.push(alu | 0x1800 | self.below(0x100)),
            27 => program.extend([alu | 0x0800, self.word()]),
            28..=29 => program.push(alu | 0x0200 | bank | pointer),
            30 => program.push(alu | 0x0600 | self.below(0x200)),
            _ => program.push(0x4A00 | d),
        }
    }

    /// A chip with a program in its IRAM that goes around in up to three loops.
    fn svp(&mut self) -> Svp {
        let mut svp = Svp::new();
        let mut program = vec![];
        for _ in 0..=self.below(3) {
            let start = program.len() as u16;
            (0..=self.below(7)).for_each(|_| self.instruction(&mut program));
            let condition = [0x0050, 0x0150, 0x0070, 0x0170][self.below(4) as usize];
            program.extend([0x4C00 | condition, start]);
        }
        program.extend([0x4C00, 0]);
        svp.iram[..program.len()].copy_from_slice(&program);
        let registers = &mut svp.registers;
        registers.pc = 0;
        registers.accumulator = u32::from(self.word()) << 16;
        registers.status.write(self.word());
        // Their memory is the DRAM, and some do not move on
        for pm in registers.pm_read.iter_mut().chain(&mut registers.pm_write) {
            pm.initialize(self.below(4), 0x18 | if self.below(2) == 0 { 0 } else { 1 << 11 });
        }
        svp
    }
}

fn state(svp: &mut Svp) -> Vec<u8> {
    let mut io = StateIo::save();
    svp.state(&mut io);
    io.into_bytes()
}

const ROM: &[u16] = &[0x1234; 0x800];

#[test]
fn it_is_the_same_when_it_catches_up_and_passes_waits() {
    let mut random = Random(0x1234_5678_9ABC_DEF1);
    for program in 0..300 {
        let mut svp = random.svp();
        let mut exact = svp.clone();
        for step in 0..30 {
            let at = format!("program {program}, step {step}");
            for _ in 0..=random.below(40) {
                let cycles = u32::from(random.below(40));
                svp.tick(ROM, cycles);
                if !exact.halted {
                    for _ in 0..3 * cycles {
                        if exact.registers.pc == SVP_ENTRY_POINT
                            && !exact.registers.xst.m68k_written
                        {
                            break;
                        }
                        ssp1601::execute_instruction(&mut exact, ROM);
                    }
                }
            }
            // The 68000 does something
            let address = 0x300000 + 2 * u32::from(random.below(8));
            let register = 0xA15000 + 2 * u32::from(random.below(4));
            let value = random.below(16);
            match random.below(7) {
                0 | 1 => {
                    let address = if value & 1 == 0 { address } else { register };
                    let seen = svp.m68k_read(address, ROM);
                    assert_eq!(seen, exact.m68k_read(address, ROM), "{at}");
                }
                2 | 3 => {
                    svp.m68k_write_word(address, value, ROM);
                    exact.m68k_write_word(address, value, ROM);
                }
                4 => {
                    svp.m68k_write_word(register, value, ROM);
                    exact.m68k_write_word(register, value, ROM);
                }
                5 => {
                    svp.m68k_write_byte(address | 1, value as u8, ROM);
                    exact.m68k_write_byte(address | 1, value as u8, ROM);
                }
                _ => {
                    svp.catch_up(ROM);
                    assert!(state(&mut svp) == state(&mut exact), "{at}");
                }
            }
        }
        svp.catch_up(ROM);
        assert!(state(&mut svp) == state(&mut exact), "program {program}");
    }
}

#[test]
fn a_wait_for_the_68000_is_passed_at_once() {
    // ld A, PM0/XST status; andi A, 2; bra z back, and then a jump to itself
    let program = [0x0038, 0xB802, 0x4D50, 0x0000, 0x4C00, 0x0004];
    let mut svp = Svp::new();
    svp.iram[..program.len()].copy_from_slice(&program);
    svp.registers.pc = 0;
    // Each of these would take several seconds
    ssp1601::run(&mut svp, ROM, 4_000_000_000);
    assert!(svp.registers.pc < 4);
    svp.m68k_write_word(0xA15000, 1, ROM);
    ssp1601::run(&mut svp, ROM, 4_000_000_000);
    assert_eq!(svp.registers.pc, 4);
}

#[test]
fn a_state_has_all_of_the_time_that_passed() {
    let mut svp = Random(5).svp();
    let mut other = svp.clone();
    svp.tick(ROM, 100);
    svp.catch_up(ROM);
    let mut saved = StateIo::load(state(&mut svp));
    other.tick(ROM, 1000);
    other.state(&mut saved);
    other.loaded();
    other.catch_up(ROM);
    assert!(state(&mut svp) == state(&mut other));
}

/// This is also checked for overflow, as tests are built with those checks.
#[test]
fn no_instruction_and_no_state_that_is_taken_can_stop_the_core() {
    let mut random = Random(0x5EED_1234_9ABC_DEF1);
    let rom: Vec<u16> = (0..0x10000).map(|_| random.word()).collect();
    for opcode in 0..=u16::MAX {
        let mut svp = Svp::new();
        svp.ram0.fill_with(|| random.word());
        svp.ram1.fill_with(|| random.word());
        (svp.registers.x, svp.registers.y) = (random.word(), random.word());
        svp.registers.accumulator = u32::from(random.word()) << 16 | u32::from(random.word());
        svp.registers.stack.pointer = random.below(STACK_LEN.into()) as u8;
        svp.registers.status.loop_size = random.below(8) as u8;
        svp.registers.ram0_pointers = [0; 3].map(|_: u8| random.word() as u8);
        svp.registers.ram1_pointers = [0; 3].map(|_: u8| random.word() as u8);
        svp.iram[..2].copy_from_slice(&[opcode, random.word()]);
        svp.registers.pc = 0;
        ssp1601::execute_instruction(&mut svp, &rom);
    }

    let mut io = StateIo::save();
    Svp::new().state(&mut io);
    let good = io.into_bytes();
    let mut taken = 0;
    for _ in 0..300 {
        // Its registers come first, and then mostly its memory
        let mut state: Vec<u8> = good.iter().map(|_| random.word() as u8).collect();
        let kept = [0, 40, good.len().min(200)][random.below(3) as usize];
        state[..kept].copy_from_slice(&good[..kept]);
        let mut io = StateIo::load(state);
        let mut svp = Svp::new();
        svp.state(&mut io);
        if io.failed().is_some() || !svp.is_sane() {
            continue;
        }
        taken += 1;
        svp.halted = false;
        for _ in 0..20 {
            svp.tick(&rom, 700);
            svp.m68k_read(0xA15000 + 2 * u32::from(random.below(4)), &rom);
            svp.catch_up(&rom);
        }
    }
    assert!(taken > 20, "{taken} states were taken");
}
