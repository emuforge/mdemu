use super::*;

/// Memory, and the lines. Each port reads as the low byte of its number.
struct Bus {
    memory: Vec<u8>,
    int: InterruptLine,
    nmi: InterruptLine,
    busreq: bool,
    reset: bool,
}

impl Bus {
    fn new(program: &[u8]) -> Self {
        let mut memory = vec![0; 0x10000];
        memory[..program.len()].copy_from_slice(program);
        let line = InterruptLine::High;
        Self { memory, int: line, nmi: line, busreq: false, reset: false }
    }
}

impl BusInterface for Bus {
    fn read_memory(&mut self, address: u16) -> u8 {
        self.memory[usize::from(address)]
    }

    fn write_memory(&mut self, address: u16, value: u8) {
        self.memory[usize::from(address)] = value;
    }

    fn read_io(&mut self, address: u16) -> u8 {
        address as u8
    }

    fn write_io(&mut self, _: u16, _: u8) {}

    fn nmi(&self) -> InterruptLine {
        self.nmi
    }

    fn int(&self) -> InterruptLine {
        self.int
    }

    fn busreq(&self) -> bool {
        self.busreq
    }

    fn reset(&self) -> bool {
        self.reset
    }
}

fn saved(cpu: &mut Z80) -> Vec<u8> {
    let mut io = StateIo::save();
    cpu.state(&mut io);
    io.into_bytes()
}

#[test]
fn ei_takes_effect_after_the_next_instruction() {
    // EI, then NOP
    let mut bus = Bus::new(&[0xFB, 0x00]);
    bus.int = InterruptLine::Low;
    let mut cpu = Z80::new();
    cpu.execute_instruction(&mut bus);
    assert_eq!((cpu.execute_instruction(&mut bus), cpu.pc()), (4, 2));
    assert_eq!((cpu.execute_instruction(&mut bus), cpu.pc()), (13, 0x38));
}

#[test]
fn an_nmi_is_taken_once_when_its_line_goes_low() {
    let mut bus = Bus::new(&[0x00]);
    let mut cpu = Z80::new();
    cpu.execute_instruction(&mut bus);
    bus.nmi = InterruptLine::Low;
    assert_eq!((cpu.execute_instruction(&mut bus), cpu.pc()), (11, 0x66));
    assert_eq!((cpu.execute_instruction(&mut bus), cpu.pc()), (4, 0x67));
}

#[test]
fn it_stops_while_the_bus_is_taken_and_starts_again_after_a_reset() {
    let mut bus = Bus::new(&[0x00, 0x00]);
    let mut cpu = Z80::new();
    cpu.execute_instruction(&mut bus);
    bus.busreq = true;
    cpu.execute_instruction(&mut bus);
    assert_eq!((cpu.stalled(), cpu.pc()), (true, 1));
    bus.reset = true;
    cpu.execute_instruction(&mut bus);
    assert_eq!((cpu.stalled(), cpu.pc()), (false, 0));
}

/// The base subtracts without wrapping, which stops a build that checks for overflow.
#[test]
fn a_block_instruction_that_repeats_can_be_where_addresses_wrap() {
    for second in [0xB0, 0xB1, 0xB2, 0xB3] {
        let mut bus = Bus::new(&[]);
        (bus.memory[0xFFFF], bus.memory[0]) = (0xED, second);
        let mut cpu = Z80::new();
        // A is not what CPIR finds, which is 0.
        cpu.set_registers(Registers {
            pc: 0xFFFF,
            b: 2,
            c: 2,
            h: 0x40,
            d: 0x50,
            ..Registers::new()
        });
        assert_eq!((cpu.execute_instruction(&mut bus), cpu.pc()), (21, 0xFFFF), "ED {second:02X}");
    }
}

#[test]
fn bit_with_an_index_tests_memory_whatever_register_it_names() {
    // BIT 0, (IX + 1), with the register bits of B
    let mut bus = Bus::new(&[0xDD, 0xCB, 0x01, 0x40]);
    bus.memory[0x4001] = 1;
    let mut cpu = Z80::new();
    cpu.set_registers(Registers { ix: 0x4000, b: 0, ..Registers::new() });
    assert_eq!(cpu.execute_instruction(&mut bus), 20);
    assert!(!cpu.registers().f.zero);
}

#[test]
fn neg_retn_and_im_have_opcodes_that_are_not_documented() {
    let run = |second: u8| {
        let mut bus = Bus::new(&[0xED, second]);
        (bus.memory[0x8000], bus.memory[0x8001]) = (0x34, 0x12);
        let mut cpu = Z80::new();
        let mode = InterruptMode::Mode0;
        cpu.set_registers(Registers { a: 1, sp: 0x8000, interrupt_mode: mode, ..Registers::new() });
        let cycles = cpu.execute_instruction(&mut bus);
        (cpu.registers().a, cpu.pc(), cpu.registers().interrupt_mode, cycles)
    };
    for opcode in [0x44, 0x4C, 0x54, 0x5C, 0x64, 0x6C, 0x74, 0x7C] {
        assert_eq!(run(opcode), (0xFF, 2, InterruptMode::Mode0, 8), "NEG as ED {opcode:02X}");
    }
    for opcode in [0x45, 0x55, 0x5D, 0x65, 0x6D, 0x75, 0x7D] {
        assert_eq!(run(opcode), (1, 0x1234, InterruptMode::Mode0, 14), "RETN as ED {opcode:02X}");
    }
    assert_eq!(run(0x76), (1, 2, InterruptMode::Mode1, 8));
    assert_eq!(run(0x7E), (1, 2, InterruptMode::Mode2, 8));
    assert_eq!(run(0x77), (1, 2, InterruptMode::Mode0, 8), "nothing, for 8 cycles");
}

#[test]
fn a_processor_goes_on_from_a_state_as_the_one_that_was_saved() {
    // LD A, 1, then ADD A, A, EXX, INC HL, PUSH HL, DAA, LD (IX + 5), A, and JR to ADD
    let program = [0x3E, 1, 0x87, 0xD9, 0x23, 0xE5, 0x27, 0xDD, 0x77, 5, 0x18, 0xF6];
    let mut bus = Bus::new(&program);
    let mut cpu = Z80::new();
    let start = Registers { sp: 0x8000, ix: 0x4000, ..Registers::new() };
    cpu.set_registers(start);
    for _ in 0..50 {
        cpu.tick(&mut bus);
    }
    let mut io = StateIo::load(saved(&mut cpu));
    let mut other = Z80::new();
    other.state(&mut io);
    assert_eq!(io.failed(), None);
    let mut other_bus = Bus::new(&[]);
    other_bus.memory.clone_from(&bus.memory);
    for _ in 0..1000 {
        cpu.tick(&mut bus);
        other.tick(&mut other_bus);
        assert_eq!(saved(&mut cpu), saved(&mut other));
    }
    assert!(bus.memory == other_bus.memory);
}

/// When this fails, what is in a state changed: give its section a new version, and still read
/// the one before.
#[test]
fn the_layout_of_a_state_is_the_one_of_its_version() {
    let mut io = StateIo::probe();
    Z80::new().state(&mut io);
    assert_eq!(io.shape_hash(), 9358122467957943021, "{}", io.shape());
}
