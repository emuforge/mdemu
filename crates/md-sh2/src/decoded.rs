//! Runs instructions that are in the cache. They were decoded once, and what they change is kept
//! apart from the processor and the bus until something else needs it.
//!
//! **Why it is exact.** It runs the same instructions in the same order, and each one's result is
//! that of its function in [`crate::instructions`]. PC and the cycles that the bus was not told
//! yet are written before anything that could use them: all accesses to memory that are not a
//! read of a line in the cache, or an access to the data array, and all that is not in [`Kind`].
//! Between those, nothing can change what the bus says, so when to stop is known ahead.
//!
//! **Instructions run to the end of their line,** or to where the processor could stop. A jump
//! ends that, and so do all accesses that go to the bus. Quick accesses end it when they change
//! the line, or use another way of its entry. Then the line is found again as each instruction
//! finds it, with its tag, so the cache's order of use is the same.
//!
//! **A comparison and the conditional branch after it are one step,** when they are in the same
//! line and the processor cannot stop between them. A branch into the middle still finds the
//! second one by itself.
//!
//! Decoded instructions are not in a state. Writing into a line, filling it and loading a state
//! make it be decoded again.

use crate::Sh2;
use crate::bus::BusInterface;
use crate::instructions::{self, extend_i8, extend_i16, rm, rn};
use md_bits::GetBit;
use std::mem;

/// What an instruction does, when it is one of those that run here. Each one is named after what
/// it does, and after how its address is made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// All others. Their function is found with their opcode.
    Other,
    /// The same, when it was not found in the cache.
    Uncached,
    Nop,
    MovRegister,
    MovImmediate,
    AddImmediate,
    Add,
    Addc,
    Sub,
    Subc,
    And,
    Or,
    Xor,
    Not,
    Neg,
    Tst,
    AndImmediate,
    OrImmediate,
    XorImmediate,
    TstImmediate,
    ExtsB,
    ExtsW,
    ExtuB,
    ExtuW,
    SwapB,
    SwapW,
    Xtrct,
    CmpEq,
    CmpHs,
    CmpGe,
    CmpHi,
    CmpGt,
    CmpPz,
    CmpPl,
    CmpEqImmediate,
    Dt,
    Shll,
    Shlr,
    Shar,
    Rotcl,
    Rotcr,
    Rotl,
    Shll2,
    Shll8,
    Shll16,
    Shlr2,
    Shlr8,
    Shlr16,
    Movt,
    Mova,
    Mul,
    Muls,
    Mulu,
    Dmuls,
    StsMach,
    StsMacl,
    StsPr,
    Div1,
    LoadB,
    LoadW,
    LoadL,
    LoadBIncrement,
    LoadWIncrement,
    LoadLIncrement,
    LoadBIndexed,
    LoadWIndexed,
    LoadLIndexed,
    LoadBDisplacement,
    LoadWDisplacement,
    LoadLDisplacement,
    LoadBGbr,
    LoadWGbr,
    LoadLGbr,
    LoadWPc,
    LoadLPc,
    LoadPr,
    MacW,
    MacL,
    StoreB,
    StoreW,
    StoreL,
    StoreBDecrement,
    StoreWDecrement,
    StoreLDecrement,
    StoreBIndexed,
    StoreWIndexed,
    StoreLIndexed,
    StoreLDisplacement,
    StorePr,
    Bt,
    Bf,
    BtDelayed,
    BfDelayed,
    Bra,
    Bsr,
    Jmp,
    Jsr,
    Rts,
    /// These are a comparison and the conditional branch after it, in the same line.
    TstBranch,
    TstImmediateBranch,
    CmpEqBranch,
    CmpHsBranch,
    CmpGeBranch,
    CmpHiBranch,
    CmpGtBranch,
    CmpPzBranch,
    CmpPlBranch,
    CmpEqImmediateBranch,
    DtBranch,
}

impl Kind {
    /// For each opcode, by its bits 15 to 12 and 7 to 0.
    const ALL: [Self; 4096] = {
        let mut kinds = [Self::Other; 4096];
        let mut i = 0;
        while i < kinds.len() {
            kinds[i] = Self::of(((i & 0xFF) | ((i & 0xF00) << 4)) as u16);
            i += 1;
        }
        kinds
    };

    /// For opcodes from $8000, by their bits 11 to 8.
    const FROM_8000: [Self; 16] = {
        let mut kinds = [Self::Other; 16];
        kinds[0x4] = Self::LoadBDisplacement;
        kinds[0x5] = Self::LoadWDisplacement;
        kinds[0x8] = Self::CmpEqImmediate;
        kinds[0x9] = Self::Bt;
        kinds[0xB] = Self::Bf;
        kinds[0xD] = Self::BtDelayed;
        kinds[0xF] = Self::BfDelayed;
        kinds
    };

    /// For opcodes from $C000, by their bits 11 to 8.
    const FROM_C000: [Self; 16] = {
        let mut kinds = [Self::Other; 16];
        kinds[0x4] = Self::LoadBGbr;
        kinds[0x5] = Self::LoadWGbr;
        kinds[0x6] = Self::LoadLGbr;
        kinds[0x7] = Self::Mova;
        kinds[0x8] = Self::TstImmediate;
        kinds[0x9] = Self::AndImmediate;
        kinds[0xA] = Self::XorImmediate;
        kinds[0xB] = Self::OrImmediate;
        kinds
    };

    /// What this and the next instruction do together, if there is such a kind.
    const fn with(self, next: Self) -> Self {
        if !matches!(next, Self::Bt | Self::Bf | Self::BtDelayed | Self::BfDelayed) {
            return self;
        }
        match self {
            Self::Tst => Self::TstBranch,
            Self::TstImmediate => Self::TstImmediateBranch,
            Self::CmpEq => Self::CmpEqBranch,
            Self::CmpHs => Self::CmpHsBranch,
            Self::CmpGe => Self::CmpGeBranch,
            Self::CmpHi => Self::CmpHiBranch,
            Self::CmpGt => Self::CmpGtBranch,
            Self::CmpPz => Self::CmpPzBranch,
            Self::CmpPl => Self::CmpPlBranch,
            Self::CmpEqImmediate => Self::CmpEqImmediateBranch,
            Self::Dt => Self::DtBranch,
            _ => self,
        }
    }

    const fn of(opcode: u16) -> Self {
        match opcode & 0xF00F {
            0x6003 => Self::MovRegister,
            0x2000 => Self::StoreB,
            0x2001 => Self::StoreW,
            0x2002 => Self::StoreL,
            0x6000 => Self::LoadB,
            0x6001 => Self::LoadW,
            0x6002 => Self::LoadL,
            0x2004 => Self::StoreBDecrement,
            0x2005 => Self::StoreWDecrement,
            0x2006 => Self::StoreLDecrement,
            0x6004 => Self::LoadBIncrement,
            0x6005 => Self::LoadWIncrement,
            0x6006 => Self::LoadLIncrement,
            0x0004 => Self::StoreBIndexed,
            0x0005 => Self::StoreWIndexed,
            0x0006 => Self::StoreLIndexed,
            0x000C => Self::LoadBIndexed,
            0x000D => Self::LoadWIndexed,
            0x000E => Self::LoadLIndexed,
            0x6008 => Self::SwapB,
            0x6009 => Self::SwapW,
            0x200D => Self::Xtrct,
            0x300C => Self::Add,
            0x300E => Self::Addc,
            0x3000 => Self::CmpEq,
            0x3002 => Self::CmpHs,
            0x3003 => Self::CmpGe,
            0x3006 => Self::CmpHi,
            0x3007 => Self::CmpGt,
            0x3004 => Self::Div1,
            0x300D => Self::Dmuls,
            0x600E => Self::ExtsB,
            0x600F => Self::ExtsW,
            0x600C => Self::ExtuB,
            0x600D => Self::ExtuW,
            0x000F => Self::MacL,
            0x400F => Self::MacW,
            0x0007 => Self::Mul,
            0x200F => Self::Muls,
            0x200E => Self::Mulu,
            0x600B => Self::Neg,
            0x3008 => Self::Sub,
            0x300A => Self::Subc,
            0x2009 => Self::And,
            0x6007 => Self::Not,
            0x200B => Self::Or,
            0x2008 => Self::Tst,
            0x200A => Self::Xor,
            _ => match opcode & 0xF0FF {
                0x0009 => Self::Nop,
                0x0029 => Self::Movt,
                0x4011 => Self::CmpPz,
                0x4015 => Self::CmpPl,
                0x4010 => Self::Dt,
                0x4004 => Self::Rotl,
                0x4024 => Self::Rotcl,
                0x4025 => Self::Rotcr,
                0x4020 | 0x4000 => Self::Shll,
                0x4021 => Self::Shar,
                0x4001 => Self::Shlr,
                0x4008 => Self::Shll2,
                0x4009 => Self::Shlr2,
                0x4018 => Self::Shll8,
                0x4019 => Self::Shlr8,
                0x4028 => Self::Shll16,
                0x4029 => Self::Shlr16,
                0x402B => Self::Jmp,
                0x400B => Self::Jsr,
                0x000B => Self::Rts,
                0x4026 => Self::LoadPr,
                0x4022 => Self::StorePr,
                0x000A => Self::StsMach,
                0x001A => Self::StsMacl,
                0x002A => Self::StsPr,
                _ => match opcode >> 12 {
                    0xE => Self::MovImmediate,
                    0x9 => Self::LoadWPc,
                    0xD => Self::LoadLPc,
                    0x1 => Self::StoreLDisplacement,
                    0x5 => Self::LoadLDisplacement,
                    0x7 => Self::AddImmediate,
                    0xA => Self::Bra,
                    0xB => Self::Bsr,
                    _ => Self::Other,
                },
            },
        }
    }
}

/// A decoded instruction.
#[derive(Debug, Clone, Copy)]
pub struct Op {
    kind: Kind,
    opcode: u16,
}

impl Op {
    pub const NOP: Self = Self { kind: Kind::Nop, opcode: 0x0009 };

    #[inline(always)]
    pub fn decode(opcode: u16) -> Self {
        let next = usize::from((opcode >> 8) & 0xF);
        let kind = match opcode >> 12 {
            0x8 => Kind::FROM_8000[next],
            0xC => Kind::FROM_C000[next],
            _ => Kind::ALL[((opcode & 0xFF) | ((opcode & 0xF000) >> 4)) as usize],
        };
        Self { kind, opcode }
    }

    /// Puts those together that have a kind together.
    pub fn combine(ops: &mut [Self; 8]) {
        for i in 0..7 {
            ops[i].kind = ops[i].kind.with(ops[i + 1].kind);
        }
    }
}

impl Sh2 {
    /// Reads a byte, if it is in the cache or the data array.
    #[inline(always)]
    fn quick_byte(&mut self, address: u32) -> Option<u8> {
        match address >> 29 {
            0 => self.cache.read_u8(address),
            6 => Some(self.cache.read_data_array_u8(address)),
            _ => None,
        }
    }

    /// Reads a word, if it is in the cache or the data array.
    #[inline(always)]
    fn quick_word(&mut self, address: u32) -> Option<u16> {
        match address >> 29 {
            0 => self.cache.read_u16(address),
            6 => Some(self.cache.read_data_array_u16(address)),
            _ => None,
        }
    }

    /// Reads a longword, if it is in the cache or the data array.
    #[inline(always)]
    fn quick_longword(&mut self, address: u32) -> Option<u32> {
        match address >> 29 {
            0 => self.cache.read_u32(address),
            6 => Some(self.cache.read_data_array_u32(address)),
            _ => None,
        }
    }

    /// Runs up to `ticks` instructions, which is not 0. It returns before that when the bus says
    /// that it should stop, and when there is an interrupt. None is waiting when it starts.
    #[inline]
    pub(crate) fn run_decoded<Bus: BusInterface>(&mut self, mut ticks: u64, bus: &mut Bus) {
        let mut last_loop = None;
        let mut pc = self.registers.pc;
        let mut next = self.registers.next_pc;
        // The cycles that the bus was not told yet, and how many there can be
        let mut passed = 0;
        let mut left = bus.cycles_left();
        let mut start = self.cache.code_start();

        loop {
            // It was a branch that was taken, and has a delay slot
            let mut delayed = false;
            // It may have done anything, or ended a short loop
            let (mut anything, mut looped) = (false, false);

            let cached = if self.cache.is_code_line(pc) {
                true
            } else if let Some(found) = self.cache.find_code(pc) {
                start = found;
                true
            } else {
                false
            };
            // How many instructions can run before the end of the line, a stop, or a jump
            let mut room = 1;
            if cached && next == pc.wrapping_add(2) {
                let in_line = u64::from(8 - ((pc >> 1) & 7));
                room = in_line.min(ticks).min(left.saturating_sub(passed).max(1));
            }
            // How many there were, at the last time that the bus was told about cycles
            let mut from = room;

            'line: loop {
                // Runs the instruction's function, with everything where it belongs
                macro_rules! run {
                    ($run:expr) => {{
                        self.registers.pc = pc;
                        self.registers.next_pc = next;
                        self.registers.next_op_in_delay_slot = false;
                        let before = from - room;
                        bus.increment_cycle_counter(passed + before);
                        $run;
                        pc = self.registers.pc;
                        next = self.registers.next_pc;
                        delayed = self.registers.next_op_in_delay_slot;
                        passed = 0;
                        ticks -= before;
                        from = room;
                        left = bus.cycles_left();
                        anything = true;
                        room -= 1;
                        break 'line;
                    }};
                }

                let Op { kind, opcode } = if cached {
                    self.cache.op(start, pc)
                } else {
                    bus.increment_cycle_counter(mem::take(&mut passed));
                    Op { kind: Kind::Uncached, opcode: self.read_opcode(pc, bus) }
                };
                let (n, m) = (rn(opcode), rm(opcode));
                pc = next;
                next = pc.wrapping_add(2);

                // What is not read quickly is left to the instruction's function
                macro_rules! load {
                    ($read:ident, $from:expr, |$address:ident, $value:ident| $then:expr, $function:ident) => {{
                        let $address = $from;
                        match self.$read($address) {
                            Some($value) => $then,
                            None => run!(self.$function(opcode, bus)),
                        }
                        if self.cache.code_is_gone() {
                            room -= 1;
                            break 'line;
                        }
                    }};
                }

                // So is what is not written to the data array
                macro_rules! store {
                    ($write:ident, $to:expr, $value:expr, |$address:ident| $then:expr, $function:ident) => {{
                        let $address = $to;
                        if $address >> 29 == 6 {
                            self.cache.$write($address, $value);
                            $then;
                        } else {
                            run!(self.$function(opcode, bus));
                        }
                        if self.cache.code_is_gone() {
                            room -= 1;
                            break 'line;
                        }
                    }};
                }

                // Its delay slot is run too when it is in the same line, and the processor could not
                // stop before it
                macro_rules! delayed_branch {
                    ($to:expr) => {{
                        next = $to;
                        passed += 1;
                        if room == 1 || passed + (from - room) + 1 >= left {
                            delayed = true;
                            room -= 1;
                            break 'line;
                        }
                        from -= room - 2;
                        room = 2;
                    }};
                }

                macro_rules! conditional_branch {
                    ($opcode:expr) => {
                        // BT is $89, BF $8B, BT/S $8D and BF/S $8F
                        if self.registers.sr.t != $opcode.bit(9) {
                            let to = next.wrapping_add((i32::from($opcode as i8) << 1) as u32);
                            if $opcode.bit(10) {
                                if $opcode as u8 >= 0xF6 && last_loop != Some(pc) {
                                    // Its delay slot is looked at too
                                    looped = true;
                                    next = to;
                                    passed += 1;
                                    delayed = true;
                                    room -= 1;
                                    break 'line;
                                }
                                delayed_branch!(to);
                            } else {
                                looped = $opcode as u8 >= 0xF6;
                                pc = to;
                                next = pc.wrapping_add(2);
                                passed += 2;
                                room -= 1;
                                break 'line;
                            }
                        }
                    };
                }

                macro_rules! then_branch {
                    () => {
                        if room > 1 {
                            room -= 1;
                            let opcode = self.cache.op(start, pc).opcode;
                            pc = next;
                            next = pc.wrapping_add(2);
                            conditional_branch!(opcode);
                        }
                    };
                }

                match kind {
                    Kind::Other | Kind::Uncached => {
                        run!(instructions::decode::<Bus>(opcode)(self, opcode, bus));
                    }
                    Kind::Nop => {}
                    Kind::MovRegister => self.mov_rm_rn(opcode),
                    Kind::MovImmediate => self.mov_b_immediate_rn(opcode),
                    Kind::AddImmediate => self.add_imm_rn(opcode),
                    Kind::Add => self.add_rm_rn(opcode),
                    Kind::Addc => self.addc(opcode),
                    Kind::Sub => self.sub_rm_rn(opcode),
                    Kind::Subc => self.subc(opcode),
                    Kind::And => self.and_rm_rn(opcode),
                    Kind::Or => self.or_rm_rn(opcode),
                    Kind::Xor => self.xor_rm_rn(opcode),
                    Kind::Not => self.not(opcode),
                    Kind::Neg => self.neg(opcode),
                    Kind::Tst => self.tst_rm_rn(opcode),
                    Kind::TstBranch => {
                        self.tst_rm_rn(opcode);
                        then_branch!();
                    }
                    Kind::AndImmediate => self.and_imm_r0(opcode),
                    Kind::OrImmediate => self.or_imm_r0(opcode),
                    Kind::XorImmediate => self.xor_imm_r0(opcode),
                    Kind::TstImmediate => self.tst_imm_r0(opcode),
                    Kind::TstImmediateBranch => {
                        self.tst_imm_r0(opcode);
                        then_branch!();
                    }
                    Kind::ExtsB => self.exts_b(opcode),
                    Kind::ExtsW => self.exts_w(opcode),
                    Kind::ExtuB => self.extu_b(opcode),
                    Kind::ExtuW => self.extu_w(opcode),
                    Kind::SwapB => self.swap_b(opcode),
                    Kind::SwapW => self.swap_w(opcode),
                    Kind::Xtrct => self.xtrct(opcode),
                    Kind::CmpEq => self.cmp_eq_rm_rn(opcode),
                    Kind::CmpEqBranch => {
                        self.cmp_eq_rm_rn(opcode);
                        then_branch!();
                    }
                    Kind::CmpHs => self.cmp_hs(opcode),
                    Kind::CmpHsBranch => {
                        self.cmp_hs(opcode);
                        then_branch!();
                    }
                    Kind::CmpGe => self.cmp_ge(opcode),
                    Kind::CmpGeBranch => {
                        self.cmp_ge(opcode);
                        then_branch!();
                    }
                    Kind::CmpHi => self.cmp_hi(opcode),
                    Kind::CmpHiBranch => {
                        self.cmp_hi(opcode);
                        then_branch!();
                    }
                    Kind::CmpGt => self.cmp_gt(opcode),
                    Kind::CmpGtBranch => {
                        self.cmp_gt(opcode);
                        then_branch!();
                    }
                    Kind::CmpPz => self.cmp_pz(opcode),
                    Kind::CmpPzBranch => {
                        self.cmp_pz(opcode);
                        then_branch!();
                    }
                    Kind::CmpPl => self.cmp_pl(opcode),
                    Kind::CmpPlBranch => {
                        self.cmp_pl(opcode);
                        then_branch!();
                    }
                    Kind::CmpEqImmediate => self.cmp_eq_imm_r0(opcode),
                    Kind::CmpEqImmediateBranch => {
                        self.cmp_eq_imm_r0(opcode);
                        then_branch!();
                    }
                    Kind::Dt => self.dt(opcode),
                    Kind::DtBranch => {
                        self.dt(opcode);
                        then_branch!();
                    }
                    Kind::Shll => self.shll(opcode),
                    Kind::Shlr => self.shlr(opcode),
                    Kind::Shar => self.shar(opcode),
                    Kind::Rotcl => self.rotcl(opcode),
                    Kind::Rotcr => self.rotcr(opcode),
                    Kind::Rotl => self.rotl(opcode),
                    Kind::Shll2 => self.shlln::<2>(opcode),
                    Kind::Shll8 => self.shlln::<8>(opcode),
                    Kind::Shll16 => self.shlln::<16>(opcode),
                    Kind::Shlr2 => self.shlrn::<2>(opcode),
                    Kind::Shlr8 => self.shlrn::<8>(opcode),
                    Kind::Shlr16 => self.shlrn::<16>(opcode),
                    Kind::Movt => self.movt(opcode),
                    Kind::Mova => {
                        let displacement = u32::from(opcode & 0xFF) << 2;
                        self.registers.gpr[0] = (next & !3).wrapping_add(displacement);
                    }
                    Kind::Mul => self.mul(opcode),
                    Kind::Muls => self.muls(opcode),
                    Kind::Mulu => self.mulu(opcode),
                    Kind::Dmuls => self.dmuls(opcode),
                    Kind::StsMach => self.sts_mach_rn(opcode),
                    Kind::StsMacl => self.sts_macl_rn(opcode),
                    Kind::StsPr => self.sts_pr_rn(opcode),
                    Kind::Div1 => self.div1(opcode),

                    Kind::LoadB => load!(
                        quick_byte,
                        self.registers.gpr[m],
                        |address, value| self.registers.gpr[n] = extend_i8(value),
                        mov_b_indirect_rn
                    ),
                    Kind::LoadW => load!(
                        quick_word,
                        self.registers.gpr[m],
                        |address, value| self.registers.gpr[n] = extend_i16(value),
                        mov_w_indirect_rn
                    ),
                    Kind::LoadL => load!(
                        quick_longword,
                        self.registers.gpr[m],
                        |address, value| self.registers.gpr[n] = value,
                        mov_l_indirect_rn
                    ),
                    Kind::LoadBIncrement => load!(
                        quick_byte,
                        self.registers.gpr[m],
                        |address, value| {
                            self.registers.gpr[m] = address.wrapping_add(1);
                            self.registers.gpr[n] = extend_i8(value);
                        },
                        mov_b_postinc_rn
                    ),
                    Kind::LoadWIncrement => load!(
                        quick_word,
                        self.registers.gpr[m],
                        |address, value| {
                            self.registers.gpr[m] = address.wrapping_add(2);
                            self.registers.gpr[n] = extend_i16(value);
                        },
                        mov_w_postinc_rn
                    ),
                    Kind::LoadLIncrement => load!(
                        quick_longword,
                        self.registers.gpr[m],
                        |address, value| {
                            self.registers.gpr[m] = address.wrapping_add(4);
                            self.registers.gpr[n] = value;
                        },
                        mov_l_postinc_rn
                    ),
                    Kind::LoadBIndexed => load!(
                        quick_byte,
                        self.registers.gpr[0].wrapping_add(self.registers.gpr[m]),
                        |address, value| self.registers.gpr[n] = extend_i8(value),
                        mov_b_indirect_indexed_rn
                    ),
                    Kind::LoadWIndexed => load!(
                        quick_word,
                        self.registers.gpr[0].wrapping_add(self.registers.gpr[m]),
                        |address, value| self.registers.gpr[n] = extend_i16(value),
                        mov_w_indirect_indexed_rn
                    ),
                    Kind::LoadLIndexed => load!(
                        quick_longword,
                        self.registers.gpr[0].wrapping_add(self.registers.gpr[m]),
                        |address, value| self.registers.gpr[n] = value,
                        mov_l_indirect_indexed_rn
                    ),
                    Kind::LoadBDisplacement => load!(
                        quick_byte,
                        self.registers.gpr[m].wrapping_add(u32::from(opcode & 0xF)),
                        |address, value| self.registers.gpr[0] = extend_i8(value),
                        mov_b_rm_displacement_r0
                    ),
                    Kind::LoadWDisplacement => load!(
                        quick_word,
                        self.registers.gpr[m].wrapping_add(u32::from(opcode & 0xF) << 1),
                        |address, value| self.registers.gpr[0] = extend_i16(value),
                        mov_w_rm_displacement_r0
                    ),
                    Kind::LoadLDisplacement => load!(
                        quick_longword,
                        self.registers.gpr[m].wrapping_add(u32::from(opcode & 0xF) << 2),
                        |address, value| self.registers.gpr[n] = value,
                        mov_l_rm_displacement_rn
                    ),
                    Kind::LoadBGbr => load!(
                        quick_byte,
                        self.registers.gbr.wrapping_add(u32::from(opcode & 0xFF)),
                        |address, value| self.registers.gpr[0] = extend_i8(value),
                        mov_b_disp_gbr_r0
                    ),
                    Kind::LoadWGbr => load!(
                        quick_word,
                        self.registers.gbr.wrapping_add(u32::from(opcode & 0xFF) << 1),
                        |address, value| self.registers.gpr[0] = extend_i16(value),
                        mov_w_disp_gbr_r0
                    ),
                    Kind::LoadLGbr => load!(
                        quick_longword,
                        self.registers.gbr.wrapping_add(u32::from(opcode & 0xFF) << 2),
                        |address, value| self.registers.gpr[0] = value,
                        mov_l_disp_gbr_r0
                    ),
                    Kind::LoadWPc => load!(
                        quick_word,
                        next.wrapping_add(u32::from(opcode & 0xFF) << 1),
                        |address, value| self.registers.gpr[n] = extend_i16(value),
                        mov_w_immediate_rn
                    ),
                    Kind::LoadLPc => load!(
                        quick_longword,
                        (next & !3).wrapping_add(u32::from(opcode & 0xFF) << 2),
                        |address, value| self.registers.gpr[n] = value,
                        mov_l_immediate_rn
                    ),
                    Kind::LoadPr => load!(
                        quick_longword,
                        self.registers.gpr[n],
                        |address, value| {
                            self.registers.gpr[n] = address.wrapping_add(4);
                            self.registers.pr = value;
                        },
                        lds_postinc_pr
                    ),
                    Kind::StoreB => store!(
                        write_data_array_u8,
                        self.registers.gpr[n],
                        self.registers.gpr[m] as u8,
                        |_address| {},
                        mov_b_rm_indirect
                    ),
                    Kind::StoreW => store!(
                        write_data_array_u16,
                        self.registers.gpr[n],
                        self.registers.gpr[m] as u16,
                        |_address| {},
                        mov_w_rm_indirect
                    ),
                    Kind::StoreL => store!(
                        write_data_array_u32,
                        self.registers.gpr[n],
                        self.registers.gpr[m],
                        |_address| {},
                        mov_l_rm_indirect
                    ),
                    Kind::StoreBDecrement => store!(
                        write_data_array_u8,
                        self.registers.gpr[n].wrapping_sub(1),
                        self.registers.gpr[m] as u8,
                        |address| self.registers.gpr[n] = address,
                        mov_b_rm_predec
                    ),
                    Kind::StoreWDecrement => store!(
                        write_data_array_u16,
                        self.registers.gpr[n].wrapping_sub(2),
                        self.registers.gpr[m] as u16,
                        |address| self.registers.gpr[n] = address,
                        mov_w_rm_predec
                    ),
                    Kind::StoreLDecrement => store!(
                        write_data_array_u32,
                        self.registers.gpr[n].wrapping_sub(4),
                        self.registers.gpr[m],
                        |address| self.registers.gpr[n] = address,
                        mov_l_rm_predec
                    ),
                    Kind::StoreBIndexed => store!(
                        write_data_array_u8,
                        self.registers.gpr[0].wrapping_add(self.registers.gpr[n]),
                        self.registers.gpr[m] as u8,
                        |_address| {},
                        mov_b_rm_indirect_indexed
                    ),
                    Kind::StoreWIndexed => store!(
                        write_data_array_u16,
                        self.registers.gpr[0].wrapping_add(self.registers.gpr[n]),
                        self.registers.gpr[m] as u16,
                        |_address| {},
                        mov_w_rm_indirect_indexed
                    ),
                    Kind::StoreLIndexed => store!(
                        write_data_array_u32,
                        self.registers.gpr[0].wrapping_add(self.registers.gpr[n]),
                        self.registers.gpr[m],
                        |_address| {},
                        mov_l_rm_indirect_indexed
                    ),
                    Kind::StoreLDisplacement => store!(
                        write_data_array_u32,
                        self.registers.gpr[n].wrapping_add(u32::from(opcode & 0xF) << 2),
                        self.registers.gpr[m],
                        |_address| {},
                        mov_l_rm_rn_displacement
                    ),
                    Kind::StorePr => store!(
                        write_data_array_u32,
                        self.registers.gpr[n].wrapping_sub(4),
                        self.registers.pr,
                        |address| self.registers.gpr[n] = address,
                        sts_pr_rn_predec
                    ),
                    Kind::MacW => run!(self.mac_w(opcode, bus)),
                    Kind::MacL => run!(self.mac_l(opcode, bus)),
                    Kind::Bt | Kind::Bf | Kind::BtDelayed | Kind::BfDelayed => {
                        conditional_branch!(opcode);
                    }
                    Kind::Bra => delayed_branch!(next.wrapping_add(i12(opcode))),
                    Kind::Bsr => {
                        self.registers.pr = next;
                        delayed_branch!(next.wrapping_add(i12(opcode)));
                    }
                    Kind::Jmp => delayed_branch!(self.registers.gpr[n]),
                    Kind::Jsr => {
                        self.registers.pr = next;
                        delayed_branch!(self.registers.gpr[n]);
                    }
                    Kind::Rts => delayed_branch!(self.registers.pr),
                }

                room -= 1;
                if room == 0 {
                    break;
                }
            }

            passed += from - room;
            ticks -= from - room;
            let stops = passed >= left || ticks == 0;
            // Nothing else can bring an interrupt
            let interrupted = anything && mem::take(&mut self.look_again) && self.interrupted(bus);
            // Each loop is looked at once
            let looped = looped && last_loop != Some(pc);
            if stops || interrupted || looped {
                self.registers.pc = pc;
                self.registers.next_pc = next;
                self.registers.next_op_in_delay_slot = delayed;
                bus.increment_cycle_counter(mem::take(&mut passed));
                if stops || interrupted {
                    return;
                }
                last_loop = Some(pc);
                ticks -= self.pass_short_loop(ticks, bus);
                if ticks == 0 {
                    return;
                }
                left = bus.cycles_left();
            }
        }
    }

    /// Whether there is an interrupt that the processor takes.
    #[inline]
    pub(crate) fn interrupted<Bus: BusInterface>(&self, bus: &Bus) -> bool {
        let mask = self.registers.sr.interrupt_mask;
        mask < bus.interrupt_level() || mask < self.sh7604.internal_interrupt.priority
    }
}

fn i12(opcode: u16) -> u32 {
    (i32::from(((opcode as i16) << 4) >> 4) << 1) as u32
}
