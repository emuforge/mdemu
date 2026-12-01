//! Sanyo LC8951 CD-ROM decoder & error correction chip, which Sega CD documentation refers to as
//! the CDC

use crate::mega_cd::ScdCpu;
use crate::mega_cd::disc::SECTOR;
use crate::mega_cd::memory;
use crate::mega_cd::rf5c164::Rf5c164;
use crate::mega_cd::wordram::{WordRam, WordRamMode};
use md_bits::{GetBit, U16Ext};

// The register address is supposedly 4 bits, but internally it's actually 5 bits
// Values $10-$1F are effectively unused
pub const REGISTER_ADDRESS_MASK: u8 = 0x1F;

const BUFFER_RAM_LEN: usize = 16 * 1024;
const BUFFER_RAM_ADDRESS_MASK: u16 = (1 << 14) - 1;

const DATA_TRACK_HEADER_LEN: u16 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeviceDestination {
    None(u8),
    MainCpuRegister,
    SubCpuRegister,
    PrgRam,
    WordRam,
    Pcm,
}

impl DeviceDestination {
    pub fn to_bits(self) -> u8 {
        match self {
            Self::None(bits) => bits,
            Self::MainCpuRegister => 0b010,
            Self::SubCpuRegister => 0b011,
            Self::Pcm => 0b100,
            Self::PrgRam => 0b101,
            Self::WordRam => 0b111,
        }
    }

    pub fn from_bits(bits: u8) -> Self {
        match bits & 0x07 {
            0b010 => Self::MainCpuRegister,
            0b011 => Self::SubCpuRegister,
            0b100 => Self::Pcm,
            0b101 => Self::PrgRam,
            0b111 => Self::WordRam,
            bits @ (0b000 | 0b001 | 0b110) => {
                // Prohibited patterns; unset destination
                Self::None(bits)
            }
            _ => unreachable!("value & 0x07 is always <= 0x07"),
        }
    }

    fn is_dma(self) -> bool {
        matches!(self, Self::Pcm | Self::PrgRam | Self::WordRam)
    }

    fn is_host_data(self) -> bool {
        matches!(self, Self::MainCpuRegister | Self::SubCpuRegister)
    }
}

impl forge_state::Stateful for DeviceDestination {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        let mut bits = self.to_bits();
        bits.state(io);
        if io.loading() {
            *self = Self::from_bits(bits);
        }
    }
}

impl Default for DeviceDestination {
    fn default() -> Self {
        Self::None(0b000)
    }
}

pub struct RchipDmaArgs<'a> {
    pub word_ram: &'a mut WordRam,
    pub prg_ram: &'a mut [u16; memory::PRG_RAM_LEN_WORDS],
    pub prg_ram_accessible: bool,
    pub pcm: &'a mut Rf5c164,
}

// The LC8951, which the documentation describes as a "Real-Time Error Correction and Host Interface
// Processor".
//
// Sega CD documentation refers to this chip as the CDC.
#[derive(Debug, Clone)]
pub struct Rchip {
    buffer_ram: Box<[u8; BUFFER_RAM_LEN]>,
    device_destination: DeviceDestination,
    host_data_buffer: Option<u16>,
    register_address: u8,
    dma_address: u32,
    decoder_enabled: bool,
    decoder_writes_enabled: bool,
    decoded_first_written_block: bool,
    decoded_last_75hz_cycle: bool,
    cycles_44100hz_since_decode: u32,
    data_out_enabled: bool,
    data_transfer_in_progress: bool,
    end_of_data_transfer: bool,
    subheader_data_enabled: bool,
    header_data: [u8; 4],
    subheader_data: [u8; 4],
    write_address: u16,
    block_pointer: u16,
    data_byte_counter: u16,
    data_address_counter: u16,
    transfer_end_interrupt_enabled: bool,
    transfer_end_interrupt_pending: bool,
    decoder_interrupt_enabled: bool,
    decoder_interrupt_pending: bool,
    // There needs to be a separate flag specifically for sub CPU INT5 because some games will fail
    // to boot if the sub CPU acknowledging a level 5 interrupt does not clear INT5; these include
    // Snatcher, Batman Returns, and Robo Aleste
    scd_interrupt_flag: bool,
}

forge_state::state_struct!(Rchip {
    buffer_ram,
    device_destination,
    host_data_buffer,
    register_address,
    dma_address,
    decoder_enabled,
    decoder_writes_enabled,
    decoded_first_written_block,
    decoded_last_75hz_cycle,
    cycles_44100hz_since_decode,
    data_out_enabled,
    data_transfer_in_progress,
    end_of_data_transfer,
    subheader_data_enabled,
    header_data,
    subheader_data,
    write_address,
    block_pointer,
    data_byte_counter,
    data_address_counter,
    transfer_end_interrupt_enabled,
    transfer_end_interrupt_pending,
    decoder_interrupt_enabled,
    decoder_interrupt_pending,
    scd_interrupt_flag
});

impl Rchip {
    pub(super) fn new() -> Self {
        Self {
            buffer_ram: crate::boxed(),
            device_destination: DeviceDestination::default(),
            host_data_buffer: None,
            register_address: 0,
            dma_address: 0,
            decoder_enabled: false,
            decoder_writes_enabled: false,
            decoded_first_written_block: false,
            decoded_last_75hz_cycle: false,
            cycles_44100hz_since_decode: 0,
            data_out_enabled: false,
            data_transfer_in_progress: false,
            end_of_data_transfer: true,
            subheader_data_enabled: false,
            header_data: [0; 4],
            subheader_data: [0; 4],
            write_address: 0,
            block_pointer: 0,
            data_byte_counter: 0,
            data_address_counter: 0,
            transfer_end_interrupt_enabled: true,
            transfer_end_interrupt_pending: false,
            decoder_interrupt_enabled: true,
            decoder_interrupt_pending: false,
            scd_interrupt_flag: false,
        }
    }

    /// Whether a savestate gave it only values that it can have.
    pub fn is_sane(&self) -> bool {
        let in_buffer = |address: u16| address <= BUFFER_RAM_ADDRESS_MASK;
        self.register_address <= REGISTER_ADDRESS_MASK
            && self.dma_address < 1 << 20
            && self.cycles_44100hz_since_decode < 1 << 20
            && in_buffer(self.write_address)
            && in_buffer(self.block_pointer)
            && in_buffer(self.data_address_counter)
    }

    pub fn device_destination(&self) -> DeviceDestination {
        self.device_destination
    }

    pub fn set_device_destination(&mut self, device_destination: DeviceDestination) {
        // Abort any in-progress data transfer and reset DMA controller
        self.dma_address = 0;

        // Writing device destination always clears EDT
        self.end_of_data_transfer = false;

        self.device_destination = device_destination;
    }

    pub fn read_host_data(&mut self, cpu: ScdCpu) -> u16 {
        if !self.data_transfer_in_progress
            || (cpu == ScdCpu::Main
                && self.device_destination != DeviceDestination::MainCpuRegister)
            || (cpu == ScdCpu::Sub && self.device_destination != DeviceDestination::SubCpuRegister)
        {
            // Invalid host data read; return whatever is currently in the buffer but don't refill it
            return self.host_data_buffer.unwrap_or(0);
        }

        let Some(host_data) = self.host_data_buffer.take() else {
            return 0x0000;
        };

        if self.end_of_data_transfer {
            self.data_transfer_in_progress = false;
        } else {
            self.populate_host_data_buffer();
        }

        host_data
    }

    pub fn write_host_data(&mut self, cpu: ScdCpu) {
        // Writing to the host data register effectively skips the word
        if !self.data_transfer_in_progress
            || (cpu == ScdCpu::Main
                && self.device_destination != DeviceDestination::MainCpuRegister)
            || (cpu == ScdCpu::Sub && self.device_destination != DeviceDestination::SubCpuRegister)
        {
            return;
        }

        if self.end_of_data_transfer {
            self.data_transfer_in_progress = false;
        } else {
            self.populate_host_data_buffer();
        }
    }

    fn populate_host_data_buffer(&mut self) {
        let msb_addr = self.data_address_counter;
        let lsb_addr = (self.data_address_counter + 1) & BUFFER_RAM_ADDRESS_MASK;
        let host_data = u16::from_be_bytes([
            self.buffer_ram[msb_addr as usize],
            self.buffer_ram[lsb_addr as usize],
        ]);
        self.host_data_buffer = Some(host_data);
        self.data_address_counter = (self.data_address_counter + 2) & BUFFER_RAM_ADDRESS_MASK;

        let (new_byte_counter, overflowed) = self.data_byte_counter.overflowing_sub(2);
        self.data_byte_counter = new_byte_counter;
        if overflowed {
            self.end_dma_transfer();
        }
    }

    fn end_dma_transfer(&mut self) {
        self.end_of_data_transfer = true;
        self.set_transfer_end_interrupt_flag();
    }

    pub fn register_address(&self) -> u8 {
        self.register_address
    }

    pub fn set_register_address(&mut self, register_address: u8) {
        self.register_address = register_address;
    }

    pub fn read_register(&mut self) -> u8 {
        let value = match self.register_address {
            0 => {
                // COMIN (Command Input)

                // Not used by Sega CD; return a dummy value
                0xFF
            }
            1 => {
                // IFSTAT (Host Interface Status)
                // Hardcode CMDI, STBSY, STEN, and bit 4 (unused) to 1

                // TODO do DTBSY and DTEN need to be different values?
                0x95 | (u8::from(!self.transfer_end_interrupt_pending) << 6)
                    | (u8::from(!self.decoder_interrupt_pending) << 5)
                    | (u8::from(!self.data_transfer_in_progress) << 3)
                    | (u8::from(!self.data_transfer_in_progress) << 1)
            }
            2 => {
                // DBCL (Data Byte Counter, Low Byte)
                self.data_byte_counter as u8
            }
            3 => {
                // DBCH (Data Byte Counter, High Byte)

                // DBC is only a 12-bit counter; the high 4 bytes of DBCH always read as DTEI
                let dtei = u8::from(self.transfer_end_interrupt_pending);
                let dbc_high_bits = ((self.data_byte_counter >> 8) & 0x0F) as u8;
                (dtei << 7) | (dtei << 6) | (dtei << 5) | (dtei << 4) | dbc_high_bits
            }
            4..=7 => {
                // HEAD0-3 (Header/Subheader Data)

                let idx = self.register_address - 4;

                if self.subheader_data_enabled {
                    self.subheader_data[idx as usize]
                } else {
                    self.header_data[idx as usize]
                }
            }
            8 => {
                // PTL (Block Pointer, Low Byte)

                self.block_pointer.lsb()
            }
            9 => {
                // PTH (Block Pointer, High Byte)

                self.block_pointer.msb()
            }
            10 => {
                // WAL (Write Address, Low Byte)
                self.write_address.lsb()
            }
            11 => {
                // WAH (Write Address, High Byte)
                self.write_address.msb()
            }
            12 => {
                // STAT0 (Status 0)

                // Hardcode CRCOK to 1 and all other bits (various error conditions) to 0
                0x80
            }
            13 => {
                // STAT1 (Status 1)

                // Error flags for header/subheader data registers; hardcode all to 0
                0x00
            }
            14 => {
                // STAT2 (Status 2)

                // TODO figure out what to put here
                0x00
            }
            15 => {
                // STAT3 (Status 3)

                // In actual hardware VALST remains low for a short amount of time after the
                // decoder interrupt is generated, but the BIOS shouldn't read STAT3 multiple
                // times per interrupt
                let value = u8::from(!self.decoder_interrupt_pending) << 7;

                // Reading STAT3 clears the decoder interrupt
                self.decoder_interrupt_pending = false;

                // Hardcode WLONG and CBLK to 0; bits 4-0 are unused
                value
            }
            // Invalid addresses
            _ => 0xFF,
        };

        self.increment_register_address();

        value
    }

    pub fn write_register(&mut self, value: u8) {
        match self.register_address {
            0 => {
                // SBOUT (Status Byte Output)

                // Not used by Sega CD; do nothing
            }
            1 => {
                // IFCTRL (Host Interface Control)

                self.write_ifctrl(value);
            }
            2 => {
                // DBCL (Data Byte Counter, Low Byte)

                self.data_byte_counter.set_lsb(value);
            }
            3 => {
                // DBCH (Data Byte Counter, High Byte)

                // DBC is only a 12-bit counter; mask out the highest 4 bits
                self.data_byte_counter.set_msb(value & 0x0F);
            }
            4 => {
                // DACL (Data Address Counter, Low Byte)

                self.data_address_counter.set_lsb(value);
            }
            5 => {
                // DACH (Data Address Counter, High Byte)

                self.data_address_counter.set_msb(value);
                self.data_address_counter &= BUFFER_RAM_ADDRESS_MASK;
            }
            6 => {
                // DTTRG (Data Transfer Trigger)

                // Writing any value to this register initiates a data transfer if DOUTEN=1
                self.data_transfer_in_progress = self.data_out_enabled;
                self.end_of_data_transfer = !self.data_transfer_in_progress;
                if self.data_transfer_in_progress && self.device_destination.is_host_data() {
                    self.populate_host_data_buffer();
                }
            }
            7 => {
                // DTACK (Data Transfer End Acknowledge)

                // Writing any value to this register clears the DTEI interrupt
                self.transfer_end_interrupt_pending = false;
            }
            8 => {
                // WAL (Write Address, Low Byte)

                self.write_address.set_lsb(value);
            }
            9 => {
                // WAH (Write Address, High Byte)

                self.write_address.set_msb(value);
                self.write_address &= BUFFER_RAM_ADDRESS_MASK;
            }
            10 => {
                // CTRL0 (Control 0)
                // Intentionally ignore all bits except DECEN and WRRQ; the other bits are related
                // to error detection and correction settings

                self.write_ctrl0(value);
            }
            11 => {
                // CTRL1 (Control 1)

                self.write_ctrl1(value);
            }
            12 => {
                // PTL (Block Pointer, Low Byte)

                self.block_pointer.set_lsb(value);
            }
            13 => {
                // PTH (Block Pointer, High Byte)

                self.block_pointer.set_msb(value);
                self.block_pointer &= BUFFER_RAM_ADDRESS_MASK;
            }
            15 => {
                // RESET
                self.reset();
            }
            // Unused, do nothing
            _ => {}
        }

        self.increment_register_address();
    }

    fn write_ifctrl(&mut self, value: u8) {
        // Intentionally ignoring CMDIEN, CMDBK, DTWAI, STWAI, SOUTEN bits

        let prev_dtei_enabled = self.transfer_end_interrupt_enabled;
        let prev_deci_enabled = self.decoder_interrupt_enabled;

        self.transfer_end_interrupt_enabled = value.bit(6);
        self.decoder_interrupt_enabled = value.bit(5);

        if (!prev_dtei_enabled
            && self.transfer_end_interrupt_enabled
            && self.transfer_end_interrupt_pending)
            || (!prev_deci_enabled
                && self.decoder_interrupt_enabled
                && self.decoder_interrupt_pending)
        {
            self.scd_interrupt_flag = true;
        }

        self.data_out_enabled = value.bit(1);
        if !self.data_out_enabled {
            // Abort any in-progress data transfer
            self.data_transfer_in_progress = false;
            self.end_of_data_transfer = true;
        }
    }

    fn write_ctrl0(&mut self, value: u8) {
        self.decoder_enabled = value.bit(7);
        self.decoder_writes_enabled = value.bit(2);

        // Disabling the decoder also disables any pending interrupt
        if !self.decoder_enabled {
            self.decoder_interrupt_pending = false;
        }

        if !self.decoder_enabled || !self.decoder_writes_enabled {
            self.decoded_first_written_block = false;
        }
    }

    fn write_ctrl1(&mut self, value: u8) {
        self.subheader_data_enabled = value.bit(0);
    }

    fn increment_register_address(&mut self) {
        // Register address automatically increments on each access when it is not 0
        if self.register_address != 0 {
            self.register_address = (self.register_address + 1) & REGISTER_ADDRESS_MASK;
        }
    }

    pub fn dma_address(&self) -> u32 {
        self.dma_address
    }

    pub fn set_dma_address(&mut self, dma_address: u32) {
        self.dma_address = dma_address;
    }

    pub fn data_ready(&self) -> bool {
        self.data_transfer_in_progress
    }

    pub fn end_of_data_transfer(&self) -> bool {
        self.end_of_data_transfer
    }

    pub fn interrupt_pending(&self) -> bool {
        self.scd_interrupt_flag
    }

    pub(super) fn decode_block(&mut self, sector_buffer: &[u8; SECTOR]) {
        if !self.decoder_enabled {
            return;
        }

        self.decoded_last_75hz_cycle = true;

        // Header data and subheader data are always read from bytes 12-15 and 16-19 respectively
        self.header_data.copy_from_slice(&sector_buffer[12..16]);
        self.subheader_data.copy_from_slice(&sector_buffer[16..20]);

        self.set_decoder_interrupt_flag();

        if self.decoder_writes_enabled {
            for &byte in sector_buffer {
                self.buffer_ram[self.write_address as usize] = byte;
                self.write_address = (self.write_address + 1) & BUFFER_RAM_ADDRESS_MASK;
            }

            if self.decoded_first_written_block {
                self.block_pointer = (self.block_pointer + SECTOR as u16) & BUFFER_RAM_ADDRESS_MASK;
            } else {
                // Decoded blocks start at the header, skipping the 12-byte sync
                self.block_pointer =
                    (self.block_pointer + DATA_TRACK_HEADER_LEN) & BUFFER_RAM_ADDRESS_MASK;

                self.decoded_first_written_block = true;
            }
        }
    }

    fn set_decoder_interrupt_flag(&mut self) {
        // Decoder interrupt always triggers INT5, even if not acknowledged in CDC
        self.decoder_interrupt_pending = true;
        if self.decoder_interrupt_enabled
            && (!self.transfer_end_interrupt_enabled || !self.transfer_end_interrupt_pending)
        {
            self.scd_interrupt_flag = true;
        }
    }

    fn set_transfer_end_interrupt_flag(&mut self) {
        // Transfer end interrupt only triggers INT5 if the previous interrupt was acknowledged in CDC
        if self.transfer_end_interrupt_enabled
            && !self.transfer_end_interrupt_pending
            && (!self.decoder_interrupt_enabled || !self.decoder_interrupt_pending)
        {
            self.scd_interrupt_flag = true;
        }
        self.transfer_end_interrupt_pending = true;
    }

    pub fn clock_44100hz(&mut self, dma_args: RchipDmaArgs<'_>) {
        if self.can_dma() {
            self.progress_dma(dma_args);
        }

        // Based on mcd-verificator, DECI automatically clears about 40% of the way through a 75Hz frame
        self.cycles_44100hz_since_decode += 1;
        if self.cycles_44100hz_since_decode == 44100 / 75 * 4 / 10 {
            self.decoder_interrupt_pending = false;
        }
    }

    /// Whether it has DMA to do.
    pub fn can_dma(&self) -> bool {
        self.data_transfer_in_progress && self.device_destination.is_dma()
    }

    /// Whether its DMA writes to the sub CPU's memory, or does as soon as it can.
    pub fn can_write_prg_ram(&self) -> bool {
        self.data_transfer_in_progress && self.device_destination == DeviceDestination::PrgRam
    }

    pub fn clock_75hz(&mut self) {
        if !self.decoded_last_75hz_cycle && self.decoder_enabled {
            // The decoder interrupt triggers every 75Hz cycle if enabled, even if no new sector
            // was received from the CDD. In actual hardware I think it repeatedly decodes the
            // last received block
            self.set_decoder_interrupt_flag();
        }
        self.decoded_last_75hz_cycle = false;
        self.cycles_44100hz_since_decode = 0;
    }

    fn progress_dma(
        &mut self,
        RchipDmaArgs { word_ram, prg_ram, prg_ram_accessible, pcm }: RchipDmaArgs<'_>,
    ) {
        if self.device_destination == DeviceDestination::PrgRam && !prg_ram_accessible {
            return;
        }

        if self.device_destination == DeviceDestination::WordRam && word_ram.is_sub_access_blocked()
        {
            return;
        }

        let dma_address_mask = match self.device_destination {
            // All 19 bits of DMA address are used for PRG RAM
            DeviceDestination::PrgRam => (1 << 19) - 1,
            // DMA address is 18 bits in 2M mode (256KB), 17 bits in 1M mode (128KB)
            DeviceDestination::WordRam => match word_ram.mode() {
                WordRamMode::TwoM => (1 << 18) - 1,
                WordRamMode::OneM => (1 << 17) - 1,
            },
            // PCM address is 13 bits in the register, but it's effectively a 12-bit address
            DeviceDestination::Pcm => (1 << 12) - 1,
            _ => return,
        };

        match self.device_destination {
            DeviceDestination::PrgRam | DeviceDestination::WordRam => {
                let mut dma_address = self.dma_address & dma_address_mask;

                // Transfers to PRG RAM and word RAM are word-size; transfer 2 bytes at a time
                // 64 is arbitrary and makes the transfer finish quickly
                for _ in 0..64 {
                    if self.data_byte_counter == 0 {
                        // DMA length is odd; skip the last byte because transfers are word-size

                        self.data_byte_counter = 0xFFFF;
                        self.data_transfer_in_progress = false;
                        self.end_dma_transfer();

                        break;
                    }

                    let msb = self.buffer_ram[self.data_address_counter as usize];
                    let lsb = self.buffer_ram
                        [((self.data_address_counter + 1) & BUFFER_RAM_ADDRESS_MASK) as usize];

                    match self.device_destination {
                        DeviceDestination::PrgRam => {
                            prg_ram[(dma_address >> 1) as usize] = u16::from_be_bytes([msb, lsb]);
                        }
                        DeviceDestination::WordRam => {
                            word_ram.dma_write(dma_address, msb);
                            word_ram.dma_write((dma_address + 1) & dma_address_mask, lsb);
                        }
                        _ => unreachable!("nested matches"),
                    }

                    self.data_address_counter =
                        (self.data_address_counter + 2) & BUFFER_RAM_ADDRESS_MASK;
                    dma_address = (dma_address + 2) & dma_address_mask;

                    let (new_byte_counter, overflowed) = self.data_byte_counter.overflowing_sub(2);
                    self.data_byte_counter = new_byte_counter;
                    if overflowed {
                        self.data_transfer_in_progress = false;
                        self.end_dma_transfer();

                        break;
                    }
                }

                self.dma_address = dma_address;
            }
            DeviceDestination::Pcm => {
                // PCM DMA confusingly shifts the effective address bits down by 1, treating the register
                // as A11-A2 instead of A12-A3
                let mut dma_address = (self.dma_address >> 1) & dma_address_mask;

                // Transfers to PCM RAM are byte-size
                // 128 is arbitrary and makes the transfer finish quickly
                for _ in 0..128 {
                    let byte = self.buffer_ram[self.data_address_counter as usize];
                    pcm.dma_write(dma_address, byte);

                    self.data_address_counter =
                        (self.data_address_counter + 1) & BUFFER_RAM_ADDRESS_MASK;
                    dma_address = (dma_address + 1) & dma_address_mask;

                    let (new_byte_counter, overflowed) = self.data_byte_counter.overflowing_sub(1);
                    self.data_byte_counter = new_byte_counter;
                    if overflowed {
                        self.data_transfer_in_progress = false;
                        self.end_dma_transfer();

                        break;
                    }
                }

                self.dma_address = dma_address << 1;
            }
            _ => unreachable!("device destination was checked earlier in the method"),
        }
    }

    pub fn reset(&mut self) {
        // Clear all values from IFCTRL, CTRL0, and CTRL1, as well as interrupt flags
        self.write_ifctrl(0x00);
        self.write_ctrl0(0x00);
        self.write_ctrl1(0x00);
        self.transfer_end_interrupt_pending = false;
        self.decoder_interrupt_pending = false;
    }

    pub fn acknowledge_interrupt(&mut self) {
        self.scd_interrupt_flag = false;
    }
}
