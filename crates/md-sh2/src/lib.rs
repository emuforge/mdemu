//! The Hitachi SH-2 and the rest of its SH7604, for any bus. The 32X has two of them.
//!
//! It does not keep time: an instruction is one cycle and what its accesses to memory take, which
//! the bus counts. Ported from jgenesis's `sh2-emu` (`ATTRIBUTION.md`), without its debugger,
//! disassembler and log.
#![forbid(unsafe_code)]

mod bus;
mod cache;
mod divu;
mod dma;
mod frt;
mod instructions;
mod registers;
mod sci;
mod wait;
mod wdt;

pub use crate::bus::{BusInterface, OpSize};
use crate::cache::CpuCache;
use crate::divu::DivisionUnit;
use crate::dma::DmaController;
use crate::frt::FreeRunTimer;
use crate::registers::{Sh2Registers, Sh7604Registers};
use crate::sci::SerialInterface;
use crate::wait::Wait;
use crate::wdt::WatchdogTimer;
use std::mem;

const RESET_PC_VECTOR: u32 = 0x00000000;
const RESET_SP_VECTOR: u32 = 0x00000004;

const RESET_INTERRUPT_MASK: u8 = 15;
const RESET_VBR: u32 = 0x00000000;

const BASE_IRL_VECTOR_NUMBER: u32 = 64;

// R15 is the hardware stack pointer
const SP: usize = 15;

// Only A0-28 are visible externally; A29-31 are handled internally
const EXTERNAL_ADDRESS_MASK: u32 = 0x1FFFFFFF;
const CACHE_LINE_MASK: u32 = EXTERNAL_ADDRESS_MASK & !0xF;

/// An SH7604: the processor, its cache, and what else is in it.
#[derive(Debug, Clone)]
pub struct Sh2 {
    registers: Sh2Registers,
    cache: CpuCache,
    sh7604: Sh7604Registers,
    dmac: DmaController,
    free_run_timer: FreeRunTimer,
    watchdog_timer: WatchdogTimer,
    divu: DivisionUnit,
    serial: SerialInterface,
    reset_pending: bool,
    /// An instruction changed or used what only this processor has, other than its registers.
    /// Not in a state, as only [`Wait`] uses it while it records.
    own_changes: bool,
    /// An interrupt may have come, or `looped` was set. These two are not in a state, as they
    /// are only used while a slice runs.
    look_again: bool,
    /// A branch went back a little, so that the code may be a short loop.
    looped: bool,
    /// Not in a state, and dropped when one is loaded.
    wait: Wait,
}

impl forge_state::Stateful for Sh2 {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let Self {
            registers,
            cache,
            sh7604,
            dmac,
            free_run_timer,
            watchdog_timer,
            divu,
            serial,
            reset_pending,
            own_changes: _,
            look_again: _,
            looped: _,
            wait,
        } = self;
        if io.loading() {
            *wait = Wait::default();
        }
        registers.state(io);
        cache.state(io);
        sh7604.state(io);
        dmac.state(io);
        free_run_timer.state(io);
        watchdog_timer.state(io);
        divu.state(io);
        serial.state(io);
        reset_pending.state(io);
    }
}

impl Default for Sh2 {
    fn default() -> Self {
        Self::new()
    }
}

impl Sh2 {
    /// One that is reset before it runs.
    #[must_use]
    pub fn new() -> Self {
        Self {
            registers: Sh2Registers::default(),
            cache: CpuCache::new(),
            sh7604: Sh7604Registers::new(),
            dmac: DmaController::new(),
            free_run_timer: FreeRunTimer::new(),
            watchdog_timer: WatchdogTimer::new(),
            divu: DivisionUnit::new(),
            serial: SerialInterface::new(),
            reset_pending: true,
            own_changes: false,
            look_again: false,
            looped: false,
            wait: Wait::default(),
        }
    }

    /// Whether a savestate gave it only values that it can have.
    #[must_use]
    pub fn is_sane(&self) -> bool {
        self.registers.sr.interrupt_mask <= 15
            && self.cache.is_sane()
            && self.watchdog_timer.is_sane()
            && self.serial.is_sane()
    }

    /// Whether its cache is on.
    #[must_use]
    pub fn cache_enabled(&self) -> bool {
        self.cache.read_control() & 1 != 0
    }

    /// Execute up to `ticks` instructions.
    ///
    /// Will not execute any instructions if a reset is performed or an interrupt is handled.
    #[inline]
    pub fn execute<Bus: BusInterface>(&mut self, mut ticks: u64, bus: &mut Bus) {
        if ticks == 0 {
            return;
        }

        if bus.reset() {
            self.reset_pending = true;
            self.own_changes = true;
            // TODO how long does a reset take?
            bus.increment_cycle_counter(5);
            return;
        }

        if self.reset_pending {
            self.reset_pending = false;
            self.own_changes = true;

            // First 8 bytes of the address space contain the reset vector and the initial SP
            // TODO use different vectors for manual reset vs. power-on reset? 32X doesn't depend on this
            self.registers.pc = bus.read_longword(RESET_PC_VECTOR);
            self.registers.next_pc = self.registers.pc.wrapping_add(2);
            self.registers.next_op_in_delay_slot = false;

            self.registers.gpr[SP] = bus.read_longword(RESET_SP_VECTOR);

            self.registers.sr.interrupt_mask = RESET_INTERRUPT_MASK;
            self.registers.vbr = RESET_VBR;

            self.cache.purge_all();

            // TODO how long should this take?
            bus.increment_cycle_counter(5);

            return;
        }

        for _ in 0..ticks {
            if !self.try_tick_dma(bus) {
                break;
            }
        }

        // Interrupts cannot trigger in a delay slot per the SH7604 hardware manual
        // Before checking for interrupts, make sure the CPU is not in a delay slot
        if self.registers.next_op_in_delay_slot {
            self.execute_single_instruction(bus);
            ticks -= 1;
        }

        let external_interrupt_level = bus.interrupt_level();
        let internal_interrupt_level = self.sh7604.internal_interrupt.priority;
        let interrupt_mask = self.registers.sr.interrupt_mask;

        if external_interrupt_level > interrupt_mask
            && external_interrupt_level >= internal_interrupt_level
        {
            let vector_number = BASE_IRL_VECTOR_NUMBER + u32::from(external_interrupt_level >> 1);
            self.handle_exception(Some(external_interrupt_level), vector_number, bus);
            return;
        }

        if internal_interrupt_level > interrupt_mask {
            let vector_number: u32 = self.sh7604.internal_interrupt.vector_number.into();
            self.handle_exception(Some(internal_interrupt_level), vector_number, bus);
            return;
        }

        // No interrupt is waiting now. Only what sets the flag can change that: an access to
        // anything but a line that is in the cache, or a write to SR.
        self.look_again = false;
        let mut last_loop = None;
        while ticks != 0 {
            self.execute_single_instruction(bus);
            ticks -= 1;
            if bus.should_stop_execution() {
                return;
            }
            if self.look_again {
                self.look_again = false;
                if self.registers.sr.interrupt_mask < bus.interrupt_level()
                    || self.registers.sr.interrupt_mask < self.sh7604.internal_interrupt.priority
                {
                    return;
                }
                // Each loop is looked at once
                if mem::take(&mut self.looped) && last_loop != Some(self.registers.pc) {
                    last_loop = Some(self.registers.pc);
                    ticks -= self.pass_short_loop(ticks, bus);
                }
            }
        }
    }

    #[inline(always)]
    fn execute_single_instruction<Bus: BusInterface>(&mut self, bus: &mut Bus) {
        bus.instruction_starts(self);
        let pc = self.registers.pc;
        let opcode = self.read_opcode(pc, bus);

        self.registers.pc = self.registers.next_pc;
        self.registers.next_pc = self.registers.pc.wrapping_add(2);
        self.registers.next_op_in_delay_slot = false;

        instructions::decode::<Bus>(opcode)(self, opcode, bus);
        bus.increment_cycle_counter(1);
        bus.instruction_ended(self, opcode);
    }

    /// Advance internal peripherals by `system_cycles`, specifically the watchdog timer (WDT) and
    /// the serial interface (SCI). Also updates internal interrupt state.
    #[inline]
    pub fn tick_peripherals<Bus: BusInterface>(&mut self, system_cycles: u64, bus: &mut Bus) {
        self.watchdog_timer.tick(system_cycles);
        if !self.serial.is_idle() {
            self.serial.process(system_cycles, bus);
        }
        self.update_internal_interrupt_level();
    }

    #[inline(always)]
    fn read_byte<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u8 {
        if address >> 29 == 0
            && let Some(value) = self.cache.read_u8(address)
        {
            return value;
        }
        self.read_byte_elsewhere(address, bus)
    }

    /// Reads what is not in the cache.
    #[inline(never)]
    fn read_byte_elsewhere<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u8 {
        self.look_again = true;
        match address >> 29 {
            0 => self.cached_read_byte(address, bus),
            1 => bus.read_byte(address & EXTERNAL_ADDRESS_MASK),
            2 => {
                self.own_changes = true;
                self.cache.associative_purge(address);
                0
            }
            3..=5 => 0,
            6 => self.cache.read_data_array_u8(address),
            7 => {
                self.own_changes = true;
                self.read_internal_register_byte(address, bus)
            }
            _ => unreachable!("u32 >> 29 is always 0-7"),
        }
    }

    fn cached_read_byte<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u8 {
        if let Some(value) = self.cache.read_u8(address) {
            return value;
        }

        if self.cache.should_replace_data() {
            let cache_line = bus.read_cache_line(address & CACHE_LINE_MASK);
            let longword = self.cache.replace(address, cache_line);
            longword.to_be_bytes()[(address & 3) as usize]
        } else {
            bus.read_byte(address & EXTERNAL_ADDRESS_MASK)
        }
    }

    #[inline(always)]
    fn read_word<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u16 {
        if address >> 29 == 0
            && let Some(value) = self.cache.read_u16(address)
        {
            return value;
        }
        self.read_word_elsewhere(address, bus)
    }

    /// Reads what is not in the cache.
    #[inline(never)]
    fn read_word_elsewhere<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u16 {
        self.look_again = true;
        self.read_word_generic::<false, _>(address, bus)
    }

    #[inline(always)]
    fn read_opcode<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u16 {
        match self.cache.read_same_line(address) {
            Some(opcode) => opcode,
            None => self.read_other_opcode(address, bus),
        }
    }

    #[inline(never)]
    fn read_other_opcode<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u16 {
        self.look_again = true;
        self.read_word_generic::<true, _>(address, bus)
    }

    #[inline(always)]
    fn read_word_generic<const INSTRUCTION: bool, Bus: BusInterface>(
        &mut self,
        address: u32,
        bus: &mut Bus,
    ) -> u16 {
        match address >> 29 {
            0 => self.cached_read_word::<INSTRUCTION, _>(address, bus),
            1 => bus.read_word(address & EXTERNAL_ADDRESS_MASK),
            2 => {
                self.own_changes = true;
                self.cache.associative_purge(address);
                0
            }
            3..=5 => 0,
            6 if INSTRUCTION => self.cache.read_data_array_code(address),
            6 => self.cache.read_data_array_u16(address),
            7 => {
                self.own_changes = true;
                self.read_internal_register_word(address, bus)
            }
            _ => unreachable!("u32 >> 29 is always 0-7"),
        }
    }

    #[inline(always)]
    fn cached_read_word<const INSTRUCTION: bool, Bus: BusInterface>(
        &mut self,
        address: u32,
        bus: &mut Bus,
    ) -> u16 {
        let found =
            if INSTRUCTION { self.cache.read_code(address) } else { self.cache.read_u16(address) };
        if let Some(value) = found {
            return value;
        }

        if (INSTRUCTION && self.cache.should_replace_instruction())
            || (!INSTRUCTION && self.cache.should_replace_data())
        {
            let cache_line = bus.read_cache_line(address & CACHE_LINE_MASK);
            let longword = self.cache.replace(address, cache_line);
            (longword >> (16 * (((address >> 1) & 1) ^ 1))) as u16
        } else {
            bus.read_word(address & EXTERNAL_ADDRESS_MASK)
        }
    }

    #[inline(always)]
    fn read_longword<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u32 {
        if address >> 29 == 0
            && let Some(value) = self.cache.read_u32(address)
        {
            return value;
        }
        self.read_longword_elsewhere(address, bus)
    }

    /// Reads what is not in the cache.
    #[inline(never)]
    fn read_longword_elsewhere<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u32 {
        self.look_again = true;
        match address >> 29 {
            0 => self.cached_read_longword(address, bus),
            1 => bus.read_longword(address & EXTERNAL_ADDRESS_MASK),
            2 => {
                // FIFA Soccer 96 reads from associative purge addresses and doesn't use the values read
                // Seems like it expects reads to purge cache lines in addition to writes?
                self.own_changes = true;
                self.cache.associative_purge(address);
                0
            }
            3 => self.cache.read_address_array(address),
            4 | 5 => 0,
            6 => self.cache.read_data_array_u32(address),
            7 => {
                self.own_changes = true;
                self.read_internal_register_longword(address, bus)
            }
            _ => unreachable!("u32 >> 29 is always 0-7"),
        }
    }

    fn cached_read_longword<Bus: BusInterface>(&mut self, address: u32, bus: &mut Bus) -> u32 {
        if let Some(value) = self.cache.read_u32(address) {
            return value;
        }

        if self.cache.should_replace_data() {
            let cache_line = bus.read_cache_line(address & CACHE_LINE_MASK);
            self.cache.replace(address, cache_line)
        } else {
            bus.read_longword(address & EXTERNAL_ADDRESS_MASK)
        }
    }

    fn write_byte<Bus: BusInterface>(&mut self, address: u32, value: u8, bus: &mut Bus) {
        self.look_again = true;
        match address >> 29 {
            0 => {
                bus.write_byte(address & EXTERNAL_ADDRESS_MASK, value);
                self.cache.write_through_u8(address, value);
            }
            1 => bus.write_byte(address & EXTERNAL_ADDRESS_MASK, value),
            2 => {
                self.own_changes = true;
                self.cache.associative_purge(address);
            }
            3..=5 => {}
            6 => {
                self.own_changes = true;
                self.cache.write_data_array_u8(address, value);
            }
            7 => {
                self.own_changes = true;
                self.write_internal_register_byte(address, value, bus);
            }
            _ => unreachable!("u32 >> 29 is always 0-7"),
        }
    }

    fn write_word<Bus: BusInterface>(&mut self, address: u32, value: u16, bus: &mut Bus) {
        self.look_again = true;
        match address >> 29 {
            0 => {
                bus.write_word(address & EXTERNAL_ADDRESS_MASK, value);
                self.cache.write_through_u16(address, value);
            }
            1 => bus.write_word(address & EXTERNAL_ADDRESS_MASK, value),
            2 => {
                self.own_changes = true;
                self.cache.associative_purge(address);
            }
            3..=5 => {}
            6 => {
                self.own_changes = true;
                self.cache.write_data_array_u16(address, value);
            }
            7 => {
                self.own_changes = true;
                self.write_internal_register_word(address, value, bus);
            }
            _ => unreachable!("u32 >> 29 is always 0-7"),
        }
    }

    #[allow(clippy::match_same_arms)]
    fn write_longword<Bus: BusInterface>(&mut self, address: u32, value: u32, bus: &mut Bus) {
        self.look_again = true;
        match address >> 29 {
            0 => {
                bus.write_longword(address & EXTERNAL_ADDRESS_MASK, value);
                self.cache.write_through_u32(address, value);
            }
            1 => bus.write_longword(address & EXTERNAL_ADDRESS_MASK, value),
            2 => {
                self.own_changes = true;
                self.cache.associative_purge(address);
            }
            3 => {
                self.own_changes = true;
                self.cache.write_address_array(address, value);
            }
            4 | 5 => {}
            6 => {
                self.own_changes = true;
                self.cache.write_data_array_u32(address, value);
            }
            7 => {
                self.own_changes = true;
                self.write_internal_register_longword(address, value, bus);
            }
            _ => unreachable!("u32 >> 29 is always 0-7"),
        }
    }

    fn handle_exception<Bus: BusInterface>(
        &mut self,
        interrupt_level: Option<u8>,
        vector_number: u32,
        bus: &mut Bus,
    ) {
        let mut sp = self.registers.gpr[SP].wrapping_sub(4);
        self.write_longword(sp, self.registers.sr.into(), bus);

        sp = sp.wrapping_sub(4);
        self.write_longword(sp, self.registers.pc, bus);

        self.registers.gpr[SP] = sp;
        if let Some(interrupt_level) = interrupt_level {
            self.registers.sr.interrupt_mask = interrupt_level;
        }

        let vector_addr = self.registers.vbr.wrapping_add(vector_number << 2);
        self.registers.pc = self.read_longword(vector_addr, bus);
        self.registers.next_pc = self.registers.pc.wrapping_add(2);
        self.registers.next_op_in_delay_slot = false;

        // Interrupt handling takes 10 cycles, plus memory access time, plus time to flush the pipeline
        // Memory access time is already accounted for, so arbitrarily say it will take 3 cycles to flush
        bus.increment_cycle_counter(13);
    }

    fn update_internal_interrupt_level(&mut self) {
        self.sh7604.update_interrupt_level(&self.dmac, &self.watchdog_timer, &self.serial);
    }
}

#[cfg(test)]
mod fast_tests;
#[cfg(test)]
mod tests;
