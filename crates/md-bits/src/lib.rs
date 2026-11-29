//! Reading and changing single bits and bytes of numbers.
//!
//! From `jgenesis-common`, part of jgenesis (`ATTRIBUTION.md`).
#![forbid(unsafe_code)]

use std::ops::RangeInclusive;

/// Reads bits by their number, where 0 is the lowest.
pub trait GetBit {
    /// Whether a bit is 1.
    #[must_use]
    fn bit(self, i: u8) -> bool;

    /// The bits from the first to the last number, moved down to start at 0.
    #[must_use]
    fn bits(self, range: RangeInclusive<u8>) -> Self;
}

macro_rules! impl_get_bit {
    ($t:ty) => {
        impl GetBit for $t {
            #[inline]
            fn bit(self, i: u8) -> bool {
                debug_assert!(i < (<$t>::BITS as u8));
                self & (1 << i) != 0
            }

            #[inline]
            fn bits(self, range: RangeInclusive<u8>) -> Self {
                let start = *range.start();
                let end = *range.end();
                debug_assert!(end < (<$t>::BITS as u8));

                (self >> start) & ((1 << (end - start + 1)) - 1)
            }
        }
    };
}

impl_get_bit!(u8);
impl_get_bit!(u16);
impl_get_bit!(u32);
impl_get_bit!(u64);
impl_get_bit!(usize);

impl_get_bit!(i8);
impl_get_bit!(i16);
impl_get_bit!(i32);
impl_get_bit!(i64);

/// Reads the highest bit.
pub trait SignBit: Copy {
    /// Whether the highest bit is 1.
    fn sign_bit(self) -> bool;
}

macro_rules! impl_sign_bit {
    ($t:ty) => {
        impl SignBit for $t {
            #[inline]
            fn sign_bit(self) -> bool {
                self.bit((<$t>::BITS - 1) as u8)
            }
        }
    };
}

impl_sign_bit!(u8);
impl_sign_bit!(u16);
impl_sign_bit!(u32);
impl_sign_bit!(u64);

impl_sign_bit!(i8);
impl_sign_bit!(i16);
impl_sign_bit!(i32);
impl_sign_bit!(i64);

/// The two bytes of a word.
pub trait U16Ext {
    /// The low byte.
    fn lsb(self) -> u8;

    /// The high byte.
    fn msb(self) -> u8;

    /// Changes the low byte.
    fn set_lsb(&mut self, value: u8);

    /// Changes the high byte.
    fn set_msb(&mut self, value: u8);

    /// The high byte for 0, and the low byte for 1.
    fn be_byte(self, i: u32) -> u8;
}

impl U16Ext for u16 {
    #[inline(always)]
    fn lsb(self) -> u8 {
        self as u8
    }

    #[inline(always)]
    fn msb(self) -> u8 {
        (self >> 8) as u8
    }

    #[inline(always)]
    fn set_lsb(&mut self, value: u8) {
        *self = (*self & 0xFF00) | u16::from(value);
    }

    #[inline(always)]
    fn set_msb(&mut self, value: u8) {
        *self = (*self & 0x00FF) | (u16::from(value) << 8);
    }

    #[inline(always)]
    fn be_byte(self, i: u32) -> u8 {
        debug_assert!(i <= 1);
        (self >> (8 * (i ^ 1))) as u8
    }
}
