//! A function for each kind of operation with each size and each way to address, and which of
//! them each opcode has.
//!
//! They are what [`InstructionExecutor::do_execute`] runs, made again with what is known of the
//! opcode: the size, the condition and both [`AddressingMode`]s are constants, so that their
//! cycles are too, and only which registers it uses is taken from the opcode. They are only for
//! programs whose words were read together ([`BusInterface::ahead`]). What is seldom used has no
//! function of its own, and is run as everything else is.

use crate::BusInterface;
use crate::core::instructions::{
    BranchCondition, Direction, Instruction, ShiftCount, ShiftDirection, table,
};
use crate::core::{
    AddressRegister, AddressingMode, DataRegister, Exception, ExecuteResult, InstructionExecutor,
    M68000, OpSize,
};
use std::sync::LazyLock;

/// Runs an instruction whose opcode was read before, with the four words after it.
type Handler<B> = fn(&mut M68000, &mut B, u16, u64) -> u32;

// How an operand is addressed, in the order of the opcodes' bits, and what is only in the opcode
const DATA: u8 = 0;
const ADDRESS: u8 = 1;
const POSTINCREMENT: u8 = 3;
const IMMEDIATE: u8 = 11;
const QUICK: u8 = 12;

// Sizes
const BYTE: u8 = 0;
const WORD: u8 = 1;
const LONG: u8 = 2;

// Operations of two operands, or of one
const ADD: u8 = 0;
const SUBTRACT: u8 = 1;
const COMPARE: u8 = 2;
const AND: u8 = 3;
const OR: u8 = 4;
const EXCLUSIVE_OR: u8 = 5;

const TEST: u8 = 0;
const CLEAR: u8 = 1;
const NEGATE: u8 = 2;
const NOT: u8 = 3;

const BIT_TEST: u8 = 0;
const BIT_CHANGE: u8 = 1;
const BIT_CLEAR: u8 = 2;
const BIT_SET: u8 = 3;

const EFFECTIVE_ADDRESS: u8 = 0;
const PUSH: u8 = 1;
const JUMP: u8 = 2;
const JUMP_TO_SUBROUTINE: u8 = 3;

const ARITHMETIC: u8 = 0;
const LOGICAL: u8 = 1;
const ROTATE: u8 = 2;
const ROTATE_EXTEND: u8 = 3;

const FROM_MEMORY: u8 = 0;
const TO_MEMORY: u8 = 1;

const MULTIPLY_UNSIGNED: u8 = 0;
const MULTIPLY_SIGNED: u8 = 1;
const DIVIDE_UNSIGNED: u8 = 2;
const DIVIDE_SIGNED: u8 = 3;

// Where the functions of each kind begin in the table. Each size has 16 for how an operand is
// addressed, and each operation has 3 sizes.
const SIZES: usize = 3 * 16;
const MOVE: usize = 0;
const TO_DATA: usize = MOVE + 12 * SIZES;
const FROM_DATA: usize = TO_DATA + 6 * SIZES;
const FROM_IMMEDIATE: usize = FROM_DATA + 6 * SIZES;
const FROM_QUICK: usize = FROM_IMMEDIATE + 6 * SIZES;
const TO_ADDRESS: usize = FROM_QUICK + 2 * SIZES;
const COMPARE_MEMORY: usize = TO_ADDRESS + 3 * SIZES;
const UNARY: usize = COMPARE_MEMORY + 16;
const BITS: usize = UNARY + 4 * SIZES;
const ADDRESSES: usize = BITS + 8 * 16;
const MULTIPLY_DIVIDE: usize = ADDRESSES + 4 * 16;
const MOVE_MULTIPLE: usize = MULTIPLY_DIVIDE + 4 * 16;
const SHIFT: usize = MOVE_MULTIPLE + 4 * 16;
const BRANCH: usize = SHIFT + 4 * SIZES;
const BRANCH_DECREMENT: usize = BRANCH + 2 * 16;
const SET: usize = BRANCH_DECREMENT + 16;
const TO_STATUS: usize = SET + 16;
const OTHERS: usize = TO_STATUS + 16;
const MOVE_QUICK: usize = OTHERS;
const BRANCH_TO_SUBROUTINE: usize = OTHERS + 1;
const RETURN: usize = OTHERS + 3;
const SWAP: usize = OTHERS + 4;
/// From a byte or from a word, after the size that it becomes.
const EXTEND: usize = OTHERS + 5;
const NO_OPERATION: usize = OTHERS + 8;
const EXCHANGE: usize = OTHERS + 9;
const RETURN_FROM_EXCEPTION: usize = OTHERS + 10;
/// Everything that has no function of its own.
const ANY: usize = OTHERS + 11;

/// A power of two, so that every number of a function that is cut off there has one.
const COUNT: usize = 4096;
const _: () = assert!(ANY < COUNT);

impl<'cpu, 'bus, B: BusInterface> InstructionExecutor<'cpu, 'bus, B> {
    /// As it is after the opcode was read, with the four words after that.
    #[inline(always)]
    fn after_opcode(cpu: &'cpu mut M68000, bus: &'bus mut B, opcode: u16, ahead: u64) -> Self {
        let prefetch = ahead as u16;
        bus.reads_ahead(prefetch);
        cpu.registers.prefetch = prefetch;
        cpu.registers.pc = cpu.registers.pc.wrapping_add(2);
        Self { cpu, bus, opcode, instruction: None, ahead, ahead_left: 4 }
    }
}

#[cold]
#[inline(never)]
fn exception<B: BusInterface>(
    cpu: &mut M68000,
    bus: &mut B,
    opcode: u16,
    exception: Exception,
) -> u32 {
    let instruction = Some(table::decode(opcode));
    InstructionExecutor { cpu, bus, opcode, instruction, ahead: 0, ahead_left: 0 }
        .handle_exception(exception)
}

/// How one operand is addressed. Its register is in the three lowest bits.
#[inline(always)]
fn mode<const MODE: u8>(register: u16) -> AddressingMode {
    let n = (register & 7) as u8;
    match MODE {
        DATA => AddressingMode::DataDirect(DataRegister(n)),
        ADDRESS => AddressingMode::AddressDirect(AddressRegister(n)),
        2 => AddressingMode::AddressIndirect(AddressRegister(n)),
        POSTINCREMENT => AddressingMode::AddressIndirectPostincrement(AddressRegister(n)),
        4 => AddressingMode::AddressIndirectPredecrement(AddressRegister(n)),
        5 => AddressingMode::AddressIndirectDisplacement(AddressRegister(n)),
        6 => AddressingMode::AddressIndirectIndexed(AddressRegister(n)),
        7 => AddressingMode::AbsoluteShort,
        8 => AddressingMode::AbsoluteLong,
        9 => AddressingMode::PcRelativeDisplacement,
        10 => AddressingMode::PcRelativeIndexed,
        IMMEDIATE => AddressingMode::Immediate,
        _ => AddressingMode::Quick(if n == 0 { 8 } else { n }),
    }
}

fn number(mode: AddressingMode) -> usize {
    match mode {
        AddressingMode::DataDirect(_) => 0,
        AddressingMode::AddressDirect(_) => 1,
        AddressingMode::AddressIndirect(_) => 2,
        AddressingMode::AddressIndirectPostincrement(_) => 3,
        AddressingMode::AddressIndirectPredecrement(_) => 4,
        AddressingMode::AddressIndirectDisplacement(_) => 5,
        AddressingMode::AddressIndirectIndexed(_) => 6,
        AddressingMode::AbsoluteShort => 7,
        AddressingMode::AbsoluteLong => 8,
        AddressingMode::PcRelativeDisplacement => 9,
        AddressingMode::PcRelativeIndexed => 10,
        AddressingMode::Immediate => 11,
        AddressingMode::Quick(_) => 12,
    }
}

#[inline(always)]
fn size<const SIZE: u8>() -> OpSize {
    match SIZE {
        BYTE => OpSize::Byte,
        WORD => OpSize::Word,
        _ => OpSize::LongWord,
    }
}

/// The register in bits 9 to 11.
#[inline(always)]
fn high(opcode: u16) -> u16 {
    opcode >> 9
}

#[inline(always)]
fn high_data(opcode: u16) -> DataRegister {
    DataRegister((opcode >> 9 & 7) as u8)
}

#[inline(always)]
fn low_data(opcode: u16) -> DataRegister {
    DataRegister((opcode & 7) as u8)
}

#[inline(always)]
fn binary<B: BusInterface, const OP: u8, const SIZE: u8>(
    run: &mut InstructionExecutor<'_, '_, B>,
    source: AddressingMode,
    dest: AddressingMode,
) -> ExecuteResult<u32> {
    match (OP, SIZE) {
        (ADD, BYTE) => run.add_byte(source, dest, false),
        (ADD, WORD) => run.add_word(source, dest, false),
        (ADD, _) => run.add_long_word(source, dest, false),
        (SUBTRACT, BYTE) => run.sub_byte(source, dest, false),
        (SUBTRACT, WORD) => run.sub_word(source, dest, false),
        (SUBTRACT, _) => run.sub_long_word(source, dest, false),
        (COMPARE, BYTE) => run.cmp_byte(source, dest),
        (COMPARE, WORD) => run.cmp_word(source, dest),
        (COMPARE, _) => run.cmp_long_word(source, dest),
        (AND, BYTE) => run.and_byte(source, dest),
        (AND, WORD) => run.and_word(source, dest),
        (AND, _) => run.and_long_word(source, dest),
        (OR, BYTE) => run.or_byte(source, dest),
        (OR, WORD) => run.or_word(source, dest),
        (OR, _) => run.or_long_word(source, dest),
        (_, BYTE) => run.eor_byte(source, dest),
        (_, WORD) => run.eor_word(source, dest),
        _ => run.eor_long_word(source, dest),
    }
}

/// Functions of type [`Handler`].
macro_rules! handlers {
    ($(
        $(#[$attribute:meta])*
        $name:ident<$($constant:ident),*>($run:ident, $opcode:ident) $body:block
    )*) => {$(
        $(#[$attribute])*
        fn $name<B: BusInterface, $(const $constant: u8),*>(
            cpu: &mut M68000,
            bus: &mut B,
            $opcode: u16,
            ahead: u64,
        ) -> u32 {
            let mut $run = InstructionExecutor::after_opcode(cpu, bus, $opcode, ahead);
            let result: ExecuteResult<u32> = $body;
            match result {
                Ok(cycles) => cycles,
                Err(error) => exception($run.cpu, $run.bus, $opcode, error),
            }
        }
    )*};
}

handlers! {
    move_to<TO, SIZE, FROM>(run, opcode) {
        let (source, dest) = (mode::<FROM>(opcode), mode::<TO>(high(opcode)));
        match SIZE {
            BYTE => run.move_byte(source, dest),
            WORD => run.move_word(source, dest),
            _ => run.move_long_word(source, dest),
        }
    }

    /// From anything to a data register.
    to_data<OP, SIZE, FROM>(run, opcode) {
        binary::<B, OP, SIZE>(&mut run, mode::<FROM>(opcode), mode::<DATA>(high(opcode)))
    }

    /// From a data register.
    from_data<OP, SIZE, TO>(run, opcode) {
        binary::<B, OP, SIZE>(&mut run, mode::<DATA>(high(opcode)), mode::<TO>(opcode))
    }

    /// From the words after the opcode, where the rest says what is changed.
    from_immediate<OP, SIZE, TO>(run, opcode) {
        binary::<B, OP, SIZE>(&mut run, AddressingMode::Immediate, mode::<TO>(opcode))
    }

    /// From three bits of the opcode.
    from_quick<OP, SIZE, TO>(run, opcode) {
        binary::<B, OP, SIZE>(&mut run, mode::<QUICK>(high(opcode)), mode::<TO>(opcode))
    }

    /// From anything to an address register.
    to_address<OP, SIZE, FROM>(run, opcode) {
        binary::<B, OP, SIZE>(&mut run, mode::<FROM>(opcode), mode::<ADDRESS>(high(opcode)))
    }

    compare_memory<SIZE>(run, opcode) {
        let source = mode::<POSTINCREMENT>(opcode);
        binary::<B, COMPARE, SIZE>(&mut run, source, mode::<POSTINCREMENT>(high(opcode)))
    }

    unary<OP, SIZE, TO>(run, opcode) {
        let dest = mode::<TO>(opcode);
        match (OP, SIZE) {
            (TEST, BYTE) => run.tst_byte(dest),
            (TEST, WORD) => run.tst_word(dest),
            (TEST, _) => run.tst_long_word(dest),
            (CLEAR, BYTE) => run.clr_byte(dest),
            (CLEAR, WORD) => run.clr_word(dest),
            (CLEAR, _) => run.clr_long_word(dest),
            (NEGATE, BYTE) => run.neg_byte(dest, false),
            (NEGATE, WORD) => run.neg_word(dest, false),
            (NEGATE, _) => run.neg_long_word(dest, false),
            (_, BYTE) => run.not_byte(dest),
            (_, WORD) => run.not_word(dest),
            _ => run.not_long_word(dest),
        }
    }

    /// Which bit it is comes from a data register, or from the word after the opcode.
    bits<OP, FROM, TO>(run, opcode) {
        let (source, dest) = (mode::<FROM>(high(opcode)), mode::<TO>(opcode));
        match OP {
            BIT_TEST => run.btst(source, dest),
            BIT_CHANGE => run.bchg(source, dest),
            BIT_CLEAR => run.bclr(source, dest),
            _ => run.bset(source, dest),
        }
    }

    addresses<OP, FROM>(run, opcode) {
        let source = mode::<FROM>(opcode);
        match OP {
            EFFECTIVE_ADDRESS => run.lea(source, AddressRegister((opcode >> 9 & 7) as u8)),
            PUSH => run.pea(source),
            JUMP => run.jmp(source),
            _ => run.jsr(source),
        }
    }

    multiply_divide<OP, FROM>(run, opcode) {
        run.cpu.registers.last_instruction_was_muldiv = true;
        let (register, source) = (high_data(opcode), mode::<FROM>(opcode));
        match OP {
            MULTIPLY_UNSIGNED => run.mulu(register, source),
            MULTIPLY_SIGNED => run.muls(register, source),
            DIVIDE_UNSIGNED => run.divu(register, source),
            _ => run.divs(register, source),
        }
    }

    move_multiple<DIRECTION, SIZE, MODE>(run, opcode) {
        let direction = match DIRECTION {
            TO_MEMORY => Direction::RegisterToMemory,
            _ => Direction::MemoryToRegister,
        };
        run.movem(size::<SIZE>(), mode::<MODE>(opcode), direction)
    }

    /// Bit 1 of `HOW` says that it is to the left, and bit 0 that a register has how far it goes.
    shift<OP, SIZE, HOW>(run, opcode) {
        let direction = if HOW & 2 != 0 { ShiftDirection::Left } else { ShiftDirection::Right };
        let count = match (HOW & 1, high_data(opcode)) {
            (0, DataRegister(0)) => ShiftCount::Constant(8),
            (0, DataRegister(n)) => ShiftCount::Constant(n),
            (_, register) => ShiftCount::Register(register),
        };
        let register = low_data(opcode);
        Ok(match OP {
            ARITHMETIC => run.asd_register(size::<SIZE>(), direction, register, count),
            LOGICAL => run.lsd_register(size::<SIZE>(), direction, register, count),
            ROTATE => run.rod_register(size::<SIZE>(), direction, register, count),
            _ => run.roxd_register(size::<SIZE>(), direction, register, count),
        })
    }

    /// `WORD_AFTER` says that how far it goes is not in the opcode.
    branch<WORD_AFTER, CONDITION>(run, opcode) {
        let condition = const { BranchCondition::ALL[CONDITION as usize] };
        run.branch_by(condition, (WORD_AFTER == 0).then_some(opcode as i8))
    }

    branch_to_subroutine<WORD_AFTER>(run, opcode) {
        run.bsr_by((WORD_AFTER == 0).then_some(opcode as i8))
    }

    branch_decrement<CONDITION>(run, opcode) {
        run.dbcc(const { BranchCondition::ALL[CONDITION as usize] }, low_data(opcode))
    }

    set<TO>(run, opcode) {
        run.scc(BranchCondition::ALL[usize::from(opcode >> 8 & 15)], mode::<TO>(opcode))
    }

    to_status<FROM>(run, opcode) {
        run.move_to_sr(mode::<FROM>(opcode))
    }

    return_from_exception<>(run, _opcode) {
        run.rte()
    }

    move_quick<>(run, opcode) {
        Ok(run.moveq(opcode as i8, high_data(opcode)))
    }

    return_from_subroutine<>(run, _opcode) {
        run.ret(false)
    }

    swap<>(run, opcode) {
        Ok(run.swap(low_data(opcode)))
    }

    extend<SIZE>(run, opcode) {
        Ok(run.ext(size::<SIZE>(), low_data(opcode)))
    }

    no_operation<>(_run, _opcode) {
        Ok(super::controlflow::nop())
    }

    exchange_data<>(run, opcode) {
        Ok(run.exg_data(high_data(opcode), low_data(opcode)))
    }
}

/// Anything.
#[inline(never)]
fn any<B: BusInterface>(cpu: &mut M68000, bus: &mut B, _: u16, _: u64) -> u32 {
    let mut run = InstructionExecutor::new(cpu, bus);
    match run.do_execute() {
        Ok(cycles) => cycles,
        Err(exception) => run.handle_exception(exception),
    }
}

/// Puts functions into the table for several numbers in a row, such as ways to address.
macro_rules! put {
    // All ways to read an operand
    ($table:ident, $first:expr, $name:ident, $constants:tt, sources) => {
        put!($table, $first, $name, $constants, [0 1 2 3 4 5 6 7 8 9 10 11]);
    };
    // What can be changed, but for address registers
    ($table:ident, $first:expr, $name:ident, $constants:tt, dests) => {
        put!($table, $first, $name, $constants, [0 2 3 4 5 6 7 8]);
    };
    // What has an address that can be worked with
    ($table:ident, $first:expr, $name:ident, $constants:tt, addresses) => {
        put!($table, $first, $name, $constants, [2 5 6 7 8 9 10]);
    };
    ($table:ident, $first:expr, $name:ident, $constants:tt, shifts) => {
        put!($table, $first, $name, $constants, [0 1 2 3]);
    };
    ($table:ident, $first:expr, $name:ident, $constants:tt, conditions) => {
        put!($table, $first, $name, $constants, [0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15]);
    };
    ($table:ident, $first:expr, $name:ident, $constants:tt, [$($n:literal)*]) => {
        $(put!(@ $table, $first, $name, $constants, $n);)*
    };
    (@ $table:ident, $first:expr, $name:ident, [$($constant:expr),*], $n:literal) => {
        $table[$first + $n] = $name::<B, $({ $constant },)* $n>;
    };
}

/// The same for several operations, each with all three sizes.
macro_rules! put_sizes {
    ($table:ident, $first:expr, $name:ident, [$($operation:expr),*], $numbers:ident) => {$(
        let first = $first + $operation as usize * SIZES;
        put!($table, first, $name, [$operation, BYTE], $numbers);
        put!($table, first + 16, $name, [$operation, WORD], $numbers);
        put!($table, first + 32, $name, [$operation, LONG], $numbers);
    )*};
}

/// Where there is none, `any` is used. Some are never used, as there is no such opcode.
const fn table<B: BusInterface>() -> [Handler<B>; COUNT] {
    let mut table: [Handler<B>; COUNT] = [any::<B>; COUNT];
    put_sizes!(table, MOVE, move_to, [0, 2, 3, 4, 5, 6, 7, 8], sources);
    put!(table, MOVE + SIZES + 16, move_to, [ADDRESS, WORD], sources);
    put!(table, MOVE + SIZES + 32, move_to, [ADDRESS, LONG], sources);
    put_sizes!(table, TO_DATA, to_data, [ADD, SUBTRACT, COMPARE, AND, OR], sources);
    put_sizes!(table, FROM_DATA, from_data, [ADD, SUBTRACT, AND, OR, EXCLUSIVE_OR], dests);
    put_sizes!(
        table,
        FROM_IMMEDIATE,
        from_immediate,
        [ADD, SUBTRACT, COMPARE, AND, OR, EXCLUSIVE_OR],
        dests
    );
    put_sizes!(table, FROM_QUICK, from_quick, [ADD, SUBTRACT], dests);
    put!(table, FROM_QUICK + 16, from_quick, [ADD, WORD], [1]);
    put!(table, FROM_QUICK + 32, from_quick, [ADD, LONG], [1]);
    put!(table, FROM_QUICK + SIZES + 16, from_quick, [SUBTRACT, WORD], [1]);
    put!(table, FROM_QUICK + SIZES + 32, from_quick, [SUBTRACT, LONG], [1]);
    put!(table, TO_ADDRESS + 16, to_address, [ADD, WORD], sources);
    put!(table, TO_ADDRESS + 32, to_address, [ADD, LONG], sources);
    put!(table, TO_ADDRESS + SIZES + 16, to_address, [SUBTRACT, WORD], sources);
    put!(table, TO_ADDRESS + SIZES + 32, to_address, [SUBTRACT, LONG], sources);
    put!(table, TO_ADDRESS + 2 * SIZES + 16, to_address, [COMPARE, WORD], sources);
    put!(table, TO_ADDRESS + 2 * SIZES + 32, to_address, [COMPARE, LONG], sources);
    put!(table, COMPARE_MEMORY, compare_memory, [], [0 1 2]);
    put_sizes!(table, UNARY, unary, [TEST, CLEAR, NEGATE, NOT], dests);
    put!(table, BITS, bits, [BIT_TEST, DATA], dests);
    put!(table, BITS + 16, bits, [BIT_CHANGE, DATA], dests);
    put!(table, BITS + 32, bits, [BIT_CLEAR, DATA], dests);
    put!(table, BITS + 48, bits, [BIT_SET, DATA], dests);
    put!(table, BITS + 64, bits, [BIT_TEST, IMMEDIATE], dests);
    put!(table, BITS + 80, bits, [BIT_CHANGE, IMMEDIATE], dests);
    put!(table, BITS + 96, bits, [BIT_CLEAR, IMMEDIATE], dests);
    put!(table, BITS + 112, bits, [BIT_SET, IMMEDIATE], dests);
    put!(table, ADDRESSES, addresses, [EFFECTIVE_ADDRESS], addresses);
    put!(table, ADDRESSES + 16, addresses, [PUSH], addresses);
    put!(table, ADDRESSES + 32, addresses, [JUMP], addresses);
    put!(table, ADDRESSES + 48, addresses, [JUMP_TO_SUBROUTINE], addresses);
    put!(table, MULTIPLY_DIVIDE, multiply_divide, [MULTIPLY_UNSIGNED], sources);
    put!(table, MULTIPLY_DIVIDE + 16, multiply_divide, [MULTIPLY_SIGNED], sources);
    put!(table, MULTIPLY_DIVIDE + 32, multiply_divide, [DIVIDE_UNSIGNED], sources);
    put!(table, MULTIPLY_DIVIDE + 48, multiply_divide, [DIVIDE_SIGNED], sources);
    put!(table, MOVE_MULTIPLE, move_multiple, [FROM_MEMORY, WORD], [2 3 5 6 7 8 9 10]);
    put!(table, MOVE_MULTIPLE + 16, move_multiple, [FROM_MEMORY, LONG], [2 3 5 6 7 8 9 10]);
    put!(table, MOVE_MULTIPLE + 32, move_multiple, [TO_MEMORY, WORD], [2 4 5 6 7 8]);
    put!(table, MOVE_MULTIPLE + 48, move_multiple, [TO_MEMORY, LONG], [2 4 5 6 7 8]);
    put_sizes!(table, SHIFT, shift, [ARITHMETIC, LOGICAL, ROTATE, ROTATE_EXTEND], shifts);
    put!(table, BRANCH, branch, [0], conditions);
    put!(table, BRANCH + 16, branch, [1], conditions);
    put!(table, BRANCH_DECREMENT, branch_decrement, [], conditions);
    put!(table, SET, set, [], dests);
    put!(table, TO_STATUS, to_status, [], sources);
    put!(table, BRANCH_TO_SUBROUTINE, branch_to_subroutine, [], [0 1]);
    put!(table, EXTEND, extend, [], [1 2]);
    table[MOVE_QUICK] = move_quick::<B>;
    table[RETURN] = return_from_subroutine::<B>;
    table[SWAP] = swap::<B>;
    table[NO_OPERATION] = no_operation::<B>;
    table[EXCHANGE] = exchange_data::<B>;
    table[RETURN_FROM_EXCEPTION] = return_from_exception::<B>;
    table
}

/// Which function an opcode has.
fn find(opcode: u16) -> usize {
    use Instruction as I;
    let operation = |operation: u8, size: OpSize, mode: AddressingMode| {
        usize::from(operation) * SIZES + size as usize * 16 + number(mode)
    };
    let binary =
        |op: u8, size: OpSize, source: AddressingMode, dest: AddressingMode| match (source, dest) {
            (AddressingMode::Quick(_), _) => FROM_QUICK + operation(op, size, dest),
            (AddressingMode::Immediate, _) if opcode >> 12 == 0 => {
                FROM_IMMEDIATE + operation(op, size, dest)
            }
            (_, AddressingMode::AddressDirect(_)) => TO_ADDRESS + operation(op, size, source),
            (AddressingMode::AddressIndirectPostincrement(_), _) if dest.is_memory() => {
                COMPARE_MEMORY + size as usize
            }
            (AddressingMode::DataDirect(_), _) if dest.is_memory() || op == EXCLUSIVE_OR => {
                FROM_DATA + operation(op, size, dest)
            }
            _ => TO_DATA + operation(op, size, source),
        };
    let unary = |op, size, mode| UNARY + operation(op, size, mode);
    let bits = |op: u8, source: AddressingMode, dest: AddressingMode| {
        let from = if source == AddressingMode::Immediate { 64 } else { 0 };
        BITS + usize::from(op) * 16 + from + number(dest)
    };
    let shift = |op: u8, size: OpSize, direction: ShiftDirection, count: ShiftCount| {
        let left = usize::from(direction == ShiftDirection::Left);
        let in_register = usize::from(matches!(count, ShiftCount::Register(_)));
        SHIFT + usize::from(op) * SIZES + size as usize * 16 + left * 2 + in_register
    };
    let condition = |condition| {
        let is_it = |&other: &BranchCondition| other == condition;
        BranchCondition::ALL.iter().position(is_it).expect("these are all")
    };
    match table::decode(opcode) {
        I::Move { size, source, dest } => MOVE + operation(number(dest) as u8, size, source),
        I::Add { size, source, dest, with_extend: false } => binary(ADD, size, source, dest),
        I::Subtract { size, source, dest, with_extend: false } => {
            binary(SUBTRACT, size, source, dest)
        }
        I::Compare { size, source, dest } => binary(COMPARE, size, source, dest),
        I::And { size, source, dest } => binary(AND, size, source, dest),
        I::Or { size, source, dest } => binary(OR, size, source, dest),
        I::ExclusiveOr { size, source, dest } => binary(EXCLUSIVE_OR, size, source, dest),
        I::Test(size, source) => unary(TEST, size, source),
        I::Clear(size, dest) => unary(CLEAR, size, dest),
        I::Negate { size, dest, with_extend: false } => unary(NEGATE, size, dest),
        I::Not(size, dest) => unary(NOT, size, dest),
        I::BitTest { source, dest } => bits(BIT_TEST, source, dest),
        I::BitTestAndChange { source, dest } => bits(BIT_CHANGE, source, dest),
        I::BitTestAndClear { source, dest } => bits(BIT_CLEAR, source, dest),
        I::BitTestAndSet { source, dest } => bits(BIT_SET, source, dest),
        I::LoadEffectiveAddress(source, _) => ADDRESSES + number(source),
        I::PushEffectiveAddress(source) => ADDRESSES + 16 + number(source),
        I::Jump(source) => ADDRESSES + 32 + number(source),
        I::JumpToSubroutine(source) => ADDRESSES + 48 + number(source),
        I::MultiplyUnsigned(_, source) => MULTIPLY_DIVIDE + number(source),
        I::MultiplySigned(_, source) => MULTIPLY_DIVIDE + 16 + number(source),
        I::DivideUnsigned(_, source) => MULTIPLY_DIVIDE + 32 + number(source),
        I::DivideSigned(_, source) => MULTIPLY_DIVIDE + 48 + number(source),
        I::MoveMultiple(size, mode, direction) => {
            let long = usize::from(size == OpSize::LongWord);
            let to_memory = usize::from(direction == Direction::RegisterToMemory);
            MOVE_MULTIPLE + (to_memory * 2 + long) * 16 + number(mode)
        }
        I::ArithmeticShiftRegister(size, direction, _, count) => {
            shift(ARITHMETIC, size, direction, count)
        }
        I::LogicalShiftRegister(size, direction, _, count) => {
            shift(LOGICAL, size, direction, count)
        }
        I::RotateRegister(size, direction, _, count) => shift(ROTATE, size, direction, count),
        I::RotateThruExtendRegister(size, direction, _, count) => {
            shift(ROTATE_EXTEND, size, direction, count)
        }
        I::Branch(is, displacement) => BRANCH + usize::from(displacement == 0) * 16 + condition(is),
        I::BranchDecrement(is, _) => BRANCH_DECREMENT + condition(is),
        I::BranchToSubroutine(displacement) => {
            BRANCH_TO_SUBROUTINE + usize::from(displacement == 0)
        }
        I::Set(_, dest) => SET + number(dest),
        I::MoveToSr(source) => TO_STATUS + number(source),
        I::ReturnFromException => RETURN_FROM_EXCEPTION,
        I::MoveQuick(..) => MOVE_QUICK,
        I::Return { restore_ccr: false } => RETURN,
        I::Swap(_) => SWAP,
        I::Extend(size, _) => EXTEND + size as usize,
        I::NoOp => NO_OPERATION,
        I::ExchangeData(..) => EXCHANGE,
        _ => ANY,
    }
}

/// Runs an instruction. Its opcode was already read, and these are the four words after it.
#[inline(always)]
pub fn run<B: BusInterface>(cpu: &mut M68000, bus: &mut B, ahead: u64) -> u32 {
    /// Which function each opcode has.
    static FOUND: LazyLock<Box<[u16; 65536]>> = LazyLock::new(|| {
        let found: Vec<u16> = (0..=u16::MAX).map(|opcode| find(opcode) as u16).collect();
        found.into_boxed_slice().try_into().expect("there is one for each opcode")
    });

    let opcode = cpu.registers.prefetch;
    let handlers = const { &table::<B>() };
    handlers[usize::from(FOUND[usize::from(opcode)]) % COUNT](cpu, bus, opcode, ahead)
}
