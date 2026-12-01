//! SH-2 DMA controller (DMAC)
//!
//! Has 2 DMA channels that can transfer data between memory regions in parallel to CPU execution

use crate::Sh2;
use crate::bus::BusInterface;
use md_bits::GetBit;
use std::array;

const EXTERNAL_ADDRESS_MASK: u32 = super::EXTERNAL_ADDRESS_MASK;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmaAddressMode {
    #[default]
    Fixed = 0,
    AutoIncrement = 1,
    AutoDecrement = 2,
    Invalid = 3,
}

forge_state::state_enum!(DmaAddressMode { Fixed, AutoIncrement, AutoDecrement, Invalid });

impl DmaAddressMode {
    fn from_value(value: u32) -> Self {
        match value & 3 {
            0 => Self::Fixed,
            1 => Self::AutoIncrement,
            2 => Self::AutoDecrement,
            3 => Self::Invalid,
            _ => unreachable!(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmaTransferUnit {
    #[default]
    Byte = 0,
    Word = 1,
    Longword = 2,
    SixteenByte = 3,
}

forge_state::state_enum!(DmaTransferUnit { Byte, Word, Longword, SixteenByte });

impl DmaTransferUnit {
    fn from_value(value: u32) -> Self {
        match value & 3 {
            0 => Self::Byte,
            1 => Self::Word,
            2 => Self::Longword,
            3 => Self::SixteenByte,
            _ => unreachable!(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmaAckMode {
    #[default]
    Read = 0,
    Write = 1,
}

forge_state::state_enum!(DmaAckMode { Read, Write });

impl DmaAckMode {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::Write } else { Self::Read }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DreqDetectionMode {
    #[default]
    Level = 0,
    Edge = 1,
}

forge_state::state_enum!(DreqDetectionMode { Level, Edge });

impl DreqDetectionMode {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::Edge } else { Self::Level }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmaBusMode {
    #[default]
    CycleStealing = 0,
    Burst = 1,
}

forge_state::state_enum!(DmaBusMode { CycleStealing, Burst });

impl DmaBusMode {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::Burst } else { Self::CycleStealing }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmaTransferAddressMode {
    #[default]
    Dual = 0,
    Single = 1,
}

forge_state::state_enum!(DmaTransferAddressMode { Dual, Single });

impl DmaTransferAddressMode {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::Single } else { Self::Dual }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DmaChannelControl {
    pub source_address_mode: DmaAddressMode,
    pub destination_address_mode: DmaAddressMode,
    pub transfer_size: DmaTransferUnit,
    pub auto_request: bool,
    pub ack_mode: DmaAckMode,
    pub ack_level: bool,
    pub dreq_select: DreqDetectionMode,
    pub dreq_level: bool,
    pub bus_mode: DmaBusMode,
    pub transfer_address_mode: DmaTransferAddressMode,
    pub interrupt_enabled: bool,
    pub dma_complete: bool,
    pub dma_enabled: bool,
}

forge_state::state_struct!(DmaChannelControl {
    source_address_mode,
    destination_address_mode,
    transfer_size,
    auto_request,
    ack_mode,
    ack_level,
    dreq_select,
    dreq_level,
    bus_mode,
    transfer_address_mode,
    interrupt_enabled,
    dma_complete,
    dma_enabled
});

impl DmaChannelControl {
    fn to_register_value(&self) -> u32 {
        ((self.destination_address_mode as u32) << 14)
            | ((self.source_address_mode as u32) << 12)
            | ((self.transfer_size as u32) << 10)
            | (u32::from(self.auto_request) << 9)
            | ((self.ack_mode as u32) << 8)
            | (u32::from(self.ack_level) << 7)
            | ((self.dreq_select as u32) << 6)
            | (u32::from(self.dreq_level) << 5)
            | ((self.bus_mode as u32) << 4)
            | ((self.transfer_address_mode as u32) << 3)
            | (u32::from(self.interrupt_enabled) << 2)
            | (u32::from(self.dma_complete) << 1)
            | u32::from(self.dma_enabled)
    }

    fn write(&mut self, value: u32) {
        self.destination_address_mode = DmaAddressMode::from_value(value >> 14);
        self.source_address_mode = DmaAddressMode::from_value(value >> 12);
        self.transfer_size = DmaTransferUnit::from_value(value >> 10);
        self.auto_request = value.bit(9);
        self.ack_mode = DmaAckMode::from_bit(value.bit(8));
        self.ack_level = value.bit(7);
        self.dreq_select = DreqDetectionMode::from_bit(value.bit(6));
        self.dreq_level = value.bit(5);
        self.bus_mode = DmaBusMode::from_bit(value.bit(4));
        self.transfer_address_mode = DmaTransferAddressMode::from_bit(value.bit(3));
        self.interrupt_enabled = value.bit(2);
        // DMA complete flag can only be cleared by writes, not set
        self.dma_complete &= value.bit(1);
        self.dma_enabled = value.bit(0);
    }

    pub(crate) fn interrupt_pending(&self) -> bool {
        self.interrupt_enabled && self.dma_complete && self.dma_enabled
    }
}

#[derive(Debug, Clone)]
pub struct DmaChannel {
    pub source_address: u32,
    pub destination_address: u32,
    pub transfer_count: u32,
    pub control: DmaChannelControl,
    pub just_ran: bool,
}

forge_state::state_struct!(DmaChannel {
    source_address,
    destination_address,
    transfer_count,
    control,
    just_ran
});

impl DmaChannel {
    fn new() -> Self {
        Self {
            source_address: 0,
            destination_address: 0,
            transfer_count: 0,
            control: DmaChannelControl::default(),
            just_ran: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmaPriorityMode {
    #[default]
    Fixed = 0,
    RoundRobin = 1,
}

forge_state::state_enum!(DmaPriorityMode { Fixed, RoundRobin });

impl DmaPriorityMode {
    fn from_bit(bit: bool) -> Self {
        if bit { Self::RoundRobin } else { Self::Fixed }
    }
}

#[derive(Debug, Clone, Default)]
pub struct DmaOperation {
    pub priority: DmaPriorityMode,
    pub address_error: bool,
    pub dma_master_enabled: bool,
}

forge_state::state_struct!(DmaOperation { priority, address_error, dma_master_enabled });

impl DmaOperation {
    pub fn read(&self) -> u32 {
        // TODO Bit 1 (NMI flag) hardcoded to 0
        ((self.priority as u32) << 3)
            | (u32::from(self.address_error) << 2)
            | u32::from(self.dma_master_enabled)
    }

    pub fn write(&mut self, value: u32) {
        self.priority = DmaPriorityMode::from_bit(value.bit(3));
        self.address_error &= value.bit(2);
        self.dma_master_enabled = value.bit(0);
    }
}

#[derive(Debug, Clone)]
pub struct DmaController {
    pub channels: [DmaChannel; 2],
    pub operation: DmaOperation,
}

forge_state::state_struct!(DmaController { channels, operation });

impl DmaController {
    pub fn new() -> Self {
        Self { channels: array::from_fn(|_| DmaChannel::new()), operation: DmaOperation::default() }
    }

    pub fn read_register(&self, address: u32) -> u32 {
        match address {
            0xFFFFFF80 => self.channels[0].source_address,
            0xFFFFFF84 => self.channels[0].destination_address,
            0xFFFFFF88 => self.channels[0].transfer_count,
            0xFFFFFF8C => self.channels[0].control.to_register_value(),
            0xFFFFFF90 => self.channels[1].source_address,
            0xFFFFFF94 => self.channels[1].destination_address,
            0xFFFFFF98 => self.channels[1].transfer_count,
            0xFFFFFF9C => self.channels[1].control.to_register_value(),
            0xFFFFFFB0 => self.operation.read(),
            _ => 0,
        }
    }

    pub fn write_register(&mut self, address: u32, value: u32) {
        match address {
            0xFFFFFF80 => {
                self.channels[0].source_address = value;
            }
            0xFFFFFF84 => {
                self.channels[0].destination_address = value;
            }
            0xFFFFFF88 => {
                self.channels[0].transfer_count = value & 0xFFFFFF;
            }
            0xFFFFFF8C => {
                self.channels[0].control.write(value);
            }
            0xFFFFFF90 => {
                self.channels[1].source_address = value;
            }
            0xFFFFFF94 => {
                self.channels[1].destination_address = value;
            }
            0xFFFFFF98 => {
                self.channels[1].transfer_count = value & 0xFFFFFF;
            }
            0xFFFFFF9C => {
                self.channels[1].control.write(value);
            }
            0xFFFFFFB0 => {
                self.operation.write(value);
            }
            _ => {}
        }
    }

    /// Whether [`Self::channel_ready`] would find no channel and change nothing.
    pub fn is_idle<B: BusInterface>(&self, bus: &B) -> bool {
        if !self.operation.dma_master_enabled || self.operation.address_error {
            return true;
        }
        self.channels.iter().enumerate().all(|(idx, channel)| {
            let control = &channel.control;
            !control.dma_enabled
                || control.dma_complete
                || control.transfer_address_mode == DmaTransferAddressMode::Single
                || !(control.auto_request
                    || (idx == 0 && bus.dma_request_0())
                    || (idx == 1 && bus.dma_request_1())
                    || (control.bus_mode == DmaBusMode::CycleStealing && channel.just_ran))
        })
    }

    pub fn channel_ready<B: BusInterface>(&mut self, bus: &mut B) -> Option<usize> {
        if !self.operation.dma_master_enabled || self.operation.address_error {
            return None;
        }

        // TODO respect priority

        let mut idx_can_run: Option<usize> = None;

        for (idx, channel) in self.channels.iter_mut().enumerate() {
            if !channel.control.dma_enabled || channel.control.dma_complete {
                continue;
            }

            // Single address mode is not emulated, and such a channel does nothing. The base stops
            // there, and says that nothing seems to use it.
            if channel.control.transfer_address_mode == DmaTransferAddressMode::Single {
                continue;
            }

            let can_run = channel.control.auto_request
                || (idx == 0 && bus.dma_request_0())
                || (idx == 1 && bus.dma_request_1());

            if channel.control.bus_mode == DmaBusMode::CycleStealing && channel.just_ran {
                channel.just_ran = false;
                if can_run && idx_can_run.is_none() {
                    idx_can_run = Some(idx);
                }
                continue;
            }

            if can_run {
                channel.just_ran = true;
                return Some(idx);
            }
        }

        if let Some(idx) = idx_can_run {
            self.channels[idx].just_ran = true;
            return Some(idx);
        }

        None
    }
}

impl Sh2 {
    // TODO better timing? DMA memory accesses should only impact CPU speed if the CPU accesses memory simultaneously
    pub(super) fn try_tick_dma(&mut self, bus: &mut impl BusInterface) -> bool {
        let Some(channel) = self.dmac.channel_ready(bus) else { return false };

        match self.dmac.channels[channel].control.transfer_size {
            DmaTransferUnit::Byte => {
                let source_addr = self.dmac.channels[channel].source_address;
                let byte = bus.read_byte(source_addr & EXTERNAL_ADDRESS_MASK);

                apply_dma_source_address_mode(&mut self.dmac.channels[channel], 1);

                let dest_addr = self.dmac.channels[channel].destination_address;
                bus.write_byte(dest_addr & EXTERNAL_ADDRESS_MASK, byte);

                apply_dma_destination_address_mode(&mut self.dmac.channels[channel], 1);

                self.dmac.channels[channel].transfer_count =
                    self.dmac.channels[channel].transfer_count.wrapping_sub(1);
            }
            DmaTransferUnit::Word => {
                let source_addr = self.dmac.channels[channel].source_address;
                let word = bus.read_word(source_addr & EXTERNAL_ADDRESS_MASK);

                apply_dma_source_address_mode(&mut self.dmac.channels[channel], 2);

                let dest_addr = self.dmac.channels[channel].destination_address;
                bus.write_word(dest_addr & EXTERNAL_ADDRESS_MASK, word);

                apply_dma_destination_address_mode(&mut self.dmac.channels[channel], 2);

                self.dmac.channels[channel].transfer_count =
                    self.dmac.channels[channel].transfer_count.wrapping_sub(1);
            }
            DmaTransferUnit::Longword => {
                let source_addr = self.dmac.channels[channel].source_address;
                let longword = bus.read_longword(source_addr & EXTERNAL_ADDRESS_MASK);

                apply_dma_source_address_mode(&mut self.dmac.channels[channel], 4);

                let dest_addr = self.dmac.channels[channel].destination_address;
                bus.write_longword(dest_addr & EXTERNAL_ADDRESS_MASK, longword);

                apply_dma_destination_address_mode(&mut self.dmac.channels[channel], 4);

                self.dmac.channels[channel].transfer_count =
                    self.dmac.channels[channel].transfer_count.wrapping_sub(1);
            }
            DmaTransferUnit::SixteenByte => {
                // TODO timing will be wrong when DMAing from 32X SDRAM
                for _ in 0..4 {
                    let source_addr = self.dmac.channels[channel].source_address;
                    let longword = bus.read_longword(source_addr & EXTERNAL_ADDRESS_MASK);

                    // Source address mode is ignored for 16-byte transfers
                    self.dmac.channels[channel].source_address =
                        self.dmac.channels[channel].source_address.wrapping_add(4);

                    let dest_addr = self.dmac.channels[channel].destination_address;
                    bus.write_longword(dest_addr & EXTERNAL_ADDRESS_MASK, longword);

                    apply_dma_destination_address_mode(&mut self.dmac.channels[channel], 4);

                    self.dmac.channels[channel].transfer_count =
                        self.dmac.channels[channel].transfer_count.wrapping_sub(1);
                    if self.dmac.channels[channel].transfer_count == 0 {
                        break;
                    }
                }
            }
        }

        let transfer_complete = self.dmac.channels[channel].transfer_count == 0;
        self.dmac.channels[channel].control.dma_complete = transfer_complete;

        self.update_internal_interrupt_level();

        if channel == 1 {
            bus.acknowledge_dreq_1();
        }

        true
    }
}

fn apply_dma_source_address_mode(channel: &mut DmaChannel, size: u32) {
    match channel.control.source_address_mode {
        DmaAddressMode::AutoIncrement => {
            channel.source_address = channel.source_address.wrapping_add(size);
        }
        DmaAddressMode::AutoDecrement => {
            channel.source_address = channel.source_address.wrapping_sub(size);
        }
        DmaAddressMode::Fixed | DmaAddressMode::Invalid => {}
    }
}

fn apply_dma_destination_address_mode(channel: &mut DmaChannel, size: u32) {
    match channel.control.destination_address_mode {
        DmaAddressMode::AutoIncrement => {
            channel.destination_address = channel.destination_address.wrapping_add(size);
        }
        DmaAddressMode::AutoDecrement => {
            channel.destination_address = channel.destination_address.wrapping_sub(size);
        }
        DmaAddressMode::Fixed | DmaAddressMode::Invalid => {}
    }
}
