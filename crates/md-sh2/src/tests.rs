//! Tests of the processor with a small memory.

use crate::{BusInterface, OpSize, Sh2};
use forge_state::StateIo;

/// Memory that repeats, and which borrows what it counts, as the 32X's bus does.
struct Memory<'a> {
    bytes: &'a mut [u8; 0x1000],
    cycles: u64,
    limit: u64,
    reset: bool,
}

impl<'a> Memory<'a> {
    fn new(bytes: &'a mut [u8; 0x1000]) -> Self {
        Self { bytes, cycles: 0, limit: u64::MAX, reset: false }
    }
}

impl BusInterface for Memory<'_> {
    fn read<const SIZE: u8>(&mut self, address: u32) -> u32 {
        let at = |i: u32| u32::from(self.bytes[((address + i) & 0xFFF) as usize]);
        match SIZE {
            OpSize::BYTE => at(0),
            OpSize::WORD => (at(0) << 8) | at(1),
            _ => (at(0) << 24) | (at(1) << 16) | (at(2) << 8) | at(3),
        }
    }

    fn read_cache_line(&mut self, address: u32) -> [u16; 8] {
        std::array::from_fn(|i| self.read_word(address + 2 * i as u32))
    }

    fn write<const SIZE: u8>(&mut self, address: u32, value: u32) {
        let length = 1 << SIZE;
        for i in 0..length {
            let byte = (value >> (8 * (length - 1 - i))) as u8;
            self.bytes[((address + i) & 0xFFF) as usize] = byte;
        }
    }

    fn reset(&self) -> bool {
        self.reset
    }

    fn interrupt_level(&self) -> u8 {
        0
    }

    fn dma_request_0(&self) -> bool {
        true
    }

    fn dma_request_1(&self) -> bool {
        true
    }

    fn acknowledge_dreq_1(&mut self) {}

    fn serial_rx(&mut self) -> Option<u8> {
        Some(1)
    }

    fn serial_tx(&mut self, _value: u8) {}

    fn increment_cycle_counter(&mut self, cycles: u64) {
        self.cycles += cycles;
    }

    fn should_stop_execution(&self) -> bool {
        self.cycles >= self.limit
    }

    fn can_look<const SIZE: u8>(&self, _address: u32) -> bool {
        true
    }

    fn look<const SIZE: u8>(&mut self, address: u32) -> u32 {
        self.read::<SIZE>(address)
    }

    fn cycles(&self) -> u64 {
        self.cycles
    }

    fn cycles_left(&self) -> u64 {
        self.limit.saturating_sub(self.cycles)
    }
}

/// Memory with a program at 0x100, and a stack at its end.
fn memory(program: &[u16]) -> [u8; 0x1000] {
    let mut bytes = [0; 0x1000];
    bytes[..8].copy_from_slice(&[0, 0, 1, 0, 0, 0, 0x0F, 0xF0]);
    for (i, word) in program.iter().enumerate() {
        bytes[0x100 + 2 * i..0x102 + 2 * i].copy_from_slice(&word.to_be_bytes());
    }
    bytes
}

#[test]
fn it_starts_at_the_first_vector_with_the_second_as_its_stack() {
    let mut bytes = memory(&[]);
    let mut cpu = Sh2::new();
    cpu.execute(1, &mut Memory::new(&mut bytes));
    assert_eq!(cpu.registers.pc, 0x100);
    assert_eq!(cpu.registers.gpr[15], 0xFF0);
    assert_eq!(cpu.registers.sr.interrupt_mask, 15);
}

#[test]
fn a_branch_runs_the_instruction_after_it_first() {
    // BRA +2, ADD #1,R0 (its delay slot), ADD #2,R0 (skipped), ADD #4,R0
    let mut bytes = memory(&[0xA001, 0x7001, 0x7002, 0x7004]);
    let mut cpu = Sh2::new();
    let mut bus = Memory::new(&mut bytes);
    cpu.execute(1, &mut bus);
    cpu.execute(3, &mut bus);
    assert_eq!(cpu.registers.gpr[0], 5);
}

#[test]
fn a_branch_after_a_branch_does_not_stop_the_emulator() {
    let mut bytes = memory(&[0xA001, 0xA001, 0xA001, 0xA001, 0xA001]);
    let mut cpu = Sh2::new();
    let mut bus = Memory::new(&mut bytes);
    for _ in 0..8 {
        cpu.execute(1, &mut bus);
    }
}

#[test]
fn a_quotient_that_does_not_fit_is_the_nearest_and_sets_the_flag() {
    let mut cpu = Sh2::new();
    cpu.divu.write_register(0xFFFF_FF00, -1_i32 as u32);
    cpu.divu.write_register(0xFFFF_FF04, i32::MIN as u32);
    assert_eq!(cpu.divu.read_register(0xFFFF_FF04), i32::MAX as u32);
    assert!(cpu.divu.overflow_flag);

    // 64 bits, with the lowest dividend
    cpu.divu.write_register(0xFFFF_FF08, 0);
    assert!(!cpu.divu.overflow_flag);
    cpu.divu.write_register(0xFFFF_FF10, 0x8000_0000);
    cpu.divu.write_register(0xFFFF_FF14, 0);
    assert_eq!(cpu.divu.read_register(0xFFFF_FF14), i32::MAX as u32);
    assert!(cpu.divu.overflow_flag);
}

#[test]
fn division_keeps_the_sign_of_the_dividend_in_the_remainder() {
    let mut cpu = Sh2::new();
    cpu.divu.write_register(0xFFFF_FF00, 10);
    cpu.divu.write_register(0xFFFF_FF04, -123_i32 as u32);
    assert_eq!(cpu.divu.read_register(0xFFFF_FF04) as i32, -12);
    assert_eq!(cpu.divu.read_register(0xFFFF_FF10) as i32, -3);
    assert!(!cpu.divu.overflow_flag);
}

#[test]
fn values_that_it_cannot_have_are_found() {
    let valid = Sh2::new();
    assert!(valid.is_sane());
    let damages: [fn(&mut Sh2); 4] = [
        |cpu| cpu.registers.sr.interrupt_mask = 16,
        |cpu| cpu.cache.damage(),
        |cpu| cpu.watchdog_timer.damage(),
        |cpu| cpu.serial.damage(),
    ];
    for damage in damages {
        let mut cpu = valid.clone();
        damage(&mut cpu);
        assert!(!cpu.is_sane());
    }
}

/// Sets up channel 0 to copy two longwords from 0x200 to 0x300, with more bits of its control.
fn copy(control: u32) -> [u8; 0x1000] {
    let mut bytes = memory(&[]);
    bytes[0x200..0x208].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    let mut cpu = Sh2::new();
    let mut bus = Memory::new(&mut bytes);
    cpu.execute(1, &mut bus);
    for (address, value) in [
        (0xFFFF_FF80, 0x200),
        (0xFFFF_FF84, 0x300),
        (0xFFFF_FF88, 2),
        (0xFFFF_FF8C, 0x5A01 | control),
        (0xFFFF_FFB0, 1),
    ] {
        cpu.write_internal_register_longword(address, value, &mut bus);
    }
    cpu.execute(8, &mut bus);
    bytes
}

#[test]
fn dma_copies_memory() {
    assert_eq!(copy(0)[0x300..0x308], [1, 2, 3, 4, 5, 6, 7, 8]);
}

#[test]
fn dma_with_a_single_address_does_nothing_and_does_not_stop_the_emulator() {
    assert_eq!(copy(8)[0x300..0x308], [0; 8]);
}

#[test]
fn no_internal_address_stops_the_emulator() {
    let mut bytes = memory(&[]);
    let mut cpu = Sh2::new();
    let mut bus = Memory::new(&mut bytes);
    for low in 0..0x400 {
        let address = 0xFFFF_FC00 + low;
        for value in [0, 0x5A5A_5A5A, 0xFFFF_FFFF] {
            cpu.write_byte(address, value as u8, &mut bus);
            cpu.write_word(address, value as u16, &mut bus);
            cpu.write_longword(address, value, &mut bus);
        }
        cpu.read_byte(address, &mut bus);
        cpu.read_word(address, &mut bus);
        cpu.read_longword(address, &mut bus);
        cpu.tick_peripherals(1000, &mut bus);
    }
}

#[test]
fn every_opcode_runs_with_any_registers() {
    let mut random = 0x1234_5678_u32;
    let mut next = || {
        random ^= random << 13;
        random ^= random >> 17;
        random ^= random << 5;
        random
    };
    for opcode in 0..=u16::MAX {
        let mut bytes = memory(&[opcode, 0x0009, opcode, 0x0009]);
        let mut cpu = Sh2::new();
        let mut bus = Memory::new(&mut bytes);
        cpu.execute(1, &mut bus);
        for register in &mut cpu.registers.gpr {
            *register = next();
        }
        (cpu.registers.gbr, cpu.registers.pr) = (next(), next());
        (cpu.registers.macl, cpu.registers.mach) = (next(), next());
        cpu.registers.sr = (next() & 0x3F3).into();
        cpu.cache.write_control(next() as u8);
        for _ in 0..4 {
            cpu.execute(2, &mut bus);
            cpu.tick_peripherals(8, &mut bus);
        }
    }
}

#[test]
fn a_savestate_goes_on_as_the_processor_did() {
    // ADD #1,R0 ; BRA to it ; ADD #2,R1 (its delay slot)
    let mut bytes = memory(&[0x7001, 0xAFFD, 0x7102]);
    let mut cpu = Sh2::new();
    let mut bus = Memory::new(&mut bytes);
    cpu.execute(1, &mut bus);
    cpu.cache.write_control(1);
    // It ends between a branch and its delay slot
    cpu.execute(5, &mut bus);
    assert!(cpu.registers.next_op_in_delay_slot);

    let mut io = StateIo::save();
    io.io(&mut cpu);
    let mut loaded = Sh2::new();
    let mut io = StateIo::load(io.into_bytes());
    io.io(&mut loaded);
    assert_eq!(io.failed(), None);

    for cpu in [&mut cpu, &mut loaded] {
        cpu.execute(100, &mut bus);
    }
    assert_eq!(cpu.registers.gpr, loaded.registers.gpr);
    assert_eq!(cpu.registers.pc, loaded.registers.pc);
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    io.io(&mut Sh2::new());
    assert_eq!(io.shape_hash(), 2694286960391154664, "{}", io.shape());
}
