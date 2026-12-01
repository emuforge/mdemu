//! SH-2 internal I/O registers (accessed using A29-31 = 111)

use crate::bus::BusInterface;
use crate::dma::DmaController;
use crate::sci::SerialInterface;
use crate::wdt::WatchdogTimer;
use crate::{RESET_INTERRUPT_MASK, Sh2};
use md_bits::{GetBit, U16Ext};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatusRegister {
    // Interrupt levels <= this value are masked
    pub interrupt_mask: u8,
    // Used as a carry/test flag by many instructions
    pub t: bool,
    // Saturation flag used by multiply-accumulate instructions
    pub s: bool,
    // Flags used by division instructions
    pub q: bool,
    pub m: bool,
}

forge_state::state_struct!(StatusRegister { interrupt_mask, t, s, q, m });

impl Default for StatusRegister {
    fn default() -> Self {
        Self { t: false, s: false, interrupt_mask: RESET_INTERRUPT_MASK, q: false, m: false }
    }
}

impl From<u32> for StatusRegister {
    fn from(value: u32) -> Self {
        Self {
            interrupt_mask: ((value >> 4) & 0xF) as u8,
            t: value.bit(0),
            s: value.bit(1),
            q: value.bit(8),
            m: value.bit(9),
        }
    }
}

impl From<StatusRegister> for u32 {
    fn from(value: StatusRegister) -> Self {
        (u32::from(value.m) << 9)
            | (u32::from(value.q) << 8)
            | (u32::from(value.interrupt_mask) << 4)
            | (u32::from(value.s) << 1)
            | u32::from(value.t)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Sh2Registers {
    // General-purpose registers
    pub gpr: [u32; 16],
    // Status register
    pub sr: StatusRegister,
    // Global base register (used with GBR addressing modes)
    pub gbr: u32,
    // Vector base register (base of exception vector area)
    pub vbr: u32,
    // Multiply-accumulator
    pub macl: u32,
    pub mach: u32,
    // Procedure register (return address)
    pub pr: u32,
    // Program counter
    pub pc: u32,
    pub next_pc: u32,
    // Set when next_pc is changed by an instruction with a branch delay slot
    pub next_op_in_delay_slot: bool,
}

forge_state::state_struct!(Sh2Registers {
    gpr,
    sr,
    gbr,
    vbr,
    macl,
    mach,
    pr,
    pc,
    next_pc,
    next_op_in_delay_slot
});

impl Sh2Registers {
    pub fn mac(&self) -> i64 {
        (i64::from(self.mach) << 32) | i64::from(self.macl)
    }

    pub fn set_mac(&mut self, mac: i64) {
        self.macl = mac as u32;
        self.mach = ((mac as u64) >> 32) as u32;
    }
}

// User break functionality is not emulated, but After Burner Complete uses these R/W registers to
// store state in its audio processing code
#[derive(Debug, Clone, Default)]
pub struct BreakRegisters {
    pub break_address_a: u32,
    pub break_address_b: u32,
}

forge_state::state_struct!(BreakRegisters { break_address_a, break_address_b });

impl BreakRegisters {
    fn read_break_address_a_high(&self) -> u16 {
        (self.break_address_a >> 16) as u16
    }

    fn read_break_address_a_low(&self) -> u16 {
        self.break_address_a as u16
    }

    fn read_break_address_b_high(&self) -> u16 {
        (self.break_address_b >> 16) as u16
    }

    fn read_break_address_b_low(&self) -> u16 {
        self.break_address_b as u16
    }

    fn write_break_address_a(&mut self, value: u32) {
        self.break_address_a = value;
    }

    fn write_break_address_a_high(&mut self, value: u16) {
        self.break_address_a = (self.break_address_a & 0xFFFF) | (u32::from(value) << 16);
    }

    fn write_break_address_a_low(&mut self, value: u16) {
        self.break_address_a = (self.break_address_a & !0xFFFF) | u32::from(value);
    }

    fn write_break_address_b(&mut self, value: u32) {
        self.break_address_b = value;
    }

    fn write_break_address_b_high(&mut self, value: u16) {
        self.break_address_b = (self.break_address_b & 0xFFFF) | (u32::from(value) << 16);
    }

    fn write_break_address_b_low(&mut self, value: u16) {
        self.break_address_b = (self.break_address_b & !0xFFFF) | u32::from(value);
    }
}

#[derive(Debug, Clone, Default)]
pub struct InterruptRegisters {
    pub divu_priority: u8,
    pub dmac_priority: u8,
    pub dma0_vector: u8,
    pub dma1_vector: u8,
    pub wdt_priority: u8,
    pub wdt_vector: u8,
    pub bsc_vector: u8,
    pub sci_priority: u8,
    pub sci_rx_error_vector: u8,
    pub sci_rx_ok_vector: u8,
    pub sci_tx_empty_vector: u8,
    pub sci_transfer_end_vector: u8,
    pub frt_priority: u8,
}

forge_state::state_struct!(InterruptRegisters {
    divu_priority,
    dmac_priority,
    dma0_vector,
    dma1_vector,
    wdt_priority,
    wdt_vector,
    bsc_vector,
    sci_priority,
    sci_rx_error_vector,
    sci_rx_ok_vector,
    sci_tx_empty_vector,
    sci_transfer_end_vector,
    frt_priority
});

impl InterruptRegisters {
    // $FFFFFEE2: IPRA (Interrupt priority A)
    fn read_ipra(&self) -> u16 {
        (u16::from(self.divu_priority) << 12)
            | (u16::from(self.dmac_priority) << 8)
            | (u16::from(self.wdt_priority) << 4)
    }

    // $FFFFFEE2: IPRA (Interrupt priority A)
    fn write_ipra(&mut self, value: u16) {
        self.divu_priority = (value >> 12) as u8;
        self.dmac_priority = ((value >> 8) & 0xF) as u8;
        self.wdt_priority = ((value >> 4) & 0xF) as u8;
    }

    fn write_ipra_high(&mut self, value: u8) {
        self.divu_priority = value >> 4;
        self.dmac_priority = value & 0xF;
    }

    fn write_ipra_low(&mut self, value: u8) {
        self.wdt_priority = value >> 4;
    }

    // $FFFFFE60: IPRB (Interrupt priority B)
    fn read_iprb(&self) -> u16 {
        (u16::from(self.sci_priority) << 12) | (u16::from(self.frt_priority) << 8)
    }

    // $FFFFFE60: IPRB (Interrupt priority B)
    fn write_iprb(&mut self, value: u16) {
        self.sci_priority = (value >> 12) as u8;
        self.frt_priority = ((value >> 8) & 0xF) as u8;
    }

    fn write_iprb_high(&mut self, value: u8) {
        // IPRB low byte is not used; just shift the value
        self.write_iprb(u16::from(value) << 8);
    }

    // $FFFFFE62: VCRA (Vector number register A)
    fn read_vcra(&self) -> u16 {
        (u16::from(self.sci_rx_error_vector) << 8) | u16::from(self.sci_rx_ok_vector)
    }

    // $FFFFFE62: VCRA (Vector number register A)
    fn write_vcra(&mut self, value: u16) {
        self.sci_rx_error_vector = ((value >> 8) & 0x7F) as u8;
        self.sci_rx_ok_vector = (value & 0x7F) as u8;
    }

    fn write_vcra_high(&mut self, value: u8) {
        self.sci_rx_error_vector = value & 0x7F;
    }

    fn write_vcra_low(&mut self, value: u8) {
        self.sci_rx_ok_vector = value & 0x7F;
    }

    // $FFFFFE64: VCRB (Vector number register B)
    fn read_vcrb(&self) -> u16 {
        (u16::from(self.sci_tx_empty_vector) << 8) | u16::from(self.sci_transfer_end_vector)
    }

    // $FFFFFE64: VCRB (Vector number register B)
    fn write_vcrb(&mut self, value: u16) {
        self.sci_tx_empty_vector = ((value >> 8) & 0x7F) as u8;
        self.sci_transfer_end_vector = (value & 0x7F) as u8;
    }

    fn write_vcrb_high(&mut self, value: u8) {
        self.sci_tx_empty_vector = value & 0x7F;
    }

    fn write_vcrb_low(&mut self, value: u8) {
        self.sci_transfer_end_vector = value & 0x7F;
    }

    // $FFFFFEE4: VCRWDT (WDT interrupt vector number)
    fn read_vcrwdt(&self) -> u16 {
        (u16::from(self.wdt_vector) << 8) | u16::from(self.bsc_vector)
    }

    // $FFFFFEE4: VCRWDT (WDT interrupt vector number)
    fn write_vcrwdt(&mut self, value: u16) {
        self.wdt_vector = ((value >> 8) & 0x7F) as u8;
        self.bsc_vector = (value & 0x7F) as u8;
    }

    fn write_vcrwdt_high(&mut self, value: u8) {
        self.wdt_vector = value & 0x7F;
    }

    fn write_vcrwdt_low(&mut self, value: u8) {
        self.bsc_vector = value & 0x7F;
    }

    // $FFFFFFA0: VCRDMA0 (Interrupt vector number for DMA0)
    fn write_vcrdma0(&mut self, value: u32) {
        self.dma0_vector = value as u8;
    }

    // $FFFFFFA8: VCRDMA1 (Interrupt vector number for DMA1)
    fn write_vcrdma1(&mut self, value: u32) {
        self.dma1_vector = value as u8;
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InternalInterrupt {
    pub priority: u8,
    pub vector_number: u8,
}

forge_state::state_struct!(InternalInterrupt { priority, vector_number });

#[derive(Debug, Clone)]
pub struct Sh7604Registers {
    pub break_registers: BreakRegisters,
    pub interrupts: InterruptRegisters,
    pub internal_interrupt: InternalInterrupt,
}

forge_state::state_struct!(Sh7604Registers { break_registers, interrupts, internal_interrupt });

impl Sh7604Registers {
    pub fn new() -> Self {
        Self {
            break_registers: BreakRegisters::default(),
            interrupts: InterruptRegisters::default(),
            internal_interrupt: InternalInterrupt::default(),
        }
    }

    pub fn update_interrupt_level(
        &mut self,
        dma_controller: &DmaController,
        watchdog_timer: &WatchdogTimer,
        serial: &SerialInterface,
    ) {
        self.internal_interrupt = InternalInterrupt::default();

        // Nothing is an interrupt with a priority of 0
        let Self { interrupts, .. } = self;
        if interrupts.dmac_priority | interrupts.sci_priority | interrupts.wdt_priority == 0 {
            return;
        }

        if self.interrupts.dmac_priority != 0 {
            if dma_controller.channels[0].control.interrupt_pending() {
                self.internal_interrupt = InternalInterrupt {
                    priority: self.interrupts.dmac_priority,
                    vector_number: self.interrupts.dma0_vector,
                };
            } else if dma_controller.channels[1].control.interrupt_pending() {
                self.internal_interrupt = InternalInterrupt {
                    priority: self.interrupts.dmac_priority,
                    vector_number: self.interrupts.dma1_vector,
                };
            }
        }

        if serial.rx_interrupt_pending()
            && self.interrupts.sci_priority > self.internal_interrupt.priority
        {
            self.internal_interrupt = InternalInterrupt {
                priority: self.interrupts.sci_priority,
                vector_number: self.interrupts.sci_rx_ok_vector,
            };
        }

        if watchdog_timer.overflow_flag()
            && self.interrupts.wdt_priority > self.internal_interrupt.priority
        {
            self.internal_interrupt = InternalInterrupt {
                priority: self.interrupts.wdt_priority,
                vector_number: self.interrupts.wdt_vector,
            };
        }
    }
}

// Based on 32X Technical Bulletin #32
const BSC_CYCLES: u64 = 3;
const DMAC_CYCLES: u64 = 3;
const DIV_CYCLES: u64 = 3;
const UBC_CYCLES: u64 = 3;
const INTC_CYCLES: u64 = 4;
const MDC_CYCLES: u64 = 4;
const FRT_CYCLES: u64 = 11;
const WDT_CYCLES: u64 = 11;
const SCI_CYCLES: u64 = 11;

impl Sh2 {
    #[allow(clippy::match_same_arms)]
    pub(super) fn read_internal_register_byte(
        &self,
        address: u32,
        bus: &mut impl BusInterface,
    ) -> u8 {
        macro_rules! with_cycles {
            ($cycles:expr, $action:expr) => {{
                bus.increment_cycle_counter($cycles);
                $action
            }};
        }

        match address {
            0xFFFFFC17 => {
                // Cosmic Carnage constantly accesses this address - not sure what it's supposed to be
                0
            }
            0xFFFFFE00..=0xFFFFFE05 => with_cycles!(SCI_CYCLES, self.serial.read_register(address)),
            0xFFFFFE10..=0xFFFFFE19 => {
                with_cycles!(FRT_CYCLES, self.free_run_timer.read_register(address))
            }
            0xFFFFFE60 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_iprb().msb()),
            0xFFFFFE61 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_iprb().lsb()),
            0xFFFFFE62 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcra().msb()),
            0xFFFFFE63 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcra().lsb()),
            0xFFFFFE64 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcrb().msb()),
            0xFFFFFE65 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcrb().lsb()),
            0xFFFFFE80 => with_cycles!(WDT_CYCLES, self.watchdog_timer.read_control()),
            0xFFFFFE81 => with_cycles!(WDT_CYCLES, self.watchdog_timer.read_counter()),
            0xFFFFFE92 => with_cycles!(MDC_CYCLES, self.cache.read_control()),
            // Unmapped addresses; some games access them for unknown reasons
            0xFFFFFE93..=0xFFFFFE9F => 0,
            0xFFFFFEE2 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_ipra().msb()),
            0xFFFFFEE3 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_ipra().lsb()),
            0xFFFFFEE4 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcrwdt().msb()),
            0xFFFFFEE5 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcrwdt().lsb()),
            _ => 0,
        }
    }

    pub(super) fn read_internal_register_word(
        &self,
        address: u32,
        bus: &mut impl BusInterface,
    ) -> u16 {
        macro_rules! with_cycles {
            ($cycles:expr, $action:expr) => {{
                bus.increment_cycle_counter($cycles);
                $action
            }};
        }

        match address {
            0xFFFFFE60 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_iprb()),
            0xFFFFFE62 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcra()),
            0xFFFFFE64 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcrb()),
            0xFFFFFEE2 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_ipra()),
            0xFFFFFEE4 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.read_vcrwdt()),
            0xFFFFFF08 => with_cycles!(DIV_CYCLES, (self.divu.read_control() >> 16) as u16),
            0xFFFFFF0A => with_cycles!(DIV_CYCLES, self.divu.read_control() as u16),
            0xFFFFFF40 => {
                with_cycles!(UBC_CYCLES, self.sh7604.break_registers.read_break_address_a_high())
            }
            0xFFFFFF42 => {
                with_cycles!(UBC_CYCLES, self.sh7604.break_registers.read_break_address_a_low())
            }
            0xFFFFFF60 => {
                with_cycles!(UBC_CYCLES, self.sh7604.break_registers.read_break_address_b_high())
            }
            0xFFFFFF62 => {
                with_cycles!(UBC_CYCLES, self.sh7604.break_registers.read_break_address_b_low())
            }
            _ => 0,
        }
    }

    pub(super) fn read_internal_register_longword(
        &mut self,
        address: u32,
        bus: &mut impl BusInterface,
    ) -> u32 {
        macro_rules! with_cycles {
            ($cycles:expr, $action:expr) => {{
                bus.increment_cycle_counter($cycles);
                $action
            }};
        }

        match address {
            0xFFFFFF00..=0xFFFFFF1F => with_cycles!(DIV_CYCLES, self.divu.read_register(address)),
            // Break registers; break functionality is not implemented but some games use the registers as R/W storage
            0xFFFFFF40 => with_cycles!(UBC_CYCLES, self.sh7604.break_registers.break_address_a),
            0xFFFFFF60 => with_cycles!(UBC_CYCLES, self.sh7604.break_registers.break_address_b),
            0xFFFFFF80..=0xFFFFFF9F | 0xFFFFFFB0 => {
                with_cycles!(DMAC_CYCLES, self.dmac.read_register(address))
            }
            0xFFFFFFA0 => with_cycles!(DMAC_CYCLES, self.sh7604.interrupts.dma0_vector.into()),
            0xFFFFFFA8 => with_cycles!(DMAC_CYCLES, self.sh7604.interrupts.dma1_vector.into()),
            // Bus control register; not emulated, 32X games only ever write this value to it before reading
            0xFFFFFFE0 => with_cycles!(BSC_CYCLES, 0xA55A0001),
            _ => 0,
        }
    }

    #[allow(clippy::match_same_arms)]
    pub(super) fn write_internal_register_byte(
        &mut self,
        address: u32,
        value: u8,
        bus: &mut impl BusInterface,
    ) {
        macro_rules! with_cycles {
            ($cycles:expr, $action:expr) => {{
                bus.increment_cycle_counter($cycles);
                $action;
            }};
        }

        match address {
            // Cosmic Carnage constantly accesses this address - not sure what it's supposed to be
            0xFFFFFC17 => {}
            0xFFFFFE00..=0xFFFFFE05 => {
                with_cycles!(SCI_CYCLES, self.serial.write_register(address, value));
            }
            0xFFFFFE10..=0xFFFFFE19 => {
                with_cycles!(FRT_CYCLES, self.free_run_timer.write_register(address, value));
            }
            0xFFFFFE60 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_iprb_high(value));
            }
            // IPRB low byte; does not do anything
            0xFFFFFE61 => with_cycles!(INTC_CYCLES, {}),
            0xFFFFFE62 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcra_high(value));
            }
            0xFFFFFE63 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcra_low(value));
            }
            0xFFFFFE64 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcrb_high(value));
            }
            0xFFFFFE65 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcrb_low(value));
            }
            // DMA request/response selection control registers; unusual only if a non-zero value is written
            0xFFFFFE71 | 0xFFFFFE72 => {
                bus.increment_cycle_counter(DMAC_CYCLES);
            }
            0xFFFFFE91 => {
                // Standby control; not emulated
                with_cycles!(MDC_CYCLES, {});
            }
            0xFFFFFE92 => with_cycles!(MDC_CYCLES, self.cache.write_control(value)),
            // Unmapped addresses; some games access them for unknown reasons
            0xFFFFFE93..=0xFFFFFE9F => {}
            0xFFFFFEE2 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_ipra_high(value));
            }
            0xFFFFFEE3 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_ipra_low(value));
            }
            0xFFFFFEE4 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcrwdt_high(value));
            }
            0xFFFFFEE5 => {
                with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcrwdt_low(value));
            }
            _ => {}
        }

        self.update_internal_interrupt_level();
    }

    pub(super) fn write_internal_register_word(
        &mut self,
        address: u32,
        value: u16,
        bus: &mut impl BusInterface,
    ) {
        macro_rules! with_cycles {
            ($cycles:expr, $action:expr) => {{
                bus.increment_cycle_counter($cycles);
                $action;
            }};
        }

        match address {
            // Writing to this address sets SDRAM 16-bit CAS latency; ignore
            0xFFFF8446 => {}
            0xFFFFFE60 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_iprb(value)),
            0xFFFFFE62 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcra(value)),
            0xFFFFFE64 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcrb(value)),
            0xFFFFFE80 => with_cycles!(WDT_CYCLES, self.watchdog_timer.write_control(value)),
            0xFFFFFE92 => with_cycles!(MDC_CYCLES, self.cache.write_control(value as u8)),
            0xFFFFFEE2 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_ipra(value)),
            0xFFFFFEE4 => with_cycles!(INTC_CYCLES, self.sh7604.interrupts.write_vcrwdt(value)),
            // DIVU control register is writable 16-bit
            0xFFFFFF08 => with_cycles!(DIV_CYCLES, self.divu.write_register(address, value.into())),
            0xFFFFFF40 => with_cycles!(
                UBC_CYCLES,
                self.sh7604.break_registers.write_break_address_a_high(value)
            ),
            0xFFFFFF42 => with_cycles!(
                UBC_CYCLES,
                self.sh7604.break_registers.write_break_address_a_low(value)
            ),
            0xFFFFFF60 => with_cycles!(
                UBC_CYCLES,
                self.sh7604.break_registers.write_break_address_b_high(value)
            ),
            0xFFFFFF62 => with_cycles!(
                UBC_CYCLES,
                self.sh7604.break_registers.write_break_address_b_low(value)
            ),
            _ => {}
        }

        self.update_internal_interrupt_level();
    }

    #[allow(clippy::match_same_arms)]
    pub(super) fn write_internal_register_longword(
        &mut self,
        address: u32,
        value: u32,
        bus: &mut impl BusInterface,
    ) {
        macro_rules! with_cycles {
            ($cycles:expr, $action:expr) => {{
                bus.increment_cycle_counter($cycles);
                $action;
            }};
        }

        match address {
            0xFFFFFF00..=0xFFFFFF1F => {
                with_cycles!(DIV_CYCLES, self.divu.write_register(address, value));
            }
            0xFFFFFF40 => {
                with_cycles!(UBC_CYCLES, self.sh7604.break_registers.write_break_address_a(value));
            }
            // Break bus cycle register A; ignore
            0xFFFFFF48 => with_cycles!(UBC_CYCLES, {}),
            0xFFFFFF60 => {
                with_cycles!(UBC_CYCLES, self.sh7604.break_registers.write_break_address_b(value));
            }
            // Break bus cycle register B; ignore
            0xFFFFFF68 => with_cycles!(UBC_CYCLES, {}),
            0xFFFFFF80..=0xFFFFFF9F | 0xFFFFFFB0 => {
                with_cycles!(DMAC_CYCLES, self.dmac.write_register(address, value));
            }
            0xFFFFFFA0 => {
                with_cycles!(DMAC_CYCLES, self.sh7604.interrupts.write_vcrdma0(value));
            }
            0xFFFFFFA8 => {
                with_cycles!(DMAC_CYCLES, self.sh7604.interrupts.write_vcrdma1(value));
            }
            0xFFFFFFE0..=0xFFFFFFFF => {
                // Bus control; not emulated
                with_cycles!(BSC_CYCLES, {});
            }
            _ => {}
        }

        self.update_internal_interrupt_level();
    }
}
