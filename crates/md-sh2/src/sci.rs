//! SH7604 serial communication interface (SCI)
//!
//! No 32X games use this but some test cartridges do

use crate::bus::BusInterface;
use md_bits::GetBit;

#[derive(Debug, Clone)]
pub struct SerialInterface {
    tx_enabled: bool,
    rx_enabled: bool,
    tx_interrupt_enabled: bool,
    rx_interrupt_enabled: bool,
    transfer_data: u8,
    transfer_shift: u8,
    transfer_clocks: u64,
    receive_data: u8,
    tx_data_empty: bool,
    rx_data_full: bool,
    transfer_end: bool,
    clock_select: u8,
    bit_rate: u8,
}

forge_state::state_struct!(SerialInterface {
    tx_enabled,
    rx_enabled,
    tx_interrupt_enabled,
    rx_interrupt_enabled,
    transfer_data,
    transfer_shift,
    transfer_clocks,
    receive_data,
    tx_data_empty,
    rx_data_full,
    transfer_end,
    clock_select,
    bit_rate
});

impl SerialInterface {
    pub fn new() -> Self {
        Self {
            tx_enabled: false,
            rx_enabled: false,
            tx_interrupt_enabled: false,
            rx_interrupt_enabled: false,
            transfer_data: 0xFF,
            transfer_shift: 0xFF,
            transfer_clocks: 0,
            receive_data: 0x00,
            tx_data_empty: true,
            rx_data_full: false,
            transfer_end: true,
            clock_select: 0,
            bit_rate: 0,
        }
    }

    pub fn is_sane(&self) -> bool {
        self.clock_select < 4 && self.transfer_clocks <= estimate_tx_clocks(3, u8::MAX)
    }

    /// Whether [`Self::process`] does nothing, as nothing is sent, and no byte is waited for.
    #[inline]
    pub fn is_idle(&self) -> bool {
        (!self.rx_enabled || self.rx_data_full)
            && self.transfer_clocks == 0
            && (!self.tx_enabled || self.tx_data_empty)
    }

    pub fn process<B: BusInterface>(&mut self, sh2_clocks_elapsed: u64, bus: &mut B) {
        if self.rx_enabled
            && !self.rx_data_full
            && let Some(rx) = bus.serial_rx()
        {
            self.receive_data = rx;
            self.rx_data_full = true;
        }

        if self.transfer_clocks == 0 {
            if self.tx_enabled && !self.tx_data_empty {
                // TODO TX interrupt
                self.transfer_shift = self.transfer_data;
                self.transfer_clocks = estimate_tx_clocks(self.clock_select, self.bit_rate);
                self.tx_data_empty = true;
            } else {
                return;
            }
        }

        self.transfer_clocks = self.transfer_clocks.saturating_sub(sh2_clocks_elapsed);
        if self.transfer_clocks == 0 {
            bus.serial_tx(self.transfer_shift);
            if !self.tx_data_empty {
                // TODO TX interrupt
                self.transfer_shift = self.transfer_data;
                self.transfer_clocks = estimate_tx_clocks(self.clock_select, self.bit_rate);
                self.tx_data_empty = true;
            } else {
                // TODO transfer end interrupt
                self.transfer_end = true;
            }
        }
    }

    pub fn read_register(&self, address: u32) -> u8 {
        match address {
            0xFFFFFE00 => self.read_mode(),
            0xFFFFFE01 => self.bit_rate,
            0xFFFFFE02 => self.read_control(),
            0xFFFFFE03 => self.transfer_data,
            0xFFFFFE04 => self.read_status(),
            0xFFFFFE05 => self.read_rx(),
            _ => 0,
        }
    }

    pub fn write_register(&mut self, address: u32, value: u8) {
        match address {
            0xFFFFFE00 => self.write_mode(value),
            0xFFFFFE01 => self.write_bit_rate(value),
            0xFFFFFE02 => self.write_control(value),
            0xFFFFFE03 => self.write_tx(value),
            0xFFFFFE04 => self.write_status(value),
            // The RX data register (0xFFFFFE05) cannot be written
            _ => {}
        }
    }

    // $FFFFFE00: SMR (Serial mode)
    fn read_mode(&self) -> u8 {
        self.clock_select
    }

    // $FFFFFE00: SMR (Serial mode)
    fn write_mode(&mut self, value: u8) {
        self.clock_select = value & 3;
    }

    // $FFFFFE01: BRR (Bit rate)
    fn write_bit_rate(&mut self, value: u8) {
        self.bit_rate = value;
    }

    // $FFFFFE02: SCR (Serial control)
    fn read_control(&self) -> u8 {
        (u8::from(self.tx_interrupt_enabled) << 7)
            | (u8::from(self.rx_interrupt_enabled) << 6)
            | (u8::from(self.tx_enabled) << 5)
            | (u8::from(self.rx_enabled) << 4)
    }

    // $FFFFFE02: SCR (Serial control)
    fn write_control(&mut self, value: u8) {
        self.tx_interrupt_enabled = value.bit(7);
        self.rx_interrupt_enabled = value.bit(6);
        self.tx_enabled = value.bit(5);
        self.rx_enabled = value.bit(4);
    }

    // $FFFFFE03: TDR (Transfer data register)
    fn write_tx(&mut self, value: u8) {
        self.transfer_data = value;
    }

    // $FFFFFE04: SSR (Serial status)
    fn read_status(&self) -> u8 {
        (u8::from(self.tx_data_empty) << 7)
            | (u8::from(self.rx_data_full) << 6)
            | (u8::from(self.transfer_end) << 2)
    }

    // $FFFFFE04: SSR (Serial status)
    fn write_status(&mut self, value: u8) {
        self.tx_data_empty &= value.bit(7);
        self.transfer_end &= value.bit(7);
        self.rx_data_full &= value.bit(6);
    }

    // $FFFFFE05: RDR (Receive data register)
    fn read_rx(&self) -> u8 {
        self.receive_data
    }

    pub fn rx_interrupt_pending(&self) -> bool {
        self.rx_interrupt_enabled && self.rx_data_full
    }
}

fn estimate_tx_clocks(clock_select: u8, bit_rate: u8) -> u64 {
    let clocks_per_bit = if clock_select == 0 {
        128 * (u64::from(bit_rate) + 1)
    } else {
        256 * (1 << (2 * clock_select - 1)) * (u64::from(bit_rate) + 1)
    };

    8 * clocks_per_bit
}

#[cfg(test)]
impl SerialInterface {
    pub fn damage(&mut self) {
        self.clock_select = 200;
    }
}
