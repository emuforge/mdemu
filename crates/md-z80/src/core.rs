//! The processor: its registers, and when it runs.

use crate::{BusInterface, InterruptLine};
use md_bits::{GetBit, U16Ext};

mod instructions;

use forge_state::{StateIo, Stateful};

/// The flags. `x` and `y` are the two that have no name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Flags {
    /// Bit 7.
    pub sign: bool,
    /// Bit 6.
    pub zero: bool,
    /// Bit 5.
    pub y: bool,
    /// Bit 4.
    pub half_carry: bool,
    /// Bit 3.
    pub x: bool,
    /// Bit 2, which is also parity.
    pub overflow: bool,
    /// Bit 1.
    pub subtract: bool,
    /// Bit 0.
    pub carry: bool,
}

impl From<Flags> for u8 {
    fn from(value: Flags) -> Self {
        (u8::from(value.sign) << 7)
            | (u8::from(value.zero) << 6)
            | (u8::from(value.y) << 5)
            | (u8::from(value.half_carry) << 4)
            | (u8::from(value.x) << 3)
            | (u8::from(value.overflow) << 2)
            | (u8::from(value.subtract) << 1)
            | u8::from(value.carry)
    }
}

impl From<u8> for Flags {
    fn from(value: u8) -> Self {
        Self {
            sign: value.bit(7),
            zero: value.bit(6),
            y: value.bit(5),
            half_carry: value.bit(4),
            x: value.bit(3),
            overflow: value.bit(2),
            subtract: value.bit(1),
            carry: value.bit(0),
        }
    }
}

/// What an interrupt does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InterruptMode {
    /// An instruction from the bus, which is RST $38 here.
    Mode0,
    /// RST $38.
    Mode1,
    /// A table of addresses, which is treated as mode 1 (see the interrupt).
    Mode2,
}

/// All that the processor holds. `ap` is A', and so on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registers {
    /// A.
    pub a: u8,
    /// F.
    pub f: Flags,
    /// B.
    pub b: u8,
    /// C.
    pub c: u8,
    /// D.
    pub d: u8,
    /// E.
    pub e: u8,
    /// H.
    pub h: u8,
    /// L.
    pub l: u8,
    /// A'.
    pub ap: u8,
    /// F'.
    pub fp: Flags,
    /// B'.
    pub bp: u8,
    /// C'.
    pub cp: u8,
    /// D'.
    pub dp: u8,
    /// E'.
    pub ep: u8,
    /// H'.
    pub hp: u8,
    /// L'.
    pub lp: u8,
    /// I.
    pub i: u8,
    /// R.
    pub r: u8,
    /// IX.
    pub ix: u16,
    /// IY.
    pub iy: u16,
    /// SP.
    pub sp: u16,
    /// PC.
    pub pc: u16,
    /// Whether interrupts are taken.
    pub iff1: bool,
    /// The copy of `iff1` that an NMI keeps.
    pub iff2: bool,
    /// What an interrupt does.
    pub interrupt_mode: InterruptMode,
    /// Whether the last instruction was EI.
    pub interrupt_delay: bool,
    /// The NMI line after the last instruction.
    pub last_nmi: InterruptLine,
    /// Whether it waits after HALT.
    pub halted: bool,
}

impl Registers {
    /// What they hold when the processor is turned on.
    #[must_use]
    pub fn new() -> Self {
        Self {
            a: 0xFF,
            f: 0xFF.into(),
            b: 0xFF,
            c: 0xFF,
            d: 0xFF,
            e: 0xFF,
            h: 0xFF,
            l: 0xFF,
            ap: 0xFF,
            fp: 0xFF.into(),
            bp: 0xFF,
            cp: 0xFF,
            dp: 0xFF,
            ep: 0xFF,
            hp: 0xFF,
            lp: 0xFF,
            i: 0xFF,
            r: 0xFF,
            ix: 0xFFFF,
            iy: 0xFFFF,
            sp: 0xFFFF,
            pc: 0x0000,
            iff1: false,
            iff2: false,
            interrupt_mode: InterruptMode::Mode0,
            interrupt_delay: false,
            last_nmi: InterruptLine::High,
            halted: false,
        }
    }

    fn increment_r(&mut self) {
        self.r = (self.r.wrapping_add(1) & 0x7F) | (self.r & 0x80);
    }
}

impl Default for Registers {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Register8 {
    A,
    B,
    C,
    D,
    E,
    H,
    L,
    I,
    R,
    IXHigh,
    IXLow,
    IYHigh,
    IYLow,
}

impl Register8 {
    fn read_from(self, registers: &Registers) -> u8 {
        match self {
            Self::A => registers.a,
            Self::B => registers.b,
            Self::C => registers.c,
            Self::D => registers.d,
            Self::E => registers.e,
            Self::H => registers.h,
            Self::L => registers.l,
            Self::I => registers.i,
            Self::R => registers.r,
            Self::IXHigh => registers.ix.msb(),
            Self::IXLow => registers.ix.lsb(),
            Self::IYHigh => registers.iy.msb(),
            Self::IYLow => registers.iy.lsb(),
        }
    }

    fn write_to(self, value: u8, registers: &mut Registers) {
        match self {
            Self::A => {
                registers.a = value;
            }
            Self::B => {
                registers.b = value;
            }
            Self::C => {
                registers.c = value;
            }
            Self::D => {
                registers.d = value;
            }
            Self::E => {
                registers.e = value;
            }
            Self::H => {
                registers.h = value;
            }
            Self::L => {
                registers.l = value;
            }
            Self::I => {
                registers.i = value;
            }
            Self::R => {
                registers.r = value;
            }
            Self::IXHigh => {
                registers.ix.set_msb(value);
            }
            Self::IXLow => {
                registers.ix.set_lsb(value);
            }
            Self::IYHigh => {
                registers.iy.set_msb(value);
            }
            Self::IYLow => {
                registers.iy.set_lsb(value);
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Register16 {
    AF,
    BC,
    DE,
    HL,
    IX,
    IY,
    SP,
}

impl Register16 {
    fn read_from(self, registers: &Registers) -> u16 {
        match self {
            Self::AF => u16::from_be_bytes([registers.a, registers.f.into()]),
            Self::BC => u16::from_be_bytes([registers.b, registers.c]),
            Self::DE => u16::from_be_bytes([registers.d, registers.e]),
            Self::HL => u16::from_be_bytes([registers.h, registers.l]),
            Self::IX => registers.ix,
            Self::IY => registers.iy,
            Self::SP => registers.sp,
        }
    }

    fn write_to(self, value: u16, registers: &mut Registers) {
        match self {
            Self::AF => {
                let [a, f] = value.to_be_bytes();
                registers.a = a;
                registers.f = f.into();
            }
            Self::BC => {
                let [b, c] = value.to_be_bytes();
                registers.b = b;
                registers.c = c;
            }
            Self::DE => {
                let [d, e] = value.to_be_bytes();
                registers.d = d;
                registers.e = e;
            }
            Self::HL => {
                let [h, l] = value.to_be_bytes();
                registers.h = h;
                registers.l = l;
            }
            Self::IX => {
                registers.ix = value;
            }
            Self::IY => {
                registers.iy = value;
            }
            Self::SP => {
                registers.sp = value;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IndexRegister {
    IX,
    IY,
}

impl IndexRegister {
    fn read_from(self, registers: &Registers) -> u16 {
        match self {
            Self::IX => registers.ix,
            Self::IY => registers.iy,
        }
    }

    fn high_byte(self) -> Register8 {
        match self {
            Self::IX => Register8::IXHigh,
            Self::IY => Register8::IYHigh,
        }
    }

    fn low_byte(self) -> Register8 {
        match self {
            Self::IX => Register8::IXLow,
            Self::IY => Register8::IYLow,
        }
    }
}

impl From<IndexRegister> for Register16 {
    fn from(value: IndexRegister) -> Self {
        match value {
            IndexRegister::IX => Register16::IX,
            IndexRegister::IY => Register16::IY,
        }
    }
}

/// A Z80.
#[derive(Debug, Clone)]
pub struct Z80 {
    registers: Registers,
    stalled: bool,
    t_cycles_wait: u32,
    // It is not saved, as it is only for who asks
    used_r: bool,
}

impl Z80 {
    const MINIMUM_T_CYCLES: u32 = 4;

    /// A processor that was just turned on.
    #[must_use]
    pub fn new() -> Self {
        Self { registers: Registers::new(), stalled: false, t_cycles_wait: 0, used_r: false }
    }

    /// The program counter.
    #[must_use]
    pub fn pc(&self) -> u16 {
        self.registers.pc
    }

    /// All of its registers.
    #[must_use]
    pub fn registers(&self) -> &Registers {
        &self.registers
    }

    /// Sets all of its registers.
    pub fn set_registers(&mut self, registers: Registers) {
        self.registers = registers;
    }

    /// Whether it has let go of the bus.
    #[must_use]
    #[inline]
    pub fn stalled(&self) -> bool {
        self.stalled
    }

    /// Execute a single instruction (or the interrupt service routine) and return how many T-cycles it took.
    pub fn execute_instruction<B: BusInterface>(&mut self, bus: &mut B) -> u32 {
        if bus.reset() {
            // RESET is asserted; reset internal state
            self.registers.i = 0;
            self.registers.r = 0;
            self.registers.pc = 0;
            self.registers.iff1 = false;
            self.registers.iff2 = false;
            self.registers.interrupt_mode = InterruptMode::Mode0;
            self.registers.interrupt_delay = false;
            self.registers.last_nmi = InterruptLine::High;
            self.registers.halted = false;
            self.stalled = false;

            return Self::MINIMUM_T_CYCLES;
        }

        if bus.busreq() {
            // BUSREQ is asserted; Z80 is halted
            self.stalled = true;
            return Self::MINIMUM_T_CYCLES;
        }

        self.stalled = false;

        instructions::execute(self, bus)
    }

    /// How many T-cycles of the instruction that has run are left. At 0, [`Z80::tick`] runs the next.
    #[inline]
    #[must_use]
    pub fn t_cycles_left(&self) -> u32 {
        self.t_cycles_wait
    }

    /// The same processor with this many T-cycles of its instruction left, and R moved on by this.
    #[must_use]
    pub fn moved_on(&self, t_cycles_left: u32, r: u64) -> Self {
        let mut moved = self.clone();
        moved.t_cycles_wait = t_cycles_left;
        let old = self.registers.r;
        moved.registers.r = (old & 0x80) | (u64::from(old).wrapping_add(r) & 0x7F) as u8;
        moved
    }

    /// Whether it goes on as this one does, but for R and for what is left of its instruction.
    #[must_use]
    pub fn goes_on_as(&self, other: &Self) -> bool {
        let registers = Registers { r: self.registers.r, ..other.registers.clone() };
        self.registers == registers && self.stalled == other.stalled
    }

    /// Whether an instruction read or wrote R itself since this was last asked.
    #[inline]
    pub fn take_used_r(&mut self) -> bool {
        std::mem::take(&mut self.used_r)
    }

    /// Passes the rest of the instruction that has run, or this many T-cycles of it when that is
    /// less, and says how many. It is the same as that many calls of [`Z80::tick`].
    #[inline]
    pub fn pass(&mut self, t_cycles: u32) -> u32 {
        let passed = self.t_cycles_wait.min(t_cycles);
        self.t_cycles_wait -= passed;
        passed
    }

    /// Tick the Z80 for a single T-cycle.
    ///
    /// When run using this method, the Z80 will immediately execute an instruction in full and
    /// internally record how many cycles the instruction took; the next instruction will be
    /// executed after calling `tick()` that many times, and so on.
    #[inline]
    pub fn tick<B: BusInterface>(&mut self, bus: &mut B) {
        if self.t_cycles_wait > 0 {
            self.t_cycles_wait -= 1;
        } else {
            // Subtract 1 to account for the current tick() call
            self.t_cycles_wait = self.execute_instruction(bus) - 1;
        }
    }
}

impl Default for Z80 {
    fn default() -> Self {
        Self::new()
    }
}

impl Stateful for Flags {
    fn state(&mut self, io: &mut StateIo) {
        let mut bits = u8::from(*self);
        bits.state(io);
        if io.loading() {
            *self = bits.into();
        }
    }
}

impl Stateful for InterruptMode {
    fn state(&mut self, io: &mut StateIo) {
        let mut mode = *self as u8;
        mode.state(io);
        if io.loading() {
            *self = match mode {
                0 => Self::Mode0,
                1 => Self::Mode1,
                _ => Self::Mode2,
            };
        }
    }
}

impl Stateful for Registers {
    fn state(&mut self, io: &mut StateIo) {
        self.a.state(io);
        self.f.state(io);
        for r in [&mut self.b, &mut self.c, &mut self.d, &mut self.e, &mut self.h, &mut self.l] {
            r.state(io);
        }
        self.ap.state(io);
        self.fp.state(io);
        for r in
            [&mut self.bp, &mut self.cp, &mut self.dp, &mut self.ep, &mut self.hp, &mut self.lp]
        {
            r.state(io);
        }
        self.i.state(io);
        self.r.state(io);
        for r in [&mut self.ix, &mut self.iy, &mut self.sp, &mut self.pc] {
            r.state(io);
        }
        self.iff1.state(io);
        self.iff2.state(io);
        self.interrupt_mode.state(io);
        self.interrupt_delay.state(io);
        let mut low = self.last_nmi == InterruptLine::Low;
        low.state(io);
        self.last_nmi = if low { InterruptLine::Low } else { InterruptLine::High };
        self.halted.state(io);
    }
}

impl Stateful for Z80 {
    fn state(&mut self, io: &mut StateIo) {
        io.section(*b"Z80 ", 1, |io, _| {
            self.registers.state(io);
            self.stalled.state(io);
            self.t_cycles_wait.state(io);
        });
    }
}

#[cfg(test)]
mod tests;
