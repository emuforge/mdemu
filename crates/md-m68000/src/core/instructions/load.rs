//! Instructions that move values.

use crate::BusInterface;
use crate::core::instructions::{Direction, UspDirection};
use crate::core::{
    AddressRegister, AddressingMode, ConditionCodes, DataRegister, Exception, ExecuteResult,
    InstructionExecutor, OpSize, ResolvedAddress,
};
use md_bits::SignBit;

macro_rules! impl_move {
    ($name:ident, $read_method:ident, $write_method:ident, $size:expr) => {
        #[inline(always)]
        pub(super) fn $name(
            &mut self,
            source: AddressingMode,
            dest: AddressingMode,
        ) -> ExecuteResult<u32> {
            let value = self.$read_method(source)?;

            if !dest.is_address_direct() {
                self.cpu.registers.ccr = ConditionCodes {
                    carry: false,
                    overflow: false,
                    zero: value == 0,
                    negative: value.sign_bit(),
                    ..self.cpu.registers.ccr
                };
            }

            self.$write_method(dest, value)?;

            // -(An) destinations take 2 fewer cycles than they do in other operations
            let base_cycles = match dest {
                AddressingMode::AddressIndirectPredecrement(..) => 2,
                _ => 4,
            };

            Ok(base_cycles
                + source.address_calculation_cycles($size)
                + dest.address_calculation_cycles($size))
        }
    };
}

macro_rules! impl_exg {
    ($name:ident, $tx:ty, $ty:ty) => {
        pub(super) fn $name(&mut self, rx: $tx, ry: $ty) -> u32 {
            let x_val = rx.read_from(&self.cpu.registers);
            let y_val = ry.read_from(&self.cpu.registers);

            rx.write_long_word_to(&mut self.cpu.registers, y_val);
            ry.write_long_word_to(&mut self.cpu.registers, x_val);

            6
        }
    };
}

impl<B: BusInterface> InstructionExecutor<'_, '_, B> {
    #[inline(always)]
    fn write_long_word_for_move(&mut self, dest: AddressingMode, value: u32) -> ExecuteResult<()> {
        match dest {
            AddressingMode::AddressIndirectPredecrement(register) => {
                let high_word = (value >> 16) as u16;
                let low_word = value as u16;

                let address = register.read_from(&self.cpu.registers).wrapping_sub(2);
                register.write_long_word_to(&mut self.cpu.registers, address);
                self.write_bus_word(address, low_word)?;

                let address = address.wrapping_sub(2);
                register.write_long_word_to(&mut self.cpu.registers, address);
                self.write_bus_word(address, high_word)?;

                Ok(())
            }
            _ => self.write_long_word(dest, value),
        }
    }

    impl_move!(move_byte, read_byte, write_byte, OpSize::Byte);
    impl_move!(move_word, read_word, write_word, OpSize::Word);
    impl_move!(move_long_word, read_long_word, write_long_word_for_move, OpSize::LongWord);

    pub(super) fn move_from_sr(&mut self, dest: AddressingMode) -> ExecuteResult<u32> {
        let dest_resolved = self.resolve_address_with_post(dest, OpSize::Word)?;
        self.write_word_resolved(dest_resolved, self.cpu.registers.status_register())?;

        Ok(if dest.is_data_direct() {
            6
        } else {
            8 + dest.address_calculation_cycles(OpSize::Word)
        })
    }

    pub(super) fn move_to_ccr(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        let value = self.read_word(source)?;

        self.cpu.registers.ccr = (value as u8).into();

        Ok(12 + source.address_calculation_cycles(OpSize::Word))
    }

    #[inline(always)]
    pub(super) fn move_to_sr(&mut self, source: AddressingMode) -> ExecuteResult<u32> {
        if !self.cpu.registers.supervisor_mode {
            return Err(Exception::PrivilegeViolation);
        }

        let value = self.read_word(source)?;

        self.cpu.registers.set_status_register(value);

        Ok(12 + source.address_calculation_cycles(OpSize::Word))
    }

    #[inline(always)]
    pub(super) fn moveq(&mut self, data: i8, register: DataRegister) -> u32 {
        register.write_long_word_to(&mut self.cpu.registers, data as u32);

        self.cpu.registers.ccr = ConditionCodes {
            carry: false,
            overflow: false,
            zero: data == 0,
            negative: data < 0,
            ..self.cpu.registers.ccr
        };

        4
    }

    pub(super) fn move_usp(
        &mut self,
        direction: UspDirection,
        register: AddressRegister,
    ) -> ExecuteResult<u32> {
        if !self.cpu.registers.supervisor_mode {
            return Err(Exception::PrivilegeViolation);
        }

        match direction {
            UspDirection::RegisterToUsp => {
                let value = register.read_from(&self.cpu.registers);
                // This is supervisor mode, so the other one is A7 of user mode
                self.cpu.registers.other_sp = value;
            }
            UspDirection::UspToRegister => {
                let usp = self.cpu.registers.other_sp;
                register.write_long_word_to(&mut self.cpu.registers, usp);
            }
        }

        Ok(4)
    }

    #[inline(always)]
    pub(super) fn movem(
        &mut self,
        size: OpSize,
        addressing_mode: AddressingMode,
        direction: Direction,
    ) -> ExecuteResult<u32> {
        let mut registers = self.fetch_operand()?;
        let count = registers.count_ones();
        let count_cycles = match size {
            OpSize::Word => 4 * count,
            OpSize::LongWord => 8 * count,
            OpSize::Byte => panic!("MOVEM does not support size byte"),
        };
        if let AddressingMode::AddressIndirectPredecrement(register) = addressing_mode {
            self.movem_predecrement(size, register, registers)?;
            return Ok(8 + count_cycles);
        }

        let resolved_address = self.resolve_address(addressing_mode, size)?;

        let (mut address, postinc_register) = match resolved_address {
            ResolvedAddress::Memory(address) => (address, None),
            ResolvedAddress::MemoryPostincrement { address, register, .. } => {
                (address, Some(register))
            }
            _ => panic!("MOVEM only supports addressing modes that resolve to a memory address"),
        };

        match direction {
            Direction::RegisterToMemory => {
                while registers != 0 {
                    let value = self.cpu.registers.general[next_register(&mut registers)];
                    if size == OpSize::Word {
                        self.write_bus_word(address, value as u16)?;
                        address = address.wrapping_add(2);
                    } else {
                        self.write_bus_long_word(address, value)?;
                        address = address.wrapping_add(4);
                    }
                }

                Ok(4 + addressing_mode.address_calculation_cycles(OpSize::Word) + count_cycles)
            }
            Direction::MemoryToRegister => {
                if let Some(register) = postinc_register
                    && registers != 0
                {
                    // Only the first read can end in an address error, which leaves it like this
                    register.write_long_word_to(&mut self.cpu.registers, address.wrapping_add(2));
                }

                while registers != 0 {
                    let register = next_register(&mut registers);
                    let value = if size == OpSize::Word {
                        self.read_bus_word(address)? as i16 as u32
                    } else {
                        self.read_bus_long_word(address)?
                    };
                    self.cpu.registers.general[register] = value;
                    address = address.wrapping_add(if size == OpSize::Word { 2 } else { 4 });
                }

                // Spurious read at the end of memory-to-register MOVEM (based on test ROM)
                self.read_bus_word(address)?;

                // This is also so when it was one of the registers
                if let Some(register) = postinc_register {
                    register.write_long_word_to(&mut self.cpu.registers, address);
                }

                Ok(8 + addressing_mode.address_calculation_cycles(OpSize::Word) + count_cycles)
            }
        }
    }

    /// The bits are in the other order, so that the last register is the first one.
    #[inline(always)]
    fn movem_predecrement(
        &mut self,
        size: OpSize,
        predec_register: AddressRegister,
        mut registers: u16,
    ) -> ExecuteResult<()> {
        let mut address = predec_register.read_from(&self.cpu.registers);

        while registers != 0 {
            let value = self.cpu.registers.general[15 - next_register(&mut registers)];
            address = address.wrapping_sub(2);
            self.write_bus_word(address, value as u16)?;
            if size == OpSize::LongWord {
                address = address.wrapping_sub(2);
                self.write_bus_word(address, (value >> 16) as u16)?;
            }
        }

        predec_register.write_long_word_to(&mut self.cpu.registers, address);

        Ok(())
    }

    pub(super) fn movep(
        &mut self,
        size: OpSize,
        d_register: DataRegister,
        a_register: AddressRegister,
        direction: Direction,
    ) -> ExecuteResult<u32> {
        let extension = self.fetch_operand()?;
        let displacement = extension as i16;
        let address = a_register.read_from(&self.cpu.registers).wrapping_add(displacement as u32);

        match (size, direction) {
            (OpSize::Word, Direction::RegisterToMemory) => {
                let value = d_register.read_from(&self.cpu.registers);
                let [msb, lsb] = (value as u16).to_be_bytes();
                self.bus.write_byte(address, msb);
                self.bus.write_byte(address.wrapping_add(2), lsb);
            }
            (OpSize::Word, Direction::MemoryToRegister) => {
                let msb = self.bus.read_byte(address);
                let lsb = self.bus.read_byte(address.wrapping_add(2));
                d_register.write_word_to(&mut self.cpu.registers, u16::from_be_bytes([msb, lsb]));
            }
            (OpSize::LongWord, Direction::RegisterToMemory) => {
                let value = d_register.read_from(&self.cpu.registers);
                let mut address = address;
                for byte in value.to_be_bytes() {
                    self.bus.write_byte(address, byte);
                    address = address.wrapping_add(2);
                }
            }
            (OpSize::LongWord, Direction::MemoryToRegister) => {
                let b3 = self.bus.read_byte(address);
                let b2 = self.bus.read_byte(address.wrapping_add(2));
                let b1 = self.bus.read_byte(address.wrapping_add(4));
                let b0 = self.bus.read_byte(address.wrapping_add(6));
                let value = u32::from_be_bytes([b3, b2, b1, b0]);
                d_register.write_long_word_to(&mut self.cpu.registers, value);
            }
            (OpSize::Byte, _) => panic!("MOVEP does not support size byte"),
        }

        Ok(match size {
            OpSize::Word => 16,
            OpSize::LongWord => 24,
            OpSize::Byte => panic!("MOVEP does not support size byte"),
        })
    }

    impl_exg!(exg_data, DataRegister, DataRegister);
    impl_exg!(exg_address, AddressRegister, AddressRegister);
    impl_exg!(exg_data_address, DataRegister, AddressRegister);
}

/// Takes the lowest bit away, and gives its number, which is the one of a register.
#[inline(always)]
fn next_register(registers: &mut u16) -> usize {
    let register = registers.trailing_zeros() as usize;
    *registers &= *registers - 1;
    register & 15
}
