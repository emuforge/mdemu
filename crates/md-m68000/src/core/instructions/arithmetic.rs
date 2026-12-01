//! Arithmetic and comparisons.

use crate::BusInterface;
use crate::core::{
    AddressRegister, AddressingMode, ConditionCodes, DataRegister, Exception, ExecuteResult,
    InstructionExecutor, OpSize, ResolvedAddress,
};
use md_bits::{GetBit, SignBit};

macro_rules! impl_extend_op_method {
    ($name:ident, $read_method:ident, $write_method:ident, $op_fn:ident, $size:expr) => {
        fn $name(&mut self, source: AddressingMode, dest: AddressingMode) -> ExecuteResult<u32> {
            let (_, operand_r) = self.$read_method(source)?;
            let (dest_resolved, operand_l) = self.$read_method(dest)?;

            let (value, carry, overflow) =
                $op_fn(operand_l, operand_r, self.cpu.registers.ccr.extend);

            self.cpu.registers.ccr = ConditionCodes {
                carry,
                overflow,
                zero: self.cpu.registers.ccr.zero && value == 0,
                negative: value.sign_bit(),
                extend: carry,
            };

            self.$write_method(dest_resolved, value)?;

            // ADDX and SUBX only support Dx,Dy and -(Ax),-(Ay)
            Ok(match ($size, source) {
                (OpSize::Byte | OpSize::Word, AddressingMode::DataDirect(..)) => 4,
                (OpSize::LongWord, AddressingMode::DataDirect(..)) => 8,
                (OpSize::Byte | OpSize::Word, _) => 18,
                (OpSize::LongWord, _) => 30,
            })
        }
    };
}

macro_rules! impl_op_method {
    ($name:ident, $aname:ident, $xname:ident, $read_method:ident, $read_resolved_method:ident, $write_method:ident, $op_fn:ident, $size:expr) => {
        #[inline(always)]
        pub(super) fn $name(
            &mut self,
            source: AddressingMode,
            dest: AddressingMode,
            with_extend: bool,
        ) -> ExecuteResult<u32> {
            if with_extend {
                return self.$xname(source, dest);
            }

            if let AddressingMode::AddressDirect(register) = dest {
                return self.$aname($size, source, register);
            }

            let operand_r = self.$read_method(source)?;

            let dest_resolved = self.resolve_address_with_post(dest, $size)?;
            let operand_l = self.$read_resolved_method(dest_resolved)?;

            let (value, carry, overflow) = $op_fn(operand_l, operand_r, false);

            if !dest.is_address_direct() {
                self.cpu.registers.ccr = ConditionCodes {
                    carry,
                    overflow,
                    zero: value == 0,
                    negative: value.sign_bit(),
                    extend: carry,
                };
            }

            self.$write_method(dest_resolved, value)?;

            Ok(super::binary_op_cycles($size, source, dest))
        }
    };
}

macro_rules! impl_neg {
    ($name:ident, $read_method:ident, $write_method:ident, $sub_fn:ident, $size:expr) => {
        #[inline(always)]
        pub(super) fn $name(
            &mut self,
            dest: AddressingMode,
            with_extend: bool,
        ) -> ExecuteResult<u32> {
            let dest_resolved = self.resolve_address_with_post(dest, $size)?;
            let operand_r = self.$read_method(dest_resolved)?;
            let extend = with_extend && self.cpu.registers.ccr.extend;
            let (difference, carry, overflow) = $sub_fn(0, operand_r, extend);

            self.cpu.registers.ccr = ConditionCodes {
                carry,
                overflow,
                zero: (!with_extend || self.cpu.registers.ccr.zero) && difference == 0,
                negative: difference.sign_bit(),
                extend: carry,
            };

            self.$write_method(dest_resolved, difference)?;

            Ok(super::unary_op_cycles($size, dest))
        }
    };
}

macro_rules! impl_cmp {
    ($name:ident, $read_method:ident, $cmp_fn:ident, $cycles_fn:ident, $size:expr) => {
        #[inline(always)]
        pub(super) fn $name(
            &mut self,
            source: AddressingMode,
            dest: AddressingMode,
        ) -> ExecuteResult<u32> {
            if let AddressingMode::AddressDirect(dest) = dest {
                return self.cmpa($size, source, dest);
            }

            let source_operand = self.$read_method(source)?;
            let dest_operand = self.$read_method(dest)?;

            $cmp_fn(source_operand, dest_operand, &mut self.cpu.registers.ccr);

            let cycles = $cycles_fn(source, dest);
            Ok(cycles)
        }
    };
}

macro_rules! impl_cmp_cycles_byte_word {
    ($name:ident, $size:expr) => {
        #[inline(always)]
        pub(super) fn $name(source: AddressingMode, dest: AddressingMode) -> u32 {
            match (source, dest) {
                // CMPM.b / CMPM.w
                (
                    AddressingMode::AddressIndirectPostincrement(..),
                    AddressingMode::AddressIndirectPostincrement(..),
                ) => 12,
                // CMPI.b / CMPI.w
                (AddressingMode::Immediate, AddressingMode::DataDirect(..)) => 8,
                (AddressingMode::Immediate, _) => super::binary_op_cycles($size, source, dest) - 4,
                // CMP
                _ => super::binary_op_cycles($size, source, dest),
            }
        }
    };
}

impl_cmp_cycles_byte_word!(cmp_cycles_byte, OpSize::Byte);
impl_cmp_cycles_byte_word!(cmp_cycles_word, OpSize::Word);

#[inline(always)]
pub(super) fn cmp_cycles_long_word(source: AddressingMode, dest: AddressingMode) -> u32 {
    match (source, dest) {
        // CMPM.l
        (
            AddressingMode::AddressIndirectPostincrement(..),
            AddressingMode::AddressIndirectPostincrement(..),
        ) => 20,
        // CMPI.l
        (AddressingMode::Immediate, AddressingMode::DataDirect(..)) => 14,
        (AddressingMode::Immediate, _) => {
            super::binary_op_cycles(OpSize::LongWord, source, dest) - 8
        }
        // CMP
        (
            AddressingMode::DataDirect(..) | AddressingMode::AddressDirect(..),
            AddressingMode::DataDirect(..),
        ) => 6,
        _ => super::binary_op_cycles(OpSize::LongWord, source, dest),
    }
}

impl<B: BusInterface> InstructionExecutor<'_, '_, B> {
    fn read_byte_for_extend(
        &mut self,
        source: AddressingMode,
    ) -> ExecuteResult<(ResolvedAddress, u8)> {
        let address = self.resolve_address_with_post(source, OpSize::Byte)?;
        let byte = self.read_byte_resolved(address);
        Ok((address, byte))
    }

    fn read_word_for_extend(
        &mut self,
        source: AddressingMode,
    ) -> ExecuteResult<(ResolvedAddress, u16)> {
        let address = self.resolve_address_with_post(source, OpSize::Word)?;
        let word = self.read_word_resolved(address)?;
        Ok((address, word))
    }

    fn read_long_word_for_extend(
        &mut self,
        source: AddressingMode,
    ) -> ExecuteResult<(ResolvedAddress, u32)> {
        match source {
            AddressingMode::AddressIndirectPredecrement(register) => {
                let address = register.read_from(&self.cpu.registers).wrapping_sub(2);
                register.write_long_word_to(&mut self.cpu.registers, address);
                let low_word = self.read_bus_word(address)?;

                let address = address.wrapping_sub(2);
                register.write_long_word_to(&mut self.cpu.registers, address);
                let high_word = self.read_bus_word(address)?;

                let value = (u32::from(high_word) << 16) | u32::from(low_word);
                Ok((ResolvedAddress::Memory(address), value))
            }
            _ => {
                let address = self.resolve_address_with_post(source, OpSize::LongWord)?;
                let value = self.read_long_word_resolved(address)?;
                Ok((address, value))
            }
        }
    }

    #[inline(always)]
    fn read_address_operand(&mut self, size: OpSize, source: AddressingMode) -> ExecuteResult<u32> {
        let value = match size {
            OpSize::Word => self.read_word(source)? as i16 as u32,
            OpSize::LongWord => self.read_long_word(source)?,
            OpSize::Byte => panic!("ADDA does not support bytes"),
        };
        Ok(value)
    }

    #[inline(always)]
    fn adda(
        &mut self,
        size: OpSize,
        source: AddressingMode,
        dest: AddressRegister,
    ) -> ExecuteResult<u32> {
        let operand_r = self.read_address_operand(size, source)?;
        let operand_l = dest.read_from(&self.cpu.registers);

        let sum = operand_l.wrapping_add(operand_r);
        dest.write_long_word_to(&mut self.cpu.registers, sum);

        Ok(super::binary_op_cycles(size, source, AddressingMode::AddressDirect(dest)))
    }

    impl_extend_op_method!(
        addx_byte,
        read_byte_for_extend,
        write_byte_resolved_as_result,
        add_bytes,
        OpSize::Byte
    );
    impl_extend_op_method!(
        addx_word,
        read_word_for_extend,
        write_word_resolved,
        add_words,
        OpSize::Word
    );
    impl_extend_op_method!(
        addx_long_word,
        read_long_word_for_extend,
        write_long_word_resolved,
        add_long_words,
        OpSize::LongWord
    );

    impl_op_method!(
        add_byte,
        adda,
        addx_byte,
        read_byte,
        read_byte_resolved_as_result,
        write_byte_resolved_as_result,
        add_bytes,
        OpSize::Byte
    );
    impl_op_method!(
        add_word,
        adda,
        addx_word,
        read_word,
        read_word_resolved,
        write_word_resolved,
        add_words,
        OpSize::Word
    );
    impl_op_method!(
        add_long_word,
        adda,
        addx_long_word,
        read_long_word,
        read_long_word_resolved,
        write_long_word_resolved,
        add_long_words,
        OpSize::LongWord
    );

    #[inline(always)]
    fn suba(
        &mut self,
        size: OpSize,
        source: AddressingMode,
        dest: AddressRegister,
    ) -> ExecuteResult<u32> {
        let operand_r = self.read_address_operand(size, source)?;
        let operand_l = dest.read_from(&self.cpu.registers);

        let difference = operand_l.wrapping_sub(operand_r);
        dest.write_long_word_to(&mut self.cpu.registers, difference);

        Ok(super::binary_op_cycles(size, source, AddressingMode::AddressDirect(dest)))
    }

    impl_extend_op_method!(
        subx_byte,
        read_byte_for_extend,
        write_byte_resolved_as_result,
        sub_bytes,
        OpSize::Byte
    );
    impl_extend_op_method!(
        subx_word,
        read_word_for_extend,
        write_word_resolved,
        sub_words,
        OpSize::Word
    );
    impl_extend_op_method!(
        subx_long_word,
        read_long_word_for_extend,
        write_long_word_resolved,
        sub_long_words,
        OpSize::LongWord
    );

    impl_op_method!(
        sub_byte,
        suba,
        subx_byte,
        read_byte,
        read_byte_resolved_as_result,
        write_byte_resolved_as_result,
        sub_bytes,
        OpSize::Byte
    );
    impl_op_method!(
        sub_word,
        suba,
        subx_word,
        read_word,
        read_word_resolved,
        write_word_resolved,
        sub_words,
        OpSize::Word
    );
    impl_op_method!(
        sub_long_word,
        suba,
        subx_long_word,
        read_long_word,
        read_long_word_resolved,
        write_long_word_resolved,
        sub_long_words,
        OpSize::LongWord
    );

    impl_neg!(
        neg_byte,
        read_byte_resolved_as_result,
        write_byte_resolved_as_result,
        sub_bytes,
        OpSize::Byte
    );
    impl_neg!(neg_word, read_word_resolved, write_word_resolved, sub_words, OpSize::Word);
    impl_neg!(
        neg_long_word,
        read_long_word_resolved,
        write_long_word_resolved,
        sub_long_words,
        OpSize::LongWord
    );

    impl_cmp!(cmp_byte, read_byte, compare_bytes, cmp_cycles_byte, OpSize::Byte);
    impl_cmp!(cmp_word, read_word, compare_words, cmp_cycles_word, OpSize::Word);
    impl_cmp!(
        cmp_long_word,
        read_long_word,
        compare_long_words,
        cmp_cycles_long_word,
        OpSize::LongWord
    );

    #[inline(always)]
    fn cmpa(
        &mut self,
        size: OpSize,
        source: AddressingMode,
        dest: AddressRegister,
    ) -> ExecuteResult<u32> {
        let source_operand = self.read_address_operand(size, source)?;
        let dest_operand = dest.read_from(&self.cpu.registers);

        compare_long_words(source_operand, dest_operand, &mut self.cpu.registers.ccr);

        Ok(6 + source.address_calculation_cycles(size))
    }

    #[inline(always)]
    pub(super) fn muls(
        &mut self,
        register: DataRegister,
        source: AddressingMode,
    ) -> ExecuteResult<u32> {
        let operand_l = self.read_word(source)? as i16;
        let operand_r = register.read_from(&self.cpu.registers) as i16;

        let value = (i32::from(operand_l) * i32::from(operand_r)) as u32;
        register.write_long_word_to(&mut self.cpu.registers, value);

        self.cpu.registers.ccr = ConditionCodes {
            carry: false,
            overflow: false,
            zero: value == 0,
            negative: value.sign_bit(),
            ..self.cpu.registers.ccr
        };

        // The bits that are not as the one to the right of them, where bit 0 has a 0
        let alternating_bits = (operand_l ^ (operand_l << 1)).count_ones();

        Ok(38 + 2 * alternating_bits + source.address_calculation_cycles(OpSize::Word))
    }

    #[inline(always)]
    pub(super) fn mulu(
        &mut self,
        register: DataRegister,
        source: AddressingMode,
    ) -> ExecuteResult<u32> {
        let operand_l = self.read_word(source)?;
        let operand_r = register.read_from(&self.cpu.registers) as u16;

        let value = u32::from(operand_l) * u32::from(operand_r);
        register.write_long_word_to(&mut self.cpu.registers, value);

        self.cpu.registers.ccr = ConditionCodes {
            carry: false,
            overflow: false,
            zero: value == 0,
            negative: value.sign_bit(),
            ..self.cpu.registers.ccr
        };

        Ok(38 + 2 * operand_l.count_ones() + source.address_calculation_cycles(OpSize::Word))
    }

    fn divide_by_zero_error(&mut self, source: AddressingMode) -> Exception {
        self.cpu.registers.ccr = ConditionCodes {
            carry: false,
            overflow: false,
            zero: false,
            negative: false,
            ..self.cpu.registers.ccr
        };

        Exception::DivisionByZero { cycles: source.address_calculation_cycles(OpSize::Word) }
    }

    pub(super) fn divs(
        &mut self,
        register: DataRegister,
        source: AddressingMode,
    ) -> ExecuteResult<u32> {
        let operand_l = register.read_from(&self.cpu.registers) as i32;
        let operand_r: i32 = (self.read_word(source)? as i16).into();

        if operand_r == 0 {
            return Err(self.divide_by_zero_error(source));
        }

        // The only quotient that does not fit 32 bits does not fit 16 bits either way
        let quotient = operand_l.wrapping_div(operand_r);
        let remainder = operand_l.wrapping_rem(operand_r);

        if quotient > i16::MAX.into() || quotient < i16::MIN.into() {
            self.cpu.registers.ccr = ConditionCodes {
                carry: false,
                overflow: true,
                zero: false,
                negative: true,
                ..self.cpu.registers.ccr
            };

            return if operand_l.unsigned_abs() >> 16 >= operand_r.unsigned_abs() {
                // Absolute overflows take 16 cycles for non-negative dividend and 18 for negative dividend
                let base_cycles = 16 + 2 * u32::from(operand_l < 0);
                Ok(base_cycles + source.address_calculation_cycles(OpSize::Word))
            } else {
                // Signed overflows are not detected early and take the normal number of cycles
                Ok(divs_cycle_count(operand_l, operand_r, quotient, source))
            };
        }

        let value = ((quotient as u32) & 0x0000_FFFF) | ((remainder as u32) << 16);
        register.write_long_word_to(&mut self.cpu.registers, value);

        self.cpu.registers.ccr = ConditionCodes {
            carry: false,
            overflow: false,
            zero: quotient == 0,
            negative: quotient < 0,
            ..self.cpu.registers.ccr
        };

        Ok(divs_cycle_count(operand_l, operand_r, quotient, source))
    }

    pub(super) fn divu(
        &mut self,
        register: DataRegister,
        source: AddressingMode,
    ) -> ExecuteResult<u32> {
        let operand_l = register.read_from(&self.cpu.registers);
        let operand_r: u32 = self.read_word(source)?.into();

        if operand_r == 0 {
            return Err(self.divide_by_zero_error(source));
        }

        let quotient = operand_l / operand_r;
        let remainder = operand_l % operand_r;

        if quotient > u16::MAX.into() {
            self.cpu.registers.ccr = ConditionCodes {
                carry: false,
                overflow: true,
                zero: false,
                negative: true,
                ..self.cpu.registers.ccr
            };

            // Overflow is always 10 cycles plus the time to read the divisor
            return Ok(10 + source.address_calculation_cycles(OpSize::Word));
        }

        let value = (quotient & 0x0000_FFFF) | (remainder << 16);
        register.write_long_word_to(&mut self.cpu.registers, value);

        self.cpu.registers.ccr = ConditionCodes {
            carry: false,
            overflow: false,
            zero: quotient == 0,
            negative: quotient.bit(15),
            ..self.cpu.registers.ccr
        };

        let cycles = divu_cycles(operand_l, operand_r, quotient);
        Ok(cycles + source.address_calculation_cycles(OpSize::Word))
    }

    pub(super) fn abcd(
        &mut self,
        source: AddressingMode,
        dest: AddressingMode,
    ) -> ExecuteResult<u32> {
        let operand_l = self.read_byte(source)?;

        let dest_resolved = self.resolve_address(dest, OpSize::Byte)?;
        let operand_r = self.read_byte_resolved(dest_resolved);

        let extend: u8 = self.cpu.registers.ccr.extend.into();

        let (sum, carry) = match operand_l.overflowing_add(operand_r) {
            (sum, true) => (sum + extend, true),
            (sum, false) => sum.overflowing_add(extend),
        };

        let mut diff = 0;
        if ((operand_l & 0x0F) + (operand_r & 0x0F) + extend >= 0x10) || (sum & 0x0F > 0x09) {
            diff += 0x06;
        }
        if sum > 0x99 || carry {
            diff += 0x60;
        }

        let (corrected_sum, corrected_carry) = sum.overflowing_add(diff);

        let bit_6_carry = (sum & 0x7F) + (diff & 0x7F) >= 0x80;
        let overflow = bit_6_carry != corrected_carry;

        let carry = carry || corrected_carry;
        self.cpu.registers.ccr = ConditionCodes {
            carry,
            overflow,
            zero: self.cpu.registers.ccr.zero && corrected_sum == 0,
            negative: corrected_sum.sign_bit(),
            extend: carry,
        };

        self.write_byte_resolved(dest_resolved, corrected_sum);

        // ABCD only supports Dx,Dy and -(Ax),-(Ay)
        Ok(match source {
            AddressingMode::DataDirect(..) => 6,
            _ => 18,
        })
    }

    pub(super) fn sbcd(
        &mut self,
        source: AddressingMode,
        dest: AddressingMode,
    ) -> ExecuteResult<u32> {
        let operand_r = self.read_byte(source)?;

        let dest_resolved = self.resolve_address(dest, OpSize::Byte)?;
        let operand_l = self.read_byte_resolved(dest_resolved);

        let difference = self.decimal_subtract(operand_l, operand_r);

        self.write_byte_resolved(dest_resolved, difference);

        // SBCD only supports Dx,Dy and -(Ax),-(Ay)
        Ok(match source {
            AddressingMode::DataDirect(..) => 6,
            _ => 18,
        })
    }

    pub(super) fn nbcd(&mut self, dest: AddressingMode) -> ExecuteResult<u32> {
        let dest_resolved = self.resolve_address_with_post(dest, OpSize::Byte)?;
        let operand_r = self.read_byte_resolved(dest_resolved);

        let difference = self.decimal_subtract(0, operand_r);

        self.write_byte_resolved(dest_resolved, difference);

        Ok(if dest.is_data_direct() { 6 } else { super::unary_op_cycles(OpSize::Byte, dest) })
    }

    fn decimal_subtract(&mut self, operand_l: u8, operand_r: u8) -> u8 {
        let extend: u8 = self.cpu.registers.ccr.extend.into();

        let (difference, borrow) = match operand_l.overflowing_sub(operand_r) {
            (difference, true) => (difference - extend, true),
            (difference, false) => difference.overflowing_sub(extend),
        };

        let mut diff = 0;
        if operand_l & 0x0F < (operand_r & 0x0F) + extend {
            diff += 0x06;
        }
        if borrow {
            diff += 0x60;
        }

        let (corrected_difference, corrected_borrow) = difference.overflowing_sub(diff);

        let bit_6_borrow = difference & 0x7F < diff & 0x7F;
        let overflow = bit_6_borrow != corrected_borrow;

        let borrow = borrow || corrected_borrow;
        self.cpu.registers.ccr = ConditionCodes {
            carry: borrow,
            overflow,
            zero: self.cpu.registers.ccr.zero && corrected_difference == 0,
            negative: corrected_difference.sign_bit(),
            extend: borrow,
        };

        corrected_difference
    }
}

/// How long DIVU takes without its operand, when the quotient has 16 bits.
fn divu_cycles(dividend: u32, divisor: u32, quotient: u32) -> u32 {
    if divisor > 0x8000 {
        return divu_cycles_step_by_step(dividend, divisor);
    }
    // What is left of the dividend is always less than the divisor, so no 1 is ever shifted out.
    // That is 2 cycles for each step, and 2 more for each 0 in the quotient
    76 + 4 * 15 - 2 * (quotient >> 1).count_ones()
}

fn divu_cycles_step_by_step(dividend: u32, divisor: u32) -> u32 {
    let shifted_divisor = divisor << 16;
    let mut dividend = dividend;

    let mut added_cycles = 0;
    for _ in 0..15 {
        let prev_msb = dividend.bit(31);
        dividend <<= 1;

        let negative = dividend < shifted_divisor;
        if prev_msb || !negative {
            // Subtract if there was a shift out (borrow) or the subtraction result was non-negative
            dividend = dividend.wrapping_sub(shifted_divisor);
        }

        // Add 2 cycles if the bit shifted out was a 0
        added_cycles += 2 * u32::from(!prev_msb);

        // Add 2 cycles if the bit shifted out was a 0 and the subtraction result was negative
        added_cycles += 2 * u32::from(!prev_msb && negative);
    }

    76 + added_cycles
}

fn divs_cycle_count(dividend: i32, divisor: i32, quotient: i32, source: AddressingMode) -> u32 {
    // All DIVS instructions take at least 120 cycles for a non-negative dividend and 122 for negative
    let base_cycles = if dividend < 0 { 122 } else { 120 };

    // Add 2 cycles for each 0 in the quotient's absolute value's most significant 15 bits
    let absolute_quotient = quotient.wrapping_abs() as u16;
    let mut added_cycles = 2 * (15 - (absolute_quotient >> 1).count_ones());

    if divisor < 0 {
        // Add 2 cycles for a negative divisor
        added_cycles += 2;
    } else if dividend < 0 {
        // Add 4 cycles for negative dividend + positive divisor
        added_cycles += 4;
    }

    base_cycles + added_cycles + source.address_calculation_cycles(OpSize::Word)
}

macro_rules! impl_add_fn {
    ($name:ident, $t:ty) => {
        #[inline(always)]
        fn $name(operand_l: $t, operand_r: $t, extend: bool) -> ($t, bool, bool) {
            let extend_operand = <$t>::from(extend);
            let (sum, carry) = match operand_l.overflowing_add(operand_r) {
                (sum, true) => (sum + extend_operand, true),
                (sum, false) => sum.overflowing_add(extend_operand),
            };

            // Both operands have a sign that the sum does not have
            let overflow = ((operand_l ^ sum) & (operand_r ^ sum)).sign_bit();

            (sum, carry, overflow)
        }
    };
}

impl_add_fn!(add_bytes, u8);
impl_add_fn!(add_words, u16);
impl_add_fn!(add_long_words, u32);

macro_rules! impl_sub_fn {
    ($name:ident, $t:ty) => {
        #[inline(always)]
        fn $name(operand_l: $t, operand_r: $t, extend: bool) -> ($t, bool, bool) {
            let extend_operand = <$t>::from(extend);
            let (difference, borrow) = match operand_l.overflowing_sub(operand_r) {
                (difference, true) => (difference - extend_operand, true),
                (difference, false) => difference.overflowing_sub(extend_operand),
            };

            // The operands have different signs, and the difference does not have the first one's
            let overflow = ((operand_l ^ operand_r) & (operand_l ^ difference)).sign_bit();

            (difference, borrow, overflow)
        }
    };
}

impl_sub_fn!(sub_bytes, u8);
impl_sub_fn!(sub_words, u16);
impl_sub_fn!(sub_long_words, u32);

macro_rules! impl_compare_fn {
    ($name:ident, $t:ty, $signed_t:ty) => {
        #[inline(always)]
        fn $name(source: $t, dest: $t, ccr: &mut ConditionCodes) {
            let (difference, borrow) = dest.overflowing_sub(source);
            let (_, overflow) = (dest as $signed_t).overflowing_sub(source as $signed_t);

            *ccr = ConditionCodes {
                carry: borrow,
                overflow,
                zero: difference == 0,
                negative: difference.sign_bit(),
                ..*ccr
            };
        }
    };
}

impl_compare_fn!(compare_bytes, u8, i8);
impl_compare_fn!(compare_words, u16, i16);
impl_compare_fn!(compare_long_words, u32, i32);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn divu_takes_as_long_as_its_steps_do() {
        let mut random = 1_u32;
        for n in 0..1_000_000 {
            random = random.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            // All divisors, and dividends for a quotient that has 16 bits
            let divisor = n % 0xFFFF + 1;
            let dividend = ((u64::from(random) * u64::from(divisor << 16)) >> 32) as u32;
            let quotient = dividend / divisor;
            assert!(quotient <= 0xFFFF);
            let cycles = divu_cycles(dividend, divisor, quotient);
            assert_eq!(cycles, divu_cycles_step_by_step(dividend, divisor));
        }
    }
}
