//! Branches, jumps, returns and traps.

use crate::BusInterface;
use crate::core::instructions::BranchCondition;
use crate::core::{
    AddressRegister, AddressingMode, ConditionCodes, DataRegister, Exception, ExecuteResult,
    InstructionExecutor, OpSize, ResolvedAddress,
};

const TRAP_VECTOR_OFFSET: u32 = 32;
const OVERFLOW_VECTOR: u32 = 7;

impl<B: BusInterface> InstructionExecutor<'_, '_, B> {
    #[inline(always)]
    fn resolve_to_memory_address(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        let resolved = self.resolve_address(source, OpSize::LongWord)?;
        let ResolvedAddress::Memory(address) = resolved else {
            panic!(
                "effective address operations should only accept addressing modes that resolve to an effective address"
            );
        };

        Ok(address)
    }

    #[inline(always)]
    pub(super) fn lea(
        &mut self,
        source: AddressingMode,
        register: AddressRegister,
    ) -> ExecuteResult<u32> {
        let address = self.resolve_to_memory_address(source)?;
        register.write_long_word_to(&mut self.cpu.registers, address);

        Ok(effective_address_cycles(source))
    }

    #[inline(always)]
    pub(super) fn pea(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        let address = self.resolve_to_memory_address(source)?;
        self.push_stack_u32(address)?;

        Ok(8 + effective_address_cycles(source))
    }

    #[inline(always)]
    pub(super) fn jmp(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        let address = self.resolve_to_memory_address(source)?;
        self.jump_to_address(address)?;

        Ok(jump_cycles(source))
    }

    #[inline(always)]
    pub(super) fn jsr(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        let address = self.resolve_to_memory_address(source)?;
        let old_pc = self.cpu.registers.pc;
        self.jump_to_address(address)?;
        self.push_stack_u32(old_pc)?;

        Ok(8 + jump_cycles(source))
    }

    #[inline(always)]
    pub(super) fn link(&mut self, register: AddressRegister) -> ExecuteResult<u32> {
        let extension = self.fetch_operand()?;
        let displacement = extension as i16;

        if register.is_stack_pointer() {
            self.push_stack_u32(self.cpu.registers.sp().wrapping_sub(4))?;
        } else {
            self.push_stack_u32(register.read_from(&self.cpu.registers))?;
        }

        let sp = self.cpu.registers.sp();
        register.write_long_word_to(&mut self.cpu.registers, sp);
        self.cpu.registers.set_sp(sp.wrapping_add(displacement as u32));

        Ok(16)
    }

    #[inline(always)]
    pub(super) fn unlk(&mut self, register: AddressRegister) -> ExecuteResult<u32> {
        self.cpu.registers.set_sp(register.read_from(&self.cpu.registers));

        let address = self.pop_stack_u32()?;
        register.write_long_word_to(&mut self.cpu.registers, address);

        Ok(12)
    }

    #[inline(always)]
    pub(super) fn ret(&mut self, restore_ccr: bool) -> ExecuteResult<u32> {
        if restore_ccr {
            let word = self.pop_stack_u16()?;
            self.cpu.registers.ccr = (word as u8).into();
        }

        let pc = self.pop_stack_u32()?;
        self.jump_to_address(pc)?;

        Ok(if restore_ccr { 20 } else { 16 })
    }

    #[inline(always)]
    pub(super) fn rte(&mut self) -> ExecuteResult<u32> {
        if !self.cpu.registers.supervisor_mode {
            return Err(Exception::PrivilegeViolation);
        }

        let sr = self.pop_stack_u16()?;

        let pc = self.pop_stack_u32()?;
        self.cpu.registers.set_status_register(sr);
        self.jump_to_address(pc)?;

        Ok(20)
    }

    pub(super) fn trapv(&self) -> ExecuteResult<u32> {
        if self.cpu.registers.ccr.overflow { Err(Exception::Trap(OVERFLOW_VECTOR)) } else { Ok(4) }
    }

    pub(super) fn chk(
        &mut self,
        register: DataRegister,
        source: AddressingMode,
    ) -> ExecuteResult<u32> {
        let upper_bound = self.read_word(source)? as i16;

        let value = register.read_from(&self.cpu.registers) as i16;

        self.cpu.registers.ccr =
            ConditionCodes { carry: false, overflow: false, zero: false, ..self.cpu.registers.ccr };

        let address_cycles = source.address_calculation_cycles(OpSize::Word);

        if value > upper_bound {
            self.cpu.registers.ccr.negative = value < 0;
            Err(Exception::CheckRegister { cycles: address_cycles + 8 })
        } else if value < 0 {
            self.cpu.registers.ccr.negative = true;
            Err(Exception::CheckRegister { cycles: address_cycles + 10 })
        } else {
            Ok(address_cycles + 10)
        }
    }

    /// `displacement` is the one of the opcode. When that is none, it is the word after it.
    #[inline(always)]
    fn fetch_branch_displacement(&mut self, displacement: Option<i8>) -> ExecuteResult<i16> {
        match displacement {
            Some(displacement) => Ok(displacement.into()),
            None => Ok(self.fetch_operand()? as i16),
        }
    }

    pub(super) fn branch(
        &mut self,
        condition: BranchCondition,
        displacement: i8,
    ) -> ExecuteResult<u32> {
        self.branch_by(condition, (displacement != 0).then_some(displacement))
    }

    #[inline(always)]
    pub(super) fn branch_by(
        &mut self,
        condition: BranchCondition,
        in_opcode: Option<i8>,
    ) -> ExecuteResult<u32> {
        let pc = self.cpu.registers.pc;
        let displacement = self.fetch_branch_displacement(in_opcode)?;

        if condition.check(self.cpu.registers.ccr) {
            let address = pc.wrapping_add(displacement as u32);
            self.jump_to_address(address)?;

            Ok(10)
        } else if in_opcode.is_none() {
            Ok(12)
        } else {
            Ok(8)
        }
    }

    pub(super) fn bsr(&mut self, displacement: i8) -> ExecuteResult<u32> {
        self.bsr_by((displacement != 0).then_some(displacement))
    }

    #[inline(always)]
    pub(super) fn bsr_by(&mut self, in_opcode: Option<i8>) -> ExecuteResult<u32> {
        let pc = self.cpu.registers.pc;
        let displacement = self.fetch_branch_displacement(in_opcode)?;

        self.push_stack_u32(self.cpu.registers.pc)?;

        let address = pc.wrapping_add(displacement as u32);
        self.jump_to_address(address)?;

        Ok(18)
    }

    #[inline(always)]
    pub(super) fn dbcc(
        &mut self,
        condition: BranchCondition,
        register: DataRegister,
    ) -> ExecuteResult<u32> {
        let pc = self.cpu.registers.pc;
        let displacement = self.fetch_operand()? as i16;

        if !condition.check(self.cpu.registers.ccr) {
            let value = register.read_from(&self.cpu.registers) as u16;
            register.write_word_to(&mut self.cpu.registers, value.wrapping_sub(1));

            if value != 0 {
                let address = pc.wrapping_add(displacement as u32);
                self.jump_to_address(address)?;

                Ok(10)
            } else {
                Ok(14)
            }
        } else {
            Ok(12)
        }
    }

    #[inline(always)]
    pub(super) fn scc(
        &mut self,
        condition: BranchCondition,
        dest: AddressingMode,
    ) -> ExecuteResult<u32> {
        let cc = condition.check(self.cpu.registers.ccr);
        let value = if cc { 0xFF } else { 0x00 };

        self.write_byte(dest, value)?;

        Ok(if dest.is_data_direct() {
            4 + if cc { 2 } else { 0 }
        } else {
            8 + dest.address_calculation_cycles(OpSize::Byte)
        })
    }

    /// RESET resets the devices on the bus, which no game here uses, so it only takes its time.
    /// It is privileged (M68000 Family Programmer's Reference Manual), which the base does not
    /// check. SingleStepTests' RESET cases in user mode show it too.
    pub(super) fn reset_devices(&mut self) -> ExecuteResult<u32> {
        if !self.cpu.registers.supervisor_mode {
            return Err(Exception::PrivilegeViolation);
        }

        Ok(132)
    }

    pub(super) fn stop(&mut self) -> ExecuteResult<u32> {
        if !self.cpu.registers.supervisor_mode {
            return Err(Exception::PrivilegeViolation);
        }

        let sr = self.fetch_operand()?;
        self.cpu.registers.set_status_register(sr);
        self.cpu.registers.stopped = true;

        Ok(4)
    }
}

#[inline(always)]
fn jump_cycles(addressing_mode: AddressingMode) -> u32 {
    match addressing_mode {
        AddressingMode::AddressIndirect(..) => 8,
        AddressingMode::AddressIndirectDisplacement(..)
        | AddressingMode::PcRelativeDisplacement
        | AddressingMode::AbsoluteShort => 10,
        AddressingMode::AddressIndirectIndexed(..) | AddressingMode::PcRelativeIndexed => 14,
        AddressingMode::AbsoluteLong => 12,
        _ => panic!("invalid jump addressing mode: {addressing_mode:?}"),
    }
}

#[inline(always)]
fn effective_address_cycles(addressing_mode: AddressingMode) -> u32 {
    match addressing_mode {
        AddressingMode::AddressIndirectIndexed(..) | AddressingMode::PcRelativeIndexed => 12,
        _ => addressing_mode.address_calculation_cycles(OpSize::Byte),
    }
}

pub(super) const fn nop() -> u32 {
    4
}

pub(super) fn trap(vector: u32) -> ExecuteResult<u32> {
    Err(Exception::Trap(TRAP_VECTOR_OFFSET + vector))
}
