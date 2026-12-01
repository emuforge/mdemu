//! The processor: its registers, how it reads and writes, and its exceptions.

pub(crate) mod instructions;

use crate::BusInterface;
use crate::core::instructions::{Instruction, handlers};
use md_bits::GetBit;

use forge_state::{StateIo, Stateful};
pub use instructions::cycles_if_move_btst_cmp;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ConditionCodes {
    carry: bool,
    overflow: bool,
    zero: bool,
    negative: bool,
    extend: bool,
}

impl From<u8> for ConditionCodes {
    fn from(value: u8) -> Self {
        Self {
            carry: value.bit(0),
            overflow: value.bit(1),
            zero: value.bit(2),
            negative: value.bit(3),
            extend: value.bit(4),
        }
    }
}

impl From<ConditionCodes> for u8 {
    fn from(value: ConditionCodes) -> Self {
        (u8::from(value.extend) << 4)
            | (u8::from(value.negative) << 3)
            | (u8::from(value.zero) << 2)
            | (u8::from(value.overflow) << 1)
            | u8::from(value.carry)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Registers {
    pc: u32,
    prefetch: u16,
    ccr: ConditionCodes,
    interrupt_priority_mask: u8,
    pending_interrupt_level: Option<u8>,
    /// Set with [`Registers::set_supervisor_mode`].
    supervisor_mode: bool,
    trace_enabled: bool,
    address_error: bool,
    last_instruction_was_muldiv: bool,
    stopped: bool,
    frozen: bool,
    /// D0 to D7, and then A0 to A7, with the A7 of the mode that the processor is in.
    general: [u32; 16],
    /// A7 of the other mode.
    other_sp: u32,
}

const DEFAULT_INTERRUPT_MASK: u8 = 7;

/// Where A7 is in [`Registers::general`].
const SP: usize = 15;

impl Registers {
    pub fn new() -> Self {
        Self {
            pc: 0,
            prefetch: 0,
            ccr: 0.into(),
            interrupt_priority_mask: DEFAULT_INTERRUPT_MASK,
            pending_interrupt_level: None,
            supervisor_mode: true,
            trace_enabled: false,
            address_error: false,
            last_instruction_was_muldiv: false,
            stopped: false,
            frozen: false,
            general: [0; 16],
            other_sp: 0,
        }
    }

    fn status_register(&self) -> u16 {
        let lsb: u8 = self.ccr.into();
        let msb = self.interrupt_priority_mask
            | (u8::from(self.supervisor_mode) << 5)
            | (u8::from(self.trace_enabled) << 7);

        u16::from_be_bytes([msb, lsb])
    }

    fn set_status_register(&mut self, value: u16) {
        let [msb, lsb] = value.to_be_bytes();

        self.interrupt_priority_mask = msb & 0x07;
        self.set_supervisor_mode(msb.bit(5));
        self.trace_enabled = msb.bit(7);

        self.ccr = lsb.into();
    }

    /// Each mode has an A7 of its own.
    fn set_supervisor_mode(&mut self, supervisor_mode: bool) {
        if self.supervisor_mode != supervisor_mode {
            self.supervisor_mode = supervisor_mode;
            std::mem::swap(&mut self.general[SP], &mut self.other_sp);
        }
    }

    /// A7 of user mode, and of supervisor mode.
    fn stack_pointers(&self) -> (u32, u32) {
        let (sp, other) = (self.general[SP], self.other_sp);
        if self.supervisor_mode { (other, sp) } else { (sp, other) }
    }

    fn set_stack_pointers(&mut self, usp: u32, ssp: u32) {
        let (sp, other) = if self.supervisor_mode { (ssp, usp) } else { (usp, ssp) };
        (self.general[SP], self.other_sp) = (sp, other);
    }

    #[inline(always)]
    fn sp(&self) -> u32 {
        self.general[SP]
    }

    #[inline(always)]
    fn set_sp(&mut self, sp: u32) {
        self.general[SP] = sp;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataRegister(pub(crate) u8);

impl DataRegister {
    const ALL: [Self; 8] = [Self(0), Self(1), Self(2), Self(3), Self(4), Self(5), Self(6), Self(7)];

    #[inline(always)]
    fn index(self) -> usize {
        usize::from(self.0 & 7)
    }

    #[inline(always)]
    fn read_from(self, registers: &Registers) -> u32 {
        registers.general[self.index()]
    }

    #[inline(always)]
    fn write_byte_to(self, registers: &mut Registers, value: u8) {
        let register = &mut registers.general[self.index()];
        *register = (*register & 0xFFFF_FF00) | u32::from(value);
    }

    #[inline(always)]
    fn write_word_to(self, registers: &mut Registers, value: u16) {
        let register = &mut registers.general[self.index()];
        *register = (*register & 0xFFFF_0000) | u32::from(value);
    }

    #[inline(always)]
    fn write_long_word_to(self, registers: &mut Registers, value: u32) {
        registers.general[self.index()] = value;
    }
}

impl From<u8> for DataRegister {
    fn from(value: u8) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AddressRegister(pub(crate) u8);

impl AddressRegister {
    const ALL: [Self; 8] = [Self(0), Self(1), Self(2), Self(3), Self(4), Self(5), Self(6), Self(7)];

    #[inline(always)]
    fn index(self) -> usize {
        usize::from(self.0 & 7 | 8)
    }

    #[inline(always)]
    fn is_stack_pointer(self) -> bool {
        self.index() == SP
    }

    #[inline(always)]
    fn read_from(self, registers: &Registers) -> u32 {
        registers.general[self.index()]
    }

    #[allow(clippy::unused_self)]
    fn write_byte_to(self, _registers: &mut Registers, _value: u8) {
        panic!("Writing a byte to an address register is not supported");
    }

    #[inline(always)]
    fn write_word_to(self, registers: &mut Registers, value: u16) {
        // Address register writes are always sign extended to 32 bits
        self.write_long_word_to(registers, value as i16 as u32);
    }

    #[inline(always)]
    fn write_long_word_to(self, registers: &mut Registers, value: u32) {
        registers.general[self.index()] = value;
    }
}

impl From<u8> for AddressRegister {
    fn from(value: u8) -> Self {
        Self(value)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpSize {
    Byte,
    Word,
    LongWord,
}

impl OpSize {
    pub(crate) const ALL: [Self; 3] = [Self::Byte, Self::Word, Self::LongWord];

    #[inline(always)]
    fn increment_step_for(self, register: AddressRegister) -> u32 {
        match self {
            Self::Byte => {
                if register.is_stack_pointer() {
                    2
                } else {
                    1
                }
            }
            Self::Word => 2,
            Self::LongWord => 4,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexRegister {
    Data(DataRegister),
    Address(AddressRegister),
}

impl IndexRegister {
    fn read_from(self, registers: &Registers, size: IndexSize) -> u32 {
        let raw_value = match self {
            Self::Data(register) => register.read_from(registers),
            Self::Address(register) => register.read_from(registers),
        };

        match size {
            IndexSize::SignExtendedWord => raw_value as i16 as u32,
            IndexSize::LongWord => raw_value,
        }
    }
}

pub(crate) fn parse_index(extension: u16) -> (IndexRegister, IndexSize) {
    let register_number = ((extension >> 12) & 0x07) as u8;
    let register = if extension.bit(15) {
        IndexRegister::Address(register_number.into())
    } else {
        IndexRegister::Data(register_number.into())
    };

    let size = if extension.bit(11) { IndexSize::LongWord } else { IndexSize::SignExtendedWord };

    (register, size)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexSize {
    SignExtendedWord,
    LongWord,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BusOpType {
    Read,
    Write,
    Jump,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Exception {
    AddressError(u32, BusOpType),
    PrivilegeViolation,
    IllegalInstruction(u16),
    DivisionByZero { cycles: u32 },
    Trap(u32),
    CheckRegister { cycles: u32 },
}

type ExecuteResult<T> = Result<T, Exception>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressingMode {
    DataDirect(DataRegister),
    AddressDirect(AddressRegister),
    AddressIndirect(AddressRegister),
    AddressIndirectPostincrement(AddressRegister),
    AddressIndirectPredecrement(AddressRegister),
    AddressIndirectDisplacement(AddressRegister),
    AddressIndirectIndexed(AddressRegister),
    PcRelativeDisplacement,
    PcRelativeIndexed,
    AbsoluteShort,
    AbsoluteLong,
    Immediate,
    Quick(u8),
}

impl AddressingMode {
    #[inline(always)]
    fn is_data_direct(self) -> bool {
        matches!(self, Self::DataDirect(..))
    }

    #[inline(always)]
    fn is_address_direct(self) -> bool {
        matches!(self, Self::AddressDirect(..))
    }

    #[inline(always)]
    fn is_memory(self) -> bool {
        matches!(
            self,
            Self::AddressIndirect(..)
                | Self::AddressIndirectPostincrement(..)
                | Self::AddressIndirectPredecrement(..)
                | Self::AddressIndirectDisplacement(..)
                | Self::AddressIndirectIndexed(..)
                | Self::PcRelativeDisplacement
                | Self::PcRelativeIndexed
                | Self::AbsoluteShort
                | Self::AbsoluteLong
        )
    }

    #[inline(always)]
    fn address_calculation_cycles(self, size: OpSize) -> u32 {
        use AddressingMode::{
            AbsoluteLong, AbsoluteShort, AddressDirect, AddressIndirect,
            AddressIndirectDisplacement, AddressIndirectIndexed, AddressIndirectPostincrement,
            AddressIndirectPredecrement, DataDirect, Immediate, PcRelativeDisplacement,
            PcRelativeIndexed, Quick,
        };
        use OpSize::{Byte, LongWord, Word};

        match (self, size) {
            (DataDirect(..) | AddressDirect(..) | Quick(..), _) => 0,
            (AddressIndirect(..) | AddressIndirectPostincrement(..) | Immediate, Byte | Word) => 4,
            (AddressIndirectPredecrement(..), Byte | Word) => 6,
            (
                AddressIndirectDisplacement(..) | PcRelativeDisplacement | AbsoluteShort,
                Byte | Word,
            )
            | (AddressIndirect(..) | AddressIndirectPostincrement(..) | Immediate, LongWord) => 8,
            (AddressIndirectIndexed(..) | PcRelativeIndexed, Byte | Word)
            | (AddressIndirectPredecrement(..), LongWord) => 10,
            (AbsoluteLong, Byte | Word)
            | (
                AddressIndirectDisplacement(..) | PcRelativeDisplacement | AbsoluteShort,
                LongWord,
            ) => 12,
            (AddressIndirectIndexed(..) | PcRelativeIndexed, LongWord) => 14,
            (AbsoluteLong, LongWord) => 16,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ResolvedAddress {
    DataRegister(DataRegister),
    AddressRegister(AddressRegister),
    Memory(u32),
    MemoryPostincrement { address: u32, register: AddressRegister, increment: u32 },
    Immediate(u32),
}

impl ResolvedAddress {
    #[inline(always)]
    fn apply_post(self, registers: &mut Registers) {
        if let ResolvedAddress::MemoryPostincrement { address, register, increment } = self {
            register.write_long_word_to(registers, address.wrapping_add(increment));
        }
    }
}

#[derive(Debug)]
struct InstructionExecutor<'cpu, 'bus, B> {
    cpu: &'cpu mut M68000,
    bus: &'bus mut B,
    opcode: u16,
    /// What runs, when it has to be known.
    instruction: Option<Instruction>,
    /// Words of the program that were read together ([`BusInterface::ahead`]), the next one in
    /// the lowest bits, and how many are left. The next one is also the prefetched one.
    ahead: u64,
    ahead_left: u32,
}

const ADDRESS_ERROR_VECTOR: u32 = 3;
const ILLEGAL_OPCODE_VECTOR: u32 = 4;
const DIVIDE_BY_ZERO_VECTOR: u32 = 5;
const CHECK_REGISTER_VECTOR: u32 = 6;
const PRIVILEGE_VIOLATION_VECTOR: u32 = 8;
const LINE_1010_VECTOR: u32 = 10;
const LINE_1111_VECTOR: u32 = 11;
const AUTO_VECTORED_INTERRUPT_BASE_ADDRESS: u32 = 0x60;

impl<'cpu, 'bus, B: BusInterface> InstructionExecutor<'cpu, 'bus, B> {
    fn new(cpu: &'cpu mut M68000, bus: &'bus mut B) -> Self {
        Self { cpu, bus, opcode: 0, instruction: None, ahead: 0, ahead_left: 0 }
    }

    // Read a word from the bus; returns an address error if address is odd
    #[inline(always)]
    fn read_bus_word(&mut self, address: u32) -> ExecuteResult<u16> {
        if address & 1 != 0 {
            return Err(Exception::AddressError(address, BusOpType::Read));
        }

        Ok(self.bus.read_word(address))
    }

    // Write a word to the bus; returns an address error if address is odd
    #[inline(always)]
    fn write_bus_word(&mut self, address: u32, value: u16) -> ExecuteResult<()> {
        if address & 1 != 0 {
            return Err(Exception::AddressError(address, BusOpType::Write));
        }

        self.bus.write_word(address, value);

        Ok(())
    }

    // Read a long word from the bus; returns an address error if address is odd
    #[inline(always)]
    fn read_bus_long_word(&mut self, address: u32) -> ExecuteResult<u32> {
        if address & 1 != 0 {
            return Err(Exception::AddressError(address, BusOpType::Read));
        }

        Ok(self.bus.read_long_word(address))
    }

    // Write a long word to the bus; returns an address error if address is odd
    #[inline(always)]
    fn write_bus_long_word(&mut self, address: u32, value: u32) -> ExecuteResult<()> {
        if address & 1 != 0 {
            return Err(Exception::AddressError(address, BusOpType::Write));
        }

        self.bus.write_long_word(address, value);

        Ok(())
    }

    // Fetch a word from the current PC and increment PC; returns an address error if PC is odd
    #[inline(always)]
    fn fetch_operand(&mut self) -> ExecuteResult<u16> {
        let prefetch_addr = self.cpu.registers.pc.wrapping_add(2);
        if self.ahead_left != 0 {
            // The program counter is even
            let operand = self.ahead as u16;
            self.ahead >>= 16;
            self.ahead_left -= 1;
            self.cpu.registers.pc = prefetch_addr;
            self.cpu.registers.prefetch = if self.ahead_left != 0 {
                let word = self.ahead as u16;
                self.bus.reads_ahead(word);
                word
            } else {
                self.bus.read_program(prefetch_addr)
            };
            return Ok(operand);
        }

        if self.cpu.registers.pc & 1 != 0 {
            return Err(Exception::AddressError(prefetch_addr, BusOpType::Read));
        }

        let operand = self.cpu.registers.prefetch;
        self.cpu.registers.prefetch = self.bus.read_program(prefetch_addr);
        self.cpu.registers.pc = prefetch_addr;

        Ok(operand)
    }

    // Resolve the given addressing mode to a concrete register, memory location, or immediate value,
    // which may require fetching extension words
    #[inline(always)]
    fn resolve_address(
        &mut self,
        addressing_mode: AddressingMode,
        size: OpSize,
    ) -> ExecuteResult<ResolvedAddress> {
        let resolved_address = match addressing_mode {
            AddressingMode::DataDirect(register) => ResolvedAddress::DataRegister(register),
            AddressingMode::AddressDirect(register) => ResolvedAddress::AddressRegister(register),
            AddressingMode::AddressIndirect(register) => {
                ResolvedAddress::Memory(register.read_from(&self.cpu.registers))
            }
            AddressingMode::AddressIndirectPredecrement(register) => {
                let increment = size.increment_step_for(register);
                let address = register.read_from(&self.cpu.registers).wrapping_sub(increment);
                register.write_long_word_to(&mut self.cpu.registers, address);
                ResolvedAddress::Memory(address)
            }
            AddressingMode::AddressIndirectPostincrement(register) => {
                let increment = size.increment_step_for(register);
                let address = register.read_from(&self.cpu.registers);
                ResolvedAddress::MemoryPostincrement { address, register, increment }
            }
            AddressingMode::AddressIndirectDisplacement(register) => {
                let extension = self.fetch_operand()?;
                let displacement = extension as i16;
                let address =
                    register.read_from(&self.cpu.registers).wrapping_add(displacement as u32);
                ResolvedAddress::Memory(address)
            }
            AddressingMode::AddressIndirectIndexed(register) => {
                let extension = self.fetch_operand()?;
                let (index_register, index_size) = parse_index(extension);
                let index = index_register.read_from(&self.cpu.registers, index_size);
                let displacement = extension as i8;

                let address = register
                    .read_from(&self.cpu.registers)
                    .wrapping_add(index)
                    .wrapping_add(displacement as u32);
                ResolvedAddress::Memory(address)
            }
            AddressingMode::PcRelativeDisplacement => {
                let pc = self.cpu.registers.pc;
                let extension = self.fetch_operand()?;
                let displacement = extension as i16;
                let address = pc.wrapping_add(displacement as u32);
                ResolvedAddress::Memory(address)
            }
            AddressingMode::PcRelativeIndexed => {
                let pc = self.cpu.registers.pc;
                let extension = self.fetch_operand()?;
                let (index_register, index_size) = parse_index(extension);
                let index = index_register.read_from(&self.cpu.registers, index_size);
                let displacement = extension as i8;

                let address = pc.wrapping_add(index).wrapping_add(displacement as u32);
                ResolvedAddress::Memory(address)
            }
            AddressingMode::AbsoluteShort => {
                let extension = self.fetch_operand()?;
                let address = extension as i16 as u32;
                ResolvedAddress::Memory(address)
            }
            AddressingMode::AbsoluteLong => {
                let extension_0 = self.fetch_operand()?;
                let extension_1 = self.fetch_operand()?;
                let address = (u32::from(extension_0) << 16) | u32::from(extension_1);
                ResolvedAddress::Memory(address)
            }
            AddressingMode::Immediate => {
                let extension_0 = self.fetch_operand()?;
                match size {
                    OpSize::Byte => ResolvedAddress::Immediate((extension_0 as u8).into()),
                    OpSize::Word => ResolvedAddress::Immediate(extension_0.into()),
                    OpSize::LongWord => {
                        let extension_1 = self.fetch_operand()?;
                        let value = (u32::from(extension_0) << 16) | u32::from(extension_1);
                        ResolvedAddress::Immediate(value)
                    }
                }
            }
            AddressingMode::Quick(value) => ResolvedAddress::Immediate(value.into()),
        };

        Ok(resolved_address)
    }

    // Resolve the given address and, if it is a postincrement address, apply the increment
    #[inline(always)]
    fn resolve_address_with_post(
        &mut self,
        addressing_mode: AddressingMode,
        size: OpSize,
    ) -> ExecuteResult<ResolvedAddress> {
        let resolved = self.resolve_address(addressing_mode, size)?;
        resolved.apply_post(&mut self.cpu.registers);
        Ok(resolved)
    }

    #[inline(always)]
    fn read_byte_resolved(&mut self, resolved_address: ResolvedAddress) -> u8 {
        match resolved_address {
            ResolvedAddress::DataRegister(register) => {
                register.read_from(&self.cpu.registers) as u8
            }
            ResolvedAddress::AddressRegister(register) => {
                register.read_from(&self.cpu.registers) as u8
            }
            ResolvedAddress::Memory(address)
            | ResolvedAddress::MemoryPostincrement { address, .. } => self.bus.read_byte(address),
            ResolvedAddress::Immediate(value) => value as u8,
        }
    }

    // Exists for ease of use in macros
    #[allow(clippy::unnecessary_wraps)]
    #[inline(always)]
    fn read_byte_resolved_as_result(
        &mut self,
        resolved_address: ResolvedAddress,
    ) -> ExecuteResult<u8> {
        Ok(self.read_byte_resolved(resolved_address))
    }

    // Read a word from the given location; will return an address error if the location is an odd memory address
    #[inline(always)]
    fn read_word_resolved(&mut self, resolved_address: ResolvedAddress) -> ExecuteResult<u16> {
        match resolved_address {
            ResolvedAddress::DataRegister(register) => {
                Ok(register.read_from(&self.cpu.registers) as u16)
            }
            ResolvedAddress::AddressRegister(register) => {
                Ok(register.read_from(&self.cpu.registers) as u16)
            }
            ResolvedAddress::Memory(address)
            | ResolvedAddress::MemoryPostincrement { address, .. } => self.read_bus_word(address),
            ResolvedAddress::Immediate(value) => Ok(value as u16),
        }
    }

    // Read a long word from the given location; will return an address error if the location is an odd memory address
    #[inline(always)]
    fn read_long_word_resolved(&mut self, resolved_address: ResolvedAddress) -> ExecuteResult<u32> {
        match resolved_address {
            ResolvedAddress::DataRegister(register) => Ok(register.read_from(&self.cpu.registers)),
            ResolvedAddress::AddressRegister(register) => {
                Ok(register.read_from(&self.cpu.registers))
            }
            ResolvedAddress::Memory(address)
            | ResolvedAddress::MemoryPostincrement { address, .. } => {
                self.read_bus_long_word(address)
            }
            ResolvedAddress::Immediate(value) => Ok(value),
        }
    }

    #[inline(always)]
    fn read_byte(&mut self, source: AddressingMode) -> ExecuteResult<u8> {
        let resolved_address = self.resolve_address_with_post(source, OpSize::Byte)?;
        let value = self.read_byte_resolved(resolved_address);
        Ok(value)
    }

    #[inline(always)]
    fn read_word(&mut self, source: AddressingMode) -> ExecuteResult<u16> {
        let resolved_address = self.resolve_address_with_post(source, OpSize::Word)?;
        let value = self.read_word_resolved(resolved_address)?;
        Ok(value)
    }

    #[inline(always)]
    fn read_long_word(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        let resolved_address = self.resolve_address_with_post(source, OpSize::LongWord)?;
        let value = self.read_long_word_resolved(resolved_address)?;
        Ok(value)
    }

    #[inline(always)]
    fn write_byte_resolved(&mut self, resolved_address: ResolvedAddress, value: u8) {
        match resolved_address {
            ResolvedAddress::DataRegister(register) => {
                register.write_byte_to(&mut self.cpu.registers, value);
            }
            ResolvedAddress::AddressRegister(register) => {
                register.write_byte_to(&mut self.cpu.registers, value);
            }
            ResolvedAddress::Memory(address)
            | ResolvedAddress::MemoryPostincrement { address, .. } => {
                self.bus.write_byte(address, value);
            }
            ResolvedAddress::Immediate(..) => panic!("cannot write to immediate addressing mode"),
        }
    }

    // Exists for ease of use in macros
    #[allow(clippy::unnecessary_wraps)]
    #[inline(always)]
    fn write_byte_resolved_as_result(
        &mut self,
        resolved_address: ResolvedAddress,
        value: u8,
    ) -> ExecuteResult<()> {
        self.write_byte_resolved(resolved_address, value);
        Ok(())
    }

    #[inline(always)]
    fn write_word_resolved(
        &mut self,
        resolved_address: ResolvedAddress,
        value: u16,
    ) -> ExecuteResult<()> {
        match resolved_address {
            ResolvedAddress::DataRegister(register) => {
                register.write_word_to(&mut self.cpu.registers, value);
            }
            ResolvedAddress::AddressRegister(register) => {
                register.write_word_to(&mut self.cpu.registers, value);
            }
            ResolvedAddress::Memory(address)
            | ResolvedAddress::MemoryPostincrement { address, .. } => {
                self.write_bus_word(address, value)?;
            }
            ResolvedAddress::Immediate(..) => panic!("cannot write to immediate addressing mode"),
        }

        Ok(())
    }

    #[inline(always)]
    fn write_long_word_resolved(
        &mut self,
        resolved_address: ResolvedAddress,
        value: u32,
    ) -> ExecuteResult<()> {
        match resolved_address {
            ResolvedAddress::DataRegister(register) => {
                register.write_long_word_to(&mut self.cpu.registers, value);
            }
            ResolvedAddress::AddressRegister(register) => {
                register.write_long_word_to(&mut self.cpu.registers, value);
            }
            ResolvedAddress::Memory(address)
            | ResolvedAddress::MemoryPostincrement { address, .. } => {
                self.write_bus_long_word(address, value)?;
            }
            ResolvedAddress::Immediate(..) => panic!("cannot write to immediate addressing mode"),
        }

        Ok(())
    }

    #[inline(always)]
    fn write_byte(&mut self, dest: AddressingMode, value: u8) -> ExecuteResult<()> {
        let resolved_address = self.resolve_address(dest, OpSize::Byte)?;
        self.write_byte_resolved(resolved_address, value);
        resolved_address.apply_post(&mut self.cpu.registers);

        Ok(())
    }

    #[inline(always)]
    fn write_word(&mut self, dest: AddressingMode, value: u16) -> ExecuteResult<()> {
        let resolved_address = self.resolve_address(dest, OpSize::Word)?;
        self.write_word_resolved(resolved_address, value)?;
        resolved_address.apply_post(&mut self.cpu.registers);

        Ok(())
    }

    #[inline(always)]
    fn write_long_word(&mut self, dest: AddressingMode, value: u32) -> ExecuteResult<()> {
        let resolved_address = self.resolve_address(dest, OpSize::LongWord)?;
        self.write_long_word_resolved(resolved_address, value)?;
        resolved_address.apply_post(&mut self.cpu.registers);

        Ok(())
    }

    #[inline(always)]
    fn push_stack_u16(&mut self, value: u16) -> ExecuteResult<()> {
        let sp = self.cpu.registers.sp().wrapping_sub(2);
        self.cpu.registers.set_sp(sp);

        self.write_bus_word(sp, value)?;

        Ok(())
    }

    #[inline(always)]
    fn push_stack_u32(&mut self, value: u32) -> ExecuteResult<()> {
        let high_word = (value >> 16) as u16;
        let low_word = value as u16;

        let sp = self.cpu.registers.sp().wrapping_sub(4);
        self.cpu.registers.set_sp(sp);

        self.write_bus_word(sp, high_word)?;
        self.write_bus_word(sp.wrapping_add(2), low_word)?;

        Ok(())
    }

    #[inline(always)]
    fn pop_stack_u16(&mut self) -> ExecuteResult<u16> {
        let sp = self.cpu.registers.sp();
        let value = self.read_bus_word(sp)?;

        self.cpu.registers.set_sp(sp.wrapping_add(2));

        Ok(value)
    }

    #[inline(always)]
    fn pop_stack_u32(&mut self) -> ExecuteResult<u32> {
        let sp = self.cpu.registers.sp();
        let value = self.read_bus_long_word(sp)?;

        self.cpu.registers.set_sp(sp.wrapping_add(4));

        Ok(value)
    }

    fn handle_address_error(&mut self, address: u32, op_type: BusOpType) -> ExecuteResult<()> {
        let sr = self.cpu.registers.status_register();
        let supervisor_mode = self.cpu.registers.supervisor_mode;

        self.cpu.registers.trace_enabled = false;
        self.cpu.registers.set_supervisor_mode(true);

        let dest = self.instruction.and_then(Instruction::dest_addressing_mode);
        let source = self.instruction.and_then(Instruction::source_addressing_mode);

        let pc = match (op_type, dest, source) {
            (BusOpType::Write, Some(AddressingMode::AddressIndirectPredecrement(..)), Some(_)) => {
                self.cpu.registers.pc
            }
            (
                BusOpType::Write,
                Some(AddressingMode::AbsoluteLong),
                Some(
                    AddressingMode::AddressIndirect(..)
                    | AddressingMode::AddressIndirectPostincrement(..)
                    | AddressingMode::AddressIndirectPredecrement(..)
                    | AddressingMode::AddressIndirectDisplacement(..)
                    | AddressingMode::AddressIndirectIndexed(..)
                    | AddressingMode::PcRelativeDisplacement
                    | AddressingMode::PcRelativeIndexed
                    | AddressingMode::AbsoluteShort
                    | AddressingMode::AbsoluteLong,
                ),
            ) => self.cpu.registers.pc.wrapping_sub(4),
            _ => self.cpu.registers.pc.wrapping_sub(2),
        };

        self.push_stack_u32(pc)?;
        self.push_stack_u16(sr)?;
        self.push_stack_u16(self.opcode)?;
        self.push_stack_u32(address)?;

        let rw_bit = (op_type == BusOpType::Read || op_type == BusOpType::Jump)
            ^ matches!(self.instruction, Some(Instruction::MoveFromSr(..)));
        let status_code = match op_type {
            BusOpType::Jump => {
                if supervisor_mode {
                    0x0E
                } else {
                    0x0A
                }
            }
            _ => 0x05,
        };
        let status_word = (self.opcode & 0xFFE0) | (u16::from(rw_bit) << 4) | status_code;
        self.push_stack_u16(status_word)?;

        let vector = self.bus.read_long_word(ADDRESS_ERROR_VECTOR * 4);
        self.jump_to_address(vector)?;

        Ok(())
    }

    fn handle_trap(&mut self, vector: u32, pc: u32) -> ExecuteResult<()> {
        let sr = self.cpu.registers.status_register();
        self.cpu.registers.trace_enabled = false;
        self.cpu.registers.set_supervisor_mode(true);

        self.push_stack_u32(pc)?;
        self.push_stack_u16(sr)?;

        let new_pc = self.bus.read_long_word(vector * 4);
        self.jump_to_address(new_pc)?;

        Ok(())
    }

    fn handle_auto_vectored_interrupt(&mut self, interrupt_level: u8) -> ExecuteResult<u32> {
        let sr = self.cpu.registers.status_register();
        self.cpu.registers.trace_enabled = false;
        self.cpu.registers.set_supervisor_mode(true);
        self.cpu.registers.interrupt_priority_mask = interrupt_level;

        self.push_stack_u32(self.cpu.registers.pc)?;
        self.push_stack_u16(sr)?;

        let vector_addr = AUTO_VECTORED_INTERRUPT_BASE_ADDRESS + 4 * u32::from(interrupt_level);
        let new_pc = self.bus.read_long_word(vector_addr);
        self.jump_to_address(new_pc)?;

        // Auto-vectored interrupt handling takes 49-59 cycles instead of 44:
        //   https://gendev.spritesmind.net/forum/viewtopic.php?t=2202
        // For simplicity, use a constant 54 instead of tracking and synchronizing with E clock.
        // Return 44 here because 10 cycles have already elapsed prior to the interrupt acknowledge
        Ok(44)
    }

    #[inline(always)]
    fn jump_to_address(&mut self, address: u32) -> ExecuteResult<()> {
        self.cpu.registers.pc = address.wrapping_sub(2);
        self.ahead_left = 0;

        if address & 1 != 0 {
            return Err(Exception::AddressError(address, BusOpType::Jump));
        }

        let _ = self.fetch_operand();

        Ok(())
    }

    fn execute(mut self) -> u32 {
        self.cpu.registers.address_error = false;
        self.cpu.registers.last_instruction_was_muldiv = false;

        if let Some(interrupt_level) = self.cpu.registers.pending_interrupt_level {
            self.cpu.registers.pending_interrupt_level = None;
            self.bus.acknowledge_interrupt(interrupt_level);
            self.cpu.registers.stopped = false;

            return match self.handle_auto_vectored_interrupt(interrupt_level) {
                Ok(cycles) => cycles,
                Err(exception) => self.handle_exception(exception),
            };
        }

        // TODO properly handle non-maskable level 7 interrupts?
        let interrupt_level = self.bus.interrupt_level() & 0x07;
        if interrupt_level > self.cpu.registers.interrupt_priority_mask {
            self.cpu.registers.pending_interrupt_level = Some(interrupt_level);

            // The 68000 takes about 10 cycles before it begins to acknowledge a received interrupt:
            //   https://gendev.spritesmind.net/forum/viewtopic.php?t=2202
            // mcd-verificator IRQ tests depend on this 10-cycle delay
            return 10;
        }

        if self.cpu.registers.stopped {
            return 4;
        }

        match self.do_execute() {
            Ok(cycles) => cycles,
            Err(exception) => self.handle_exception(exception),
        }
    }

    fn handle_exception(&mut self, exception: Exception) -> u32 {
        match exception {
            Exception::AddressError(address, op_type) => {
                self.cpu.registers.address_error = true;
                if self.handle_address_error(address, op_type).is_err() {
                    // An address error while handling address error halts the CPU until reset
                    self.cpu.registers.frozen = true;
                }

                // Not completely accurate but close enough; this shouldn't occur in real software
                50
            }
            Exception::PrivilegeViolation => {
                if let Err(Exception::AddressError(address, op_type)) = self
                    .handle_trap(PRIVILEGE_VIOLATION_VECTOR, self.cpu.registers.pc.wrapping_sub(2))
                {
                    return self.handle_exception(Exception::AddressError(address, op_type));
                }

                // TODO what should this actually be?
                34
            }
            Exception::IllegalInstruction(opcode) => {
                // If the highest 4 bits of the opcode are 1010 or 1111, the CPU uses different
                // exception vectors. Zaxxon's Motherbase 2000 (32X) depends on this
                let vector = match opcode >> 12 {
                    0b1010 => LINE_1010_VECTOR,
                    0b1111 => LINE_1111_VECTOR,
                    _ => ILLEGAL_OPCODE_VECTOR,
                };

                if let Err(Exception::AddressError(address, op_type)) =
                    self.handle_trap(vector, self.cpu.registers.pc.wrapping_sub(2))
                {
                    return self.handle_exception(Exception::AddressError(address, op_type));
                }

                34
            }
            Exception::DivisionByZero { cycles } => {
                if let Err(Exception::AddressError(address, op_type)) =
                    self.handle_trap(DIVIDE_BY_ZERO_VECTOR, self.cpu.registers.pc)
                {
                    return self.handle_exception(Exception::AddressError(address, op_type));
                }

                38 + cycles
            }
            Exception::Trap(vector) => {
                if let Err(Exception::AddressError(address, op_type)) =
                    self.handle_trap(vector, self.cpu.registers.pc)
                {
                    return self.handle_exception(Exception::AddressError(address, op_type));
                }

                34
            }
            Exception::CheckRegister { cycles } => {
                if let Err(Exception::AddressError(address, op_type)) =
                    self.handle_trap(CHECK_REGISTER_VECTOR, self.cpu.registers.pc)
                {
                    return self.handle_exception(Exception::AddressError(address, op_type));
                }

                30 + cycles
            }
        }
    }
}

const RESET_CYCLES: u32 = 132;

/// A 68000.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct M68000 {
    registers: Registers,
    halted: bool,
    allow_tas_writes: bool,
}

impl M68000 {
    /// A processor that has not been reset. `allow_tas_writes` says whether TAS can write to
    /// memory, which it cannot on the Mega Drive's main bus.
    #[must_use]
    pub fn new(allow_tas_writes: bool) -> Self {
        Self { registers: Registers::new(), halted: false, allow_tas_writes }
    }

    fn reset(&mut self, bus: &mut impl BusInterface) {
        // Reset the upper word of the status register
        self.registers.set_supervisor_mode(true);
        self.registers.trace_enabled = false;
        self.registers.interrupt_priority_mask = DEFAULT_INTERRUPT_MASK;

        self.registers.stopped = false;
        self.registers.frozen = false;

        // Read SSP from $000000 and PC from $000004
        self.registers.set_sp(bus.read_long_word(0));
        self.registers.pc = bus.read_long_word(4);

        self.populate_prefetch(bus);
    }

    fn populate_prefetch(&mut self, bus: &mut impl BusInterface) {
        let mut executor = InstructionExecutor::new(self, bus);
        if let Err(exception) = executor.jump_to_address(executor.cpu.registers.pc) {
            executor.handle_exception(exception);
        }
    }

    /// D0 to D7.
    #[must_use]
    pub fn data_registers(&self) -> [u32; 8] {
        *self.registers.general.first_chunk().expect("there are 16")
    }

    /// Sets D0 to D7.
    pub fn set_data_registers(&mut self, registers: [u32; 8]) {
        self.registers.general[..8].copy_from_slice(&registers);
    }

    /// A0 to A6.
    #[must_use]
    pub fn address_registers(&self) -> [u32; 7] {
        *self.registers.general[8..].first_chunk().expect("there are 16")
    }

    /// A7 in user mode.
    #[must_use]
    pub fn user_stack_pointer(&self) -> u32 {
        self.registers.stack_pointers().0
    }

    /// A7 in supervisor mode.
    #[must_use]
    pub fn supervisor_stack_pointer(&self) -> u32 {
        self.registers.stack_pointers().1
    }

    /// A7, in the mode that the processor is in.
    #[must_use]
    pub fn stack_pointer(&self) -> u32 {
        self.registers.sp()
    }

    /// Sets A7 of supervisor mode.
    pub fn set_supervisor_stack_pointer(&mut self, ssp: u32) {
        let (usp, _) = self.registers.stack_pointers();
        self.registers.set_stack_pointers(usp, ssp);
    }

    /// Sets A0 to A6, and A7 of both modes.
    pub fn set_address_registers(&mut self, registers: [u32; 7], usp: u32, ssp: u32) {
        self.registers.general[8..SP].copy_from_slice(&registers);
        self.registers.set_stack_pointers(usp, ssp);
    }

    /// The status register.
    #[must_use]
    pub fn status_register(&self) -> u16 {
        self.registers.status_register()
    }

    /// Sets the status register.
    pub fn set_status_register(&mut self, status_register: u16) {
        self.registers.set_status_register(status_register);
    }

    /// The program counter.
    #[must_use]
    pub fn pc(&self) -> u32 {
        self.registers.pc
    }

    /// Goes on from this address, and reads its first word.
    pub fn set_pc(&mut self, pc: u32, bus: &mut impl BusInterface) {
        self.registers.pc = pc;
        self.populate_prefetch(bus);
    }

    /// Whether the last instruction ended in an address error.
    #[must_use]
    pub fn address_error(&self) -> bool {
        self.registers.address_error
    }

    /// True if the most recently executed instruction was MULU, MULS, DIVU, or DIVS
    #[inline]
    #[must_use]
    pub fn last_instruction_was_mul_or_div(&self) -> bool {
        self.registers.last_instruction_was_muldiv
    }

    /// The next word of the program, which is already read.
    #[inline]
    #[must_use]
    pub fn next_opcode(&self) -> u16 {
        self.registers.prefetch
    }

    /// Whether the next step is one of an interrupt, when the bus has this level.
    #[inline]
    #[must_use]
    pub fn takes_interrupt(&self, level: u8) -> bool {
        self.registers.pending_interrupt_level.is_some()
            || level & 7 > self.registers.interrupt_priority_mask
    }

    /// Whether it runs instructions: it does not after STOP, or when it is halted for good.
    #[inline]
    #[must_use]
    pub fn is_running(&self) -> bool {
        !self.registers.stopped && !self.registers.frozen
    }

    /// Runs one instruction, or one step of an interrupt or a reset, and gives its cycles.
    #[inline]
    pub fn execute_instruction<B: BusInterface>(&mut self, bus: &mut B) -> u32 {
        if bus.reset() {
            self.reset(bus);
            return RESET_CYCLES;
        }

        if bus.halt() || self.registers.frozen {
            return 1;
        }

        if self.registers.pending_interrupt_level.is_none()
            && !self.registers.stopped
            && bus.interrupt_level() & 7 <= self.registers.interrupt_priority_mask
            && let Some(ahead) = bus.ahead(self.registers.pc.wrapping_add(2))
        {
            self.registers.address_error = false;
            self.registers.last_instruction_was_muldiv = false;
            return handlers::run(self, bus, ahead);
        }

        self.execute_alone(bus)
    }

    /// Runs an instruction whose words are not read together, or a step of an interrupt.
    #[cold]
    #[inline(never)]
    fn execute_alone<B: BusInterface>(&mut self, bus: &mut B) -> u32 {
        InstructionExecutor::new(self, bus).execute()
    }

    /// Whether both have the same in all that a state has, and so do the same from now on when
    /// they read the same.
    #[must_use]
    pub fn is_same(&self, other: &Self) -> bool {
        self.registers == other.registers && self.halted == other.halted
    }
}

impl Stateful for ConditionCodes {
    fn state(&mut self, io: &mut StateIo) {
        let mut bits = u8::from(*self);
        bits.state(io);
        if io.loading() {
            *self = bits.into();
        }
    }
}

impl Stateful for Registers {
    fn state(&mut self, io: &mut StateIo) {
        for register in &mut self.general[..SP] {
            register.state(io);
        }
        let (mut usp, mut ssp) = self.stack_pointers();
        usp.state(io);
        ssp.state(io);
        self.pc.state(io);
        self.prefetch.state(io);
        self.ccr.state(io);
        self.interrupt_priority_mask.state(io);
        self.pending_interrupt_level.state(io);
        self.supervisor_mode.state(io);
        self.trace_enabled.state(io);
        self.address_error.state(io);
        self.last_instruction_was_muldiv.state(io);
        self.stopped.state(io);
        self.frozen.state(io);
        if io.loading() {
            self.set_stack_pointers(usp, ssp);
            // Both have three bits. A damaged state must not give a vector that is not there.
            self.interrupt_priority_mask &= 7;
            self.pending_interrupt_level = self.pending_interrupt_level.map(|level| level & 7);
        }
    }
}

/// Whether TAS can write is how the processor is connected, and is not in a state.
impl Stateful for M68000 {
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"M68K", 1, |io, _| {
            self.registers.state(io);
            self.halted.state(io);
        });
    }
}

#[cfg(test)]
mod tests;
