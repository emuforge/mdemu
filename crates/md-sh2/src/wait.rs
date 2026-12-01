//! Loops that wait are passed without running them.
//!
//! **Why it is exact.** A pass of a loop is recorded while it runs. It is a wait when it comes
//! back to the same registers, and nothing else of the processor changed on the way: it wrote
//! nothing, filled no line of the cache, left the cache's order of use alone in each instruction,
//! and used none of what is in the SH7604. All that it read outside can be looked at again
//! ([`BusInterface::can_look`]). Then the next pass is the same, with the same cycles, for as
//! long as it reads the same. All else that could end it is looked at before each run: what it
//! reads, a reset, an interrupt and DMA. Those cannot change while the processor does nothing
//! but read.
//!
//! **Registers that count** may change too, such as in loops that only take time. Each pass then
//! adds the same to each of them. All instructions that use one add a constant to it, or compare
//! it ([`Kind`]). No other instruction uses one, so that the rest stays the same for as long as
//! the comparisons give the same. How many passes that is for is found ahead: until one of both
//! values would wrap, or both could be the same, or the other one could be larger.
//!
//! **Short loops that only count** are often over before a pass could be recorded. A branch that
//! goes back a little starts [`Sh2::pass_short_loop`], which looks at the instructions instead,
//! while a slice runs. It is for loops that only have additions of constants and comparisons, and
//! are in one line that is in the cache, so that reading them changes nothing.
//!
//! The processor has to stop at the same instruction as it would. So the run is counted as
//! [`Sh2::execute`] counts it, with its slices and delay slots, and the registers are those that
//! were recorded there.
//!
//! What is recorded is not in a state. It is dropped when one is loaded, and when an instruction
//! runs that is not part of the loop.

use crate::Sh2;
use crate::bus::{BusInterface, OpSize};
use crate::registers::Sh2Registers;

/// The most instructions that a pass can have.
const MOST_INSTRUCTIONS: usize = 24;
/// The most that a pass can read outside.
const MOST_READS: usize = 8;
/// The fewest passes that a loop with registers that count has to be passed for.
const FEWEST_PASSES: u64 = 16;
/// How many runs have to stop close to each other before a pass is recorded.
const CLOSE_RUNS: u8 = 2;
/// How many runs nothing is recorded for after a loop that was no wait. It doubles each time, up
/// to the second number, until one is.
const PAUSE: (u8, u8) = (12, 192);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Mode {
    /// The processor runs, and where it stops is looked at.
    #[default]
    Off,
    /// A pass is being recorded. It can take more than one run.
    Recording,
    /// The processor is in a wait, at `at`.
    Known,
}

#[derive(Debug, Clone, Copy)]
struct Read {
    address: u32,
    size: u8,
    value: u32,
}

impl Read {
    fn is_the_same<Bus: BusInterface>(&self, bus: &mut Bus) -> bool {
        let value = match self.size {
            OpSize::BYTE => bus.look::<{ OpSize::BYTE }>(self.address),
            OpSize::WORD => bus.look::<{ OpSize::WORD }>(self.address),
            _ => bus.look::<{ OpSize::LONGWORD }>(self.address),
        };
        value == self.value
    }
}

/// What an instruction does with registers.
enum Kind {
    /// It uses none of R0 to R15, and does not depend on them.
    None,
    /// It only adds a constant to a register.
    Adds,
    /// It compares register N with register M, or with 0, and uses nothing else. The result
    /// depends only on which of both is larger, if any. DT also adds a constant before that.
    Compares { n: usize, m: Option<usize>, signed: bool },
    /// It can use R0, R15 and the two registers that can be in an instruction.
    Other,
}

impl Kind {
    fn of(opcode: u16) -> Self {
        let (n, m) = (usize::from((opcode >> 8) & 0xF), usize::from((opcode >> 4) & 0xF));
        match opcode {
            // NOP, CLRT and SETT
            0x0009 | 0x0008 | 0x0018 => Self::None,
            // BT, BF, BT/S, BF/S and BRA
            0x8900..=0x89FF | 0x8B00..=0x8BFF | 0x8D00..=0x8DFF | 0x8F00..=0x8FFF => Self::None,
            0xA000..=0xAFFF => Self::None,
            // ADD #imm,Rn
            0x7000..=0x7FFF => Self::Adds,
            // DT Rn, CMP/PZ Rn and CMP/PL Rn
            _ if matches!(opcode & 0xF0FF, 0x4010 | 0x4011 | 0x4015) => {
                Self::Compares { n, m: None, signed: true }
            }
            // TST Rn,Rn
            _ if opcode & 0xF00F == 0x2008 && n == m => Self::Compares { n, m: None, signed: true },
            // CMP/EQ, CMP/GE and CMP/GT Rm,Rn, then CMP/HS and CMP/HI
            _ if matches!(opcode & 0xF00F, 0x3000 | 0x3003 | 0x3007) => {
                Self::Compares { n, m: Some(m), signed: true }
            }
            _ if matches!(opcode & 0xF00F, 0x3002 | 0x3006) => {
                Self::Compares { n, m: Some(m), signed: false }
            }
            _ => Self::Other,
        }
    }
}

/// A value that each pass adds the same to.
#[derive(Debug, Clone, Copy)]
struct Counter {
    value: i64,
    add: i64,
}

impl Counter {
    /// How many passes later it is still from `least` to `most`.
    fn passes_within(self, least: i64, most: i64) -> u64 {
        let room = match self.add.signum() {
            0 => return u64::MAX,
            1 => most - self.value,
            _ => self.value - least,
        };
        (room / self.add.abs()) as u64
    }

    /// How many passes later it still compares with 0 as it does now.
    fn passes_with_the_same_sign(self) -> u64 {
        match self.value.signum() {
            0 if self.add == 0 => u64::MAX,
            0 => 0,
            1 => self.passes_within(1, i64::MAX / 2),
            _ => self.passes_within(i64::MIN / 2, -1),
        }
    }
}

/// How many passes later a comparison of two registers still gives the same: none of them
/// wrapped, and their difference has the same sign. Each is its value and what is added to it.
fn passes_with_the_same_result(n: (u32, u32), m: (u32, u32), signed: bool) -> u64 {
    let (least, most) =
        if signed { (i32::MIN.into(), i32::MAX.into()) } else { (0, u32::MAX.into()) };
    let counter = |(value, add): (u32, u32)| {
        let value = if signed { i64::from(value as i32) } else { i64::from(value) };
        Counter { value, add: i64::from(add as i32) }
    };
    let (n, m) = (counter(n), counter(m));
    let difference = Counter { value: n.value - m.value, add: n.add - m.add };
    n.passes_within(least, most)
        .min(m.passes_within(least, most))
        .min(difference.passes_with_the_same_sign())
}

/// What is known about the loop that the processor is in.
#[derive(Debug, Clone, Default)]
pub struct Wait {
    pub(crate) mode: Mode,
    /// The registers before each instruction of the recorded pass.
    registers: Vec<Sh2Registers>,
    opcodes: Vec<u16>,
    /// The registers that count, and what each pass adds to them.
    counters: Vec<(usize, u32)>,
    /// How many passes were begun since the one that was recorded, which is 0.
    passes: u64,
    /// The last one that is known to be like the recorded one.
    last: u64,
    /// The cycles of each instruction.
    cycles: Vec<u64>,
    reads: Vec<Read>,
    /// Which instruction is next.
    at: usize,
    /// The cycles of a whole pass.
    pass: u64,
    /// The cache's order of use, when the pass began.
    order: Vec<u8>,
    last_pc: u32,
    close: u8,
    pause: u8,
    /// How long the last pause was, or 0 after a wait.
    last_pause: u8,
}

impl Wait {
    /// The processor stopped at `pc`. Finds out whether it could be in a loop.
    #[inline]
    fn stopped(&mut self, pc: u32) {
        if self.pause != 0 {
            self.pause -= 1;
            return;
        }
        let close = pc.wrapping_sub(self.last_pc).wrapping_add(48) < 96;
        self.last_pc = pc;
        self.close = if close { self.close + 1 } else { 0 };
        if self.close == CLOSE_RUNS {
            self.close = 0;
            self.mode = Mode::Recording;
            self.registers.clear();
            self.opcodes.clear();
            self.cycles.clear();
            self.reads.clear();
        }
    }

    /// Counts instructions as [`Sh2::execute`] does, until `left` cycles passed. Gives how many
    /// did.
    fn count(&mut self, slice: u64, left: u64) -> u64 {
        let length = self.cycles.len() as u64;
        let mut passed = 0;
        while passed < left {
            let mut ticks = slice;
            // It does not stop after a delay slot at the start of a slice
            if self.registers[self.at].next_op_in_delay_slot {
                passed += self.step();
                ticks -= 1;
            }
            // Whole passes in which it cannot stop
            while ticks >= length && passed + self.pass < left {
                passed += self.pass;
                ticks -= length;
                self.passes += 1;
            }
            for _ in 0..ticks {
                passed += self.step();
                if passed >= left {
                    break;
                }
            }
        }
        passed
    }

    /// Goes to the next instruction, and gives the cycles of the one before it.
    #[inline(always)]
    fn step(&mut self) -> u64 {
        let cycles = self.cycles[self.at];
        self.at += 1;
        if self.at == self.cycles.len() {
            self.at = 0;
            self.passes += 1;
        }
        cycles
    }

    /// Writes what the registers are now.
    #[inline]
    fn write_registers(&self, registers: &mut Sh2Registers) {
        registers.clone_from(&self.registers[self.at]);
        for &(register, add) in &self.counters {
            let value = &mut registers.gpr[register];
            *value = value.wrapping_add(add.wrapping_mul(self.passes as u32));
        }
    }

    /// Whether a run of this many cycles has only passes that are like the recorded one.
    #[inline]
    fn is_long_enough(&self, cycles: u64) -> bool {
        // With what is left of two passes, and the slow instructions at its end
        self.last == u64::MAX || self.passes + cycles / self.pass + 3 <= self.last
    }

    /// The recorded pass ended with these registers, at the instruction at which it began. Finds
    /// out whether the next ones are like it, and how many. False if they are not.
    fn find_counters(&mut self, end: &Sh2Registers) -> bool {
        let start = &self.registers[0];
        if (Sh2Registers { gpr: start.gpr, ..end.clone() }) != *start {
            return false;
        }
        self.passes = 1;
        self.last = u64::MAX;
        self.counters.clear();
        let mut counts = [None; 16];
        for (register, counts) in counts.iter_mut().enumerate() {
            if start.gpr[register] != end.gpr[register] {
                let add = end.gpr[register].wrapping_sub(start.gpr[register]);
                *counts = Some(add);
                self.counters.push((register, add));
            }
        }
        if self.counters.is_empty() {
            return true;
        }
        for (i, &opcode) in self.opcodes.iter().enumerate() {
            match Kind::of(opcode) {
                Kind::None | Kind::Adds => {}
                Kind::Compares { n, m, signed } => {
                    // DT compares what it leaves, and the others change no register
                    let gpr = &self.registers.get(i + 1).unwrap_or(end).gpr;
                    let counter = |register: usize| (gpr[register], counts[register].unwrap_or(0));
                    let passes =
                        passes_with_the_same_result(counter(n), m.map_or((0, 0), counter), signed);
                    self.last = self.last.min(passes);
                }
                Kind::Other => {
                    let (n, m) = ((opcode >> 8) & 0xF, (opcode >> 4) & 0xF);
                    if [n, m, 0, 15].iter().any(|&r| counts[usize::from(r)].is_some()) {
                        return false;
                    }
                }
            }
        }
        self.last >= FEWEST_PASSES
    }
}

/// The bus while a pass is recorded, or while the rest of a run is the recorded one.
struct Recorder<'a, Bus> {
    bus: &'a mut Bus,
    wait: Wait,
    /// The cycles at the end of the instruction before.
    cycles: u64,
    /// It is no wait, or no longer.
    failed: bool,
}

impl<Bus: BusInterface> Recorder<'_, Bus> {
    /// Looks at what an instruction did. Failing too often costs time, and nothing else.
    fn look_at_instruction(&mut self, cpu: &Sh2, opcode: u16) {
        let wait = &mut self.wait;
        let cycles = self.bus.cycles() - self.cycles;
        if wait.mode == Mode::Known {
            let expected = wait.step();
            let mut registers = Sh2Registers::default();
            wait.write_registers(&mut registers);
            self.failed |= cycles != expected || cpu.registers != registers;
        } else {
            self.failed |= wait.order != cpu.cache.order();
            wait.cycles.push(cycles);
            wait.opcodes.push(opcode);
            if cpu.registers.pc == wait.registers[0].pc {
                self.failed |= !wait.find_counters(&cpu.registers);
                wait.mode = Mode::Known;
                wait.at = 0;
                wait.pass = wait.cycles.iter().sum();
                let mask = cpu.registers.sr.interrupt_mask;
                self.failed |= wait.registers.iter().any(|r| r.sr.interrupt_mask != mask);
            } else {
                wait.registers.push(cpu.registers.clone());
                self.failed |= wait.cycles.len() == MOST_INSTRUCTIONS;
            }
        }
    }
}

impl<Bus: BusInterface> BusInterface for Recorder<'_, Bus> {
    fn read<const SIZE: u8>(&mut self, address: u32) -> u32 {
        // Before it is read, as reading can change what can be looked at
        let can_look = self.bus.can_look::<SIZE>(address);
        let value = self.bus.read::<SIZE>(address);
        if !can_look || self.wait.reads.len() == MOST_READS {
            self.failed = true;
        } else if self.wait.mode == Mode::Recording {
            self.wait.reads.push(Read { address, size: SIZE, value });
        }
        value
    }

    fn read_cache_line(&mut self, address: u32) -> [u16; 8] {
        self.failed = true;
        self.bus.read_cache_line(address)
    }

    fn write<const SIZE: u8>(&mut self, address: u32, value: u32) {
        self.failed = true;
        self.bus.write::<SIZE>(address, value);
    }

    fn can_look<const SIZE: u8>(&self, address: u32) -> bool {
        self.bus.can_look::<SIZE>(address)
    }

    fn look<const SIZE: u8>(&mut self, address: u32) -> u32 {
        self.bus.look::<SIZE>(address)
    }

    fn reset(&self) -> bool {
        self.bus.reset()
    }

    fn interrupt_level(&self) -> u8 {
        self.bus.interrupt_level()
    }

    fn dma_request_0(&self) -> bool {
        self.bus.dma_request_0()
    }

    fn dma_request_1(&self) -> bool {
        self.bus.dma_request_1()
    }

    fn acknowledge_dreq_1(&mut self) {
        self.failed = true;
        self.bus.acknowledge_dreq_1();
    }

    fn serial_rx(&mut self) -> Option<u8> {
        self.bus.serial_rx()
    }

    fn serial_tx(&mut self, value: u8) {
        self.bus.serial_tx(value);
    }

    fn increment_cycle_counter(&mut self, cycles: u64) {
        self.bus.increment_cycle_counter(cycles);
    }

    fn should_stop_execution(&self) -> bool {
        self.bus.should_stop_execution()
    }

    fn cycles(&self) -> u64 {
        self.bus.cycles()
    }

    fn cycles_left(&self) -> u64 {
        self.bus.cycles_left()
    }

    fn can_pass(&self) -> bool {
        false
    }

    #[inline]
    fn instruction_starts(&mut self, _cpu: &mut Sh2) {
        self.cycles = self.bus.cycles();
    }

    #[inline]
    fn instruction_ended(&mut self, cpu: &mut Sh2, opcode: u16) {
        if !self.failed {
            self.look_at_instruction(cpu, opcode);
        }
    }
}

/// Which result this comparison, for which [`Kind::of`] gives [`Kind::Compares`], puts into T.
fn result(opcode: u16, n: u32, m: u32) -> bool {
    match opcode & 0xF00F {
        // DT (with what it leaves), and TST Rn,Rn
        0x4000 | 0x2008 => n == 0,
        0x4001 => n as i32 >= 0,
        0x4005 => n as i32 > 0,
        0x3000 => n == m,
        0x3002 => n >= m,
        0x3003 => n as i32 >= m as i32,
        0x3006 => n > m,
        _ => n as i32 > m as i32,
    }
}

impl Sh2 {
    /// A branch to a few instructions before it was just taken. If this is a loop that only
    /// counts, whole passes of it are passed, for at most `ticks` instructions. Gives how many
    /// were.
    ///
    /// No pass is passed in which the branch would not be taken, or in which a slice could stop
    /// because of its cycles. So after them, the processor is at the same instruction, with more
    /// added to its registers, and with the T of the last comparison.
    #[inline(never)]
    pub(crate) fn pass_short_loop<Bus: BusInterface>(&mut self, ticks: u64, bus: &mut Bus) -> u64 {
        let delayed = self.registers.next_op_in_delay_slot;
        let start = if delayed { self.registers.next_pc } else { self.registers.pc };
        let Some((line, words)) = self.cache.code_line() else { return 0 };
        let word = |address: u32| {
            let i = address.wrapping_sub(line);
            if i < 16 { Some(words[i as usize / 2]) } else { None }
        };
        if !bus.can_pass() {
            return 0;
        }

        // What the instructions until the one that is looked at add
        let mut add = [0_u32; 16];
        // The last comparison in a pass, with its values in the next one
        let mut compared = None;
        let mut look = |opcode: u16| {
            let register = usize::from((opcode >> 8) & 0xF);
            match Kind::of(opcode) {
                Kind::Adds => add[register] = add[register].wrapping_add(opcode as i8 as u32),
                Kind::Compares { n, m, signed } => {
                    if opcode & 0xF0FF == 0x4010 {
                        add[n] = add[n].wrapping_sub(1);
                    }
                    let value = |r: usize| (r, self.registers.gpr[r].wrapping_add(add[r]));
                    compared = Some((opcode, value(n), m.map(value), signed));
                }
                Kind::None if opcode == 0x0009 => {}
                Kind::None | Kind::Other => return false,
            }
            true
        };

        // The delay slot of the branch that was taken is the first instruction
        let mut length = 1;
        if delayed {
            if !word(self.registers.pc).is_some_and(&mut look) {
                return 0;
            }
            length = 2;
        }
        let mut address = start;
        let branch = loop {
            let Some(opcode) = word(address) else { return 0 };
            if opcode & 0xF900 == 0x8900 {
                break opcode;
            }
            if !look(opcode) {
                return 0;
            }
            length += 1;
            address = address.wrapping_add(2);
        };
        // It has to be the branch that was taken
        let target = address.wrapping_add(4).wrapping_add((i32::from(branch as i8) << 1) as u32);
        let is_delayed = branch & 0x0400 != 0;
        if target != start
            || is_delayed != delayed
            || (delayed && self.registers.pc != address.wrapping_add(2))
        {
            return 0;
        }

        let taken_with = branch & 0x0200 == 0;
        if self.registers.sr.t != taken_with {
            return 0;
        }
        let cycles = length + if delayed { 1 } else { 2 };
        let mut passes = (bus.cycles_left().saturating_sub(1) / cycles).min(ticks / length);
        if let Some((opcode, (n, n_value), m, signed)) = compared {
            let (m_value, m_add) = m.map_or((0, 0), |(m, value)| (value, add[m]));
            if result(opcode, n_value, m_value) != taken_with {
                return 0;
            }
            let same = passes_with_the_same_result((n_value, add[n]), (m_value, m_add), signed);
            passes = passes.min(same.saturating_add(1));
        }

        for (register, add) in self.registers.gpr.iter_mut().zip(add) {
            *register = register.wrapping_add(add.wrapping_mul(passes as u32));
        }
        bus.increment_cycle_counter(passes * cycles);
        passes * length
    }

    /// Runs until the bus says that it should stop, in slices of at most `slice` instructions.
    /// Interrupts, resets and DMA are looked at before each slice.
    #[inline]
    pub fn run<Bus: BusInterface>(&mut self, slice: u64, bus: &mut Bus) {
        if bus.should_stop_execution() {
            return;
        }
        if self.wait.mode != Mode::Off && self.run_wait(slice, bus) {
            return;
        }
        while !bus.should_stop_execution() {
            self.execute(slice, bus);
        }
        self.wait.stopped(self.registers.pc);
    }

    /// Passes a run when it is all a wait, or records one. False when it did not run.
    fn run_wait<Bus: BusInterface>(&mut self, slice: u64, bus: &mut Bus) -> bool {
        if self.wait.mode == Mode::Known {
            let left = bus.cycles_left();
            if self.wait.is_long_enough(left) && self.nothing_can_end_the_wait(bus) {
                self.wait.last_pause = 0;
                let passed = self.wait.count(slice, left);
                bus.increment_cycle_counter(passed);
                self.wait.write_registers(&mut self.registers);
                return true;
            }
            self.wait.mode = Mode::Off;
            return false;
        }

        let mut wait = std::mem::take(&mut self.wait);
        if wait.registers.is_empty() {
            wait.registers.push(self.registers.clone());
            wait.order.clear();
            wait.order.extend_from_slice(self.cache.order());
        }
        self.own_changes = false;
        let mut recorder = Recorder { bus, wait, cycles: 0, failed: false };
        while !recorder.should_stop_execution() {
            self.execute(slice, &mut recorder);
        }
        let failed = recorder.failed || self.own_changes;
        self.wait = recorder.wait;
        if failed {
            self.wait.mode = Mode::Off;
            let pause = self.wait.last_pause.saturating_mul(2).clamp(PAUSE.0, PAUSE.1);
            (self.wait.pause, self.wait.last_pause) = (pause, pause);
        }
        true
    }

    /// Whether nothing but the loop's own instructions runs, and they read the same. All of it
    /// stays as it is until the run ends.
    fn nothing_can_end_the_wait<Bus: BusInterface>(&self, bus: &mut Bus) -> bool {
        let level = bus.interrupt_level().max(self.sh7604.internal_interrupt.priority);
        level <= self.registers.sr.interrupt_mask
            && !bus.reset()
            && !self.reset_pending
            && self.dmac.is_idle(bus)
            && self.wait.reads.iter().all(|read| {
                (match read.size {
                    OpSize::BYTE => bus.can_look::<{ OpSize::BYTE }>(read.address),
                    OpSize::WORD => bus.can_look::<{ OpSize::WORD }>(read.address),
                    _ => bus.can_look::<{ OpSize::LONGWORD }>(read.address),
                }) && read.is_the_same(bus)
            })
    }
}
