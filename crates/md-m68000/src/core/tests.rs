use super::*;

/// Memory, and an interrupt that is asked for until it is taken.
struct Bus {
    memory: Vec<u8>,
    interrupt: u8,
    reset: bool,
}

impl Bus {
    /// A program at $1000, with the stack from $8000 down. Each vector leads to 0x2000 and 0x10 for
    /// each number.
    fn new(program: &[u16]) -> Self {
        let mut bus = Self { memory: vec![0; 0x10000], interrupt: 0, reset: false };
        for vector in 2..64 {
            bus.write_long_word(vector * 4, 0x2000 + vector * 0x10);
        }
        bus.write_long_word(0, 0x8000);
        bus.write_long_word(4, 0x1000);
        for (address, &word) in (0x1000..).step_by(2).zip(program) {
            bus.write_word(address, word);
        }
        bus
    }
}

impl BusInterface for Bus {
    fn read_byte(&mut self, address: u32) -> u8 {
        self.memory[address as usize & 0xFFFF]
    }

    fn read_word(&mut self, address: u32) -> u16 {
        u16::from_be_bytes([self.read_byte(address), self.read_byte(address + 1)])
    }

    fn write_byte(&mut self, address: u32, value: u8) {
        self.memory[address as usize & 0xFFFF] = value;
    }

    fn write_word(&mut self, address: u32, value: u16) {
        let [high, low] = value.to_be_bytes();
        self.write_byte(address, high);
        self.write_byte(address + 1, low);
    }

    fn interrupt_level(&self) -> u8 {
        self.interrupt
    }

    fn acknowledge_interrupt(&mut self, _: u8) {
        self.interrupt = 0;
    }

    fn halt(&self) -> bool {
        false
    }

    fn reset(&self) -> bool {
        self.reset
    }
}

fn start(bus: &mut Bus, allow_tas_writes: bool) -> M68000 {
    let mut cpu = M68000::new(allow_tas_writes);
    bus.reset = true;
    assert_eq!(cpu.execute_instruction(bus), RESET_CYCLES);
    bus.reset = false;
    cpu
}

fn saved(cpu: &mut M68000) -> Vec<u8> {
    let mut io = StateIo::save();
    cpu.state(&mut io);
    io.into_bytes()
}

#[test]
fn a_reset_reads_the_stack_pointer_and_where_to_start() {
    let cpu = start(&mut Bus::new(&[0x4E71]), false);
    assert_eq!((cpu.supervisor_stack_pointer(), cpu.pc()), (0x8000, 0x1000));
    assert_eq!((cpu.status_register() >> 8, cpu.next_opcode()), (0x27, 0x4E71));
}

#[test]
fn tas_writes_only_where_it_can() {
    for (allowed, after) in [(false, 0x01), (true, 0x81)] {
        // TAS $3000.w
        let mut bus = Bus::new(&[0x4AF8, 0x3000]);
        bus.memory[0x3000] = 0x01;
        start(&mut bus, allowed).execute_instruction(&mut bus);
        assert_eq!(bus.memory[0x3000], after);
    }
}

#[test]
fn a_word_at_an_odd_address_is_an_address_error() {
    // MOVE.w $3001.w, D0
    let mut bus = Bus::new(&[0x3038, 0x3001]);
    let mut cpu = start(&mut bus, false);
    cpu.execute_instruction(&mut bus);
    assert!(cpu.address_error());
    assert_eq!(cpu.pc(), 0x2000 + ADDRESS_ERROR_VECTOR * 0x10);
}

#[test]
fn reset_is_privileged() {
    // MOVE #$0000, SR, which leaves supervisor mode, then RESET
    let mut bus = Bus::new(&[0x46FC, 0x0000, 0x4E70]);
    let mut cpu = start(&mut bus, false);
    cpu.execute_instruction(&mut bus);
    assert_eq!(cpu.execute_instruction(&mut bus), 34);
    assert_eq!(cpu.pc(), 0x2000 + PRIVILEGE_VIOLATION_VECTOR * 0x10);
    // In supervisor mode it takes its time and goes on.
    let mut bus = Bus::new(&[0x4E70, 0x4E71]);
    let mut cpu = start(&mut bus, false);
    assert_eq!((cpu.execute_instruction(&mut bus), cpu.pc()), (132, 0x1002));
}

/// Its absolute value has no sign, and the result would not fit 32 bits when it is divided by -1.
#[test]
fn the_lowest_long_word_can_be_divided() {
    const LOWEST: u32 = 0x8000_0000;
    for (dividend, divisor, result, flags, cycles) in [
        // An overflow that is found early leaves the register as it was, with N and V
        (LOWEST, 0xFFFF, LOWEST, 0xA, 18),
        (LOWEST, 0x0001, LOWEST, 0xA, 18),
        (LOWEST, 0x8000, LOWEST, 0xA, 18),
        (0x7FFF_FFFF, 0xFFFF, 0x7FFF_FFFF, 0xA, 16),
        // These fit. $8000 has 14 zeros in its upper 15 bits, and $7FFF has one
        (0xFFFF_8000, 0x0001, 0x0000_8000, 0x8, 122 + 4 + 2 * 14),
        (0xFFFF_8001, 0xFFFF, 0x0000_7FFF, 0x0, 122 + 2 + 2),
    ] {
        // DIVS D1, D0
        let mut bus = Bus::new(&[0x81C1, 0x4E71]);
        let mut cpu = start(&mut bus, false);
        cpu.set_data_registers([dividend, divisor, 0, 0, 0, 0, 0, 0]);
        let passed = cpu.execute_instruction(&mut bus);
        let seen = (cpu.data_registers()[0], cpu.status_register() & 0xF, passed);
        assert_eq!(seen, (result, flags, cycles), "{dividend:08X} by {divisor:04X}");
    }
}

#[test]
fn an_interrupt_is_taken_after_the_time_to_notice_it() {
    // MOVE #$2000, SR, then NOP
    let mut bus = Bus::new(&[0x46FC, 0x2000, 0x4E71, 0x4E71]);
    let mut cpu = start(&mut bus, false);
    cpu.execute_instruction(&mut bus);
    bus.interrupt = 6;
    assert_eq!((cpu.execute_instruction(&mut bus), bus.interrupt), (10, 6));
    assert_eq!((cpu.execute_instruction(&mut bus), bus.interrupt), (44, 0));
    assert_eq!((cpu.pc(), cpu.status_register() >> 8), (0x2000 + 30 * 0x10, 0x26));
}

#[test]
fn a_processor_goes_on_from_a_state_as_the_one_that_was_saved() {
    // MOVEQ #1, D0, then ADD.l D0, D1, MULU D1, D0, ROXL.l #1, D0, and back to ADD
    let mut bus = Bus::new(&[0x7001, 0xD280, 0xC0C1, 0xE390, 0x60F8]);
    let mut cpu = start(&mut bus, false);
    for _ in 0..7 {
        cpu.execute_instruction(&mut bus);
    }
    let mut io = StateIo::load(saved(&mut cpu));
    let mut other = M68000::new(false);
    other.state(&mut io);
    assert_eq!(io.failed(), None);
    for _ in 0..100 {
        assert_eq!(cpu.execute_instruction(&mut bus), other.execute_instruction(&mut bus));
        assert_eq!(saved(&mut cpu), saved(&mut other));
    }
}

#[test]
fn a_damaged_state_has_no_interrupt_level_above_7() {
    let mut cpu = M68000::new(false);
    cpu.registers.pending_interrupt_level = Some(0xFF);
    cpu.registers.interrupt_priority_mask = 0xFF;
    let mut io = StateIo::load(saved(&mut cpu));
    cpu.state(&mut io);
    assert_eq!(cpu.registers.pending_interrupt_level, Some(7));
    assert_eq!(cpu.registers.interrupt_priority_mask, 7);
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    M68000::new(false).state(&mut io);
    assert_eq!(io.shape_hash(), 4552836070638935542, "{}", io.shape());
}

/// Numbers that look random, and are always the same.
struct Random(u64);

impl Random {
    fn next(&mut self) -> u32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 32) as u32
    }

    fn one_in(&mut self, n: u32) -> bool {
        self.next().is_multiple_of(n)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Access {
    ReadByte(u32),
    ReadWord(u32, u16),
    WriteByte(u32, u8),
    WriteWord(u32, u16),
    Acknowledge(u8),
}

/// Memory that notes each access, and can give words ahead. What is written is there at once, as
/// on the Mega CD's sub CPU.
struct Noting {
    bus: Bus,
    gives_ahead: bool,
    /// Where the next one of the words is that it gave.
    next: u32,
    accesses: Vec<Access>,
}

impl BusInterface for Noting {
    fn read_byte(&mut self, address: u32) -> u8 {
        self.accesses.push(Access::ReadByte(address));
        self.bus.read_byte(address)
    }

    fn read_word(&mut self, address: u32) -> u16 {
        let word = self.bus.read_word(address);
        self.accesses.push(Access::ReadWord(address, word));
        word
    }

    fn write_byte(&mut self, address: u32, value: u8) {
        self.accesses.push(Access::WriteByte(address, value));
        self.bus.write_byte(address, value);
    }

    fn write_word(&mut self, address: u32, value: u16) {
        self.accesses.push(Access::WriteWord(address, value));
        self.bus.write_word(address, value);
    }

    fn ahead(&mut self, address: u32) -> Option<u64> {
        self.next = address;
        let words = [6, 4, 2, 0].map(|i| self.bus.read_word(address.wrapping_add(i)));
        let all = words.iter().fold(0, |all, &word| all << 16 | u64::from(word));
        (self.gives_ahead && address.is_multiple_of(2)).then_some(all)
    }

    fn reads_ahead(&mut self, word: u16) {
        self.accesses.push(Access::ReadWord(self.next, word));
        self.next = self.next.wrapping_add(2);
    }

    fn interrupt_level(&self) -> u8 {
        self.bus.interrupt
    }

    fn acknowledge_interrupt(&mut self, level: u8) {
        self.accesses.push(Access::Acknowledge(level));
        self.bus.interrupt = 0;
    }

    fn halt(&self) -> bool {
        false
    }

    fn reset(&self) -> bool {
        false
    }
}

/// A processor with random registers, most of them even, and sometimes near its program.
fn random_cpu(random: &mut Random, opcode: u16) -> M68000 {
    let mut cpu = M68000::new(random.one_in(2));
    cpu.set_status_register(random.next() as u16);
    let pc = if random.one_in(50) { random.next() } else { random.next() & !1 };
    let mut any = |_| match random.next() % 8 {
        0 => random.next(),
        1 => random.next() % 64,
        2 | 3 => pc.wrapping_add(random.next() % 16),
        _ => random.next() & !1,
    };
    let (data, address) = ([0; 8].map(&mut any), [0; 7].map(&mut any));
    let (usp, ssp) = (any(0), any(0));
    cpu.set_data_registers(data);
    cpu.set_address_registers(address, usp, ssp);
    let registers = &mut cpu.registers;
    (registers.pc, registers.prefetch) = (pc, opcode);
    registers.last_instruction_was_muldiv = random.one_in(2);
    registers.address_error = random.one_in(2);
    registers.stopped = random.one_in(100);
    registers.pending_interrupt_level = random.one_in(100).then(|| (random.next() & 7) as u8);
    cpu
}

#[test]
fn words_read_together_change_nothing() {
    let mut random = Random(0x2545_F491_4F6C_DD1D);
    let [mut ahead, mut alone] = [true, false].map(|gives_ahead| Noting {
        bus: Bus::new(&[]),
        gives_ahead,
        next: 0,
        accesses: Vec::new(),
    });
    for opcode in (0..8).flat_map(|_| 0..=u16::MAX) {
        if opcode & 0xFFF == 0 {
            ahead.bus.memory.fill_with(|| random.next() as u8);
            alone.bus.memory.clone_from(&ahead.bus.memory);
        }
        let mut cpu = random_cpu(&mut random, opcode);
        let mut other = cpu.clone();
        let interrupt = if random.one_in(20) { random.next() as u8 } else { 0 };
        (ahead.bus.interrupt, alone.bus.interrupt) = (interrupt, interrupt);
        for step in 0..3 {
            let before = other.clone();
            let cycles = other.execute_instruction(&mut alone);
            let now = cpu.execute_instruction(&mut ahead);
            let what = || format!("step {step} of {opcode:04X}, from {before:X?}");
            assert_eq!((now, &cpu), (cycles, &other), "{}", what());
            assert_eq!(ahead.accesses, alone.accesses, "{}", what());
            assert!(cpu.is_same(&other) && saved(&mut cpu) == saved(&mut other));
            ahead.accesses.clear();
            alone.accesses.clear();
        }
    }
    assert_eq!(ahead.bus.memory, alone.bus.memory);
}
