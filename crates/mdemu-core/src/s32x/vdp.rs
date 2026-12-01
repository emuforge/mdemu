//! 32X VDP (Video Display Processor)

mod registers;

use crate::s32x::registers::SystemRegisters;
use crate::s32x::vdp::registers::{
    FrameBufferMode, Registers, SelectedFrameBuffer, VerticalResolution,
};
use crate::vdp::Vdp as GenesisVdp;
use crate::video::{Color, FrameSize, TimingMode};
use md_bits::{GetBit, U16Ext};
use std::cmp;
use std::collections::VecDeque;
use std::ops::Range;

const MCLK_CYCLES_PER_SCANLINE: u64 = crate::vdp::MCLK_CYCLES_PER_SCANLINE;

// 25 pixels after Genesis H40 HBlank start
const HBLANK_START_MCLK_CYCLES: u64 = 355 * 8;
const HBLANK_END_MCLK_CYCLES: u64 = HBLANK_START_MCLK_CYCLES - 320 * 8;

// Manual says VBlank begins 27 dots after HBlank begins on the last line, but 27 breaks some tests
// that depend on timing between H and V interrupts
const VBLANK_START_MCLK_CYCLES: u64 = HBLANK_START_MCLK_CYCLES + 22 * 8;

// VDP latches registers 76 dots after HBlank begins
const LATCH_REGISTERS_MCLK_CYCLES: u64 =
    (HBLANK_START_MCLK_CYCLES + 76 * 8) % MCLK_CYCLES_PER_SCANLINE;

const RENDER_LINE_MCLK_CYCLES: u64 = HBLANK_END_MCLK_CYCLES;

// DRAM refresh takes ~40 SH-2 cycles
const DRAM_REFRESH_MCLK_CYCLES: Range<u64> =
    HBLANK_START_MCLK_CYCLES..HBLANK_START_MCLK_CYCLES + 40 * 7 / 3;

const FRAME_BUFFER_LEN_WORDS: usize = 128 * 1024 / 2;
const CRAM_LEN_WORDS: usize = 512 / 2;

// 32X VDP only supports 320x224 and 320x240 frame sizes
const FRAME_WIDTH: u32 = 320;
const V28_FRAME_HEIGHT: u32 = 224;
const V30_FRAME_HEIGHT: u32 = 240;

// A frame of H32 with each dot five times as wide, and what of the 32X's is to its right, with up to
// two fields of 240 lines
const EXPANDED_WIDTH: u32 = 5 * 256 + H32_H_OFFSET;
const EXPANDED_FRAME_BUFFER_LEN: usize = (EXPANDED_WIDTH * 2 * V30_FRAME_HEIGHT) as usize;

// Offset between the left edge of the Genesis H32 frame and the 32X frame, in H1280px pixels
//
// Due to HSYNC/blanking/border timings being slightly different between H32 and H40 mode, and due
// to the 32X VDP always assuming H40 mode, the Genesis and 32X frames are slightly offset when the
// Genesis VDP is in H32 mode.
const H32_H_OFFSET: u32 = 13;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum WhichFrameBuffer {
    #[default]
    Genesis,
    ExpandedH32,
}

forge_state::state_enum!(WhichFrameBuffer { Genesis, ExpandedH32 });

#[derive(Debug, Clone)]
struct State {
    next_render_buffer: WhichFrameBuffer,
    fully_blank_frame: bool,
    scanline: u16,
    scanline_mclk: u64,
    scanlines_in_current_frame: u16,
    h_interrupt_this_line: bool,
    h_interrupt_counter: u16,
    h_interrupt_interval_written: bool,
    vblank_flag: bool,
    display_frame_buffer: SelectedFrameBuffer,
    auto_fill_mclk_remaining: u64,
    fb_write_timing_fifo: VecDeque<u64>,
    last_fb_write_cycles: u64,
    cycles_till_next_render: u64,
}

forge_state::state_struct!(State {
    next_render_buffer,
    fully_blank_frame,
    scanline,
    scanline_mclk,
    scanlines_in_current_frame,
    h_interrupt_this_line,
    h_interrupt_counter,
    h_interrupt_interval_written,
    vblank_flag,
    display_frame_buffer,
    auto_fill_mclk_remaining,
    fb_write_timing_fifo,
    last_fb_write_cycles,
    cycles_till_next_render
});

impl State {
    fn new() -> Self {
        Self {
            next_render_buffer: WhichFrameBuffer::Genesis,
            fully_blank_frame: true,
            scanline: 0,
            scanline_mclk: 0,
            scanlines_in_current_frame: u16::MAX,
            h_interrupt_this_line: true,
            h_interrupt_counter: 0,
            h_interrupt_interval_written: false,
            vblank_flag: false,
            display_frame_buffer: SelectedFrameBuffer::default(),
            auto_fill_mclk_remaining: 0,
            fb_write_timing_fifo: VecDeque::with_capacity(4),
            last_fb_write_cycles: 0,
            cycles_till_next_render: u64::MAX,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Vdp {
    frame_buffer_0: Box<[u16; FRAME_BUFFER_LEN_WORDS]>,
    frame_buffer_1: Box<[u16; FRAME_BUFFER_LEN_WORDS]>,
    rendered_frame: Box<[[u16; FRAME_WIDTH as usize]; V30_FRAME_HEIGHT as usize]>,
    // 1280x224 or 1280x240 (not including borders)
    // Needed for when a game enables H32 mode on the Genesis side (NFL Quarterback Club does this)
    expanded_frame_buffer: Box<[Color; EXPANDED_FRAME_BUFFER_LEN]>,
    cram: Box<[u16; CRAM_LEN_WORDS]>,
    registers: Registers,
    // Per documentation, the VDP latches registers for rendering once per line beginning shortly
    // after the start of HBlank
    latched: Registers,
    state: State,
    timing_mode: TimingMode,
    /// A part of a line in which nothing happens. It depends on no state, so it stays true.
    quiet: Range<u64>,
}

// The wide picture is drawn again with each frame
forge_state::state_struct!(Vdp { frame_buffer_0, frame_buffer_1, rendered_frame,  cram, registers, latched, state } skip { timing_mode, expanded_frame_buffer, quiet });

/// The part of a line around this time in which nothing happens. An event is at its end.
fn quiet_part(scanline_mclk: u64) -> Range<u64> {
    const EVENTS: [u64; 5] = [
        LATCH_REGISTERS_MCLK_CYCLES,
        RENDER_LINE_MCLK_CYCLES,
        HBLANK_START_MCLK_CYCLES,
        VBLANK_START_MCLK_CYCLES,
        MCLK_CYCLES_PER_SCANLINE,
    ];
    let start = EVENTS.into_iter().filter(|&event| event <= scanline_mclk).max();
    let end = EVENTS.into_iter().filter(|&event| event > scanline_mclk).min();
    start.unwrap_or(0)..end.unwrap_or(0)
}

macro_rules! front_frame_buffer {
    ($self:expr) => {
        match $self.state.display_frame_buffer {
            SelectedFrameBuffer::Zero => &$self.frame_buffer_0,
            SelectedFrameBuffer::One => &$self.frame_buffer_1,
        }
    };
}

macro_rules! back_frame_buffer {
    ($self:expr) => {
        match $self.state.display_frame_buffer {
            SelectedFrameBuffer::Zero => &$self.frame_buffer_1,
            SelectedFrameBuffer::One => &$self.frame_buffer_0,
        }
    };
}

macro_rules! back_frame_buffer_mut {
    ($self:expr) => {
        match $self.state.display_frame_buffer {
            SelectedFrameBuffer::Zero => &mut $self.frame_buffer_1,
            SelectedFrameBuffer::One => &mut $self.frame_buffer_0,
        }
    };
}

impl Vdp {
    pub fn new(timing_mode: TimingMode) -> Self {
        Self {
            frame_buffer_0: crate::boxed(),
            frame_buffer_1: crate::boxed(),
            rendered_frame: blank_frame(),
            expanded_frame_buffer: crate::boxed(),
            cram: crate::boxed(),
            registers: Registers::default(),
            latched: Registers::default(),
            state: State::new(),
            timing_mode,
            quiet: 0..0,
        }
    }

    /// Whether nothing happens in this time but that it passes. It may be wrong only when it says
    /// that something happens.
    #[inline]
    fn is_quiet(&self, mclk_cycles: u64) -> bool {
        self.state.scanline_mclk >= self.quiet.start
            && self.state.scanline_mclk + mclk_cycles < self.quiet.end
            && self.state.auto_fill_mclk_remaining == 0
    }

    #[inline]
    pub fn tick(
        &mut self,
        mclk_cycles: u64,
        registers: &mut SystemRegisters,
        scanlines_in_current_frame: u16,
    ) {
        if self.is_quiet(mclk_cycles) {
            self.state.scanline_mclk += mclk_cycles;
        } else {
            self.tick_events(mclk_cycles, registers, scanlines_in_current_frame);
            self.quiet = quiet_part(self.state.scanline_mclk);
        }
    }

    fn tick_events(
        &mut self,
        mclk_cycles: u64,
        registers: &mut SystemRegisters,
        scanlines_in_current_frame: u16,
    ) {
        self.state.auto_fill_mclk_remaining =
            self.state.auto_fill_mclk_remaining.saturating_sub(mclk_cycles);

        let prev_scanline_mclk = self.state.scanline_mclk;
        self.state.scanline_mclk += mclk_cycles;

        if prev_scanline_mclk < LATCH_REGISTERS_MCLK_CYCLES
            && self.state.scanline_mclk >= LATCH_REGISTERS_MCLK_CYCLES
        {
            self.latch_registers();
        }

        if (self.state.h_interrupt_this_line || self.registers.h_interrupt_in_vblank)
            && prev_scanline_mclk < HBLANK_START_MCLK_CYCLES
            && self.state.scanline_mclk >= HBLANK_START_MCLK_CYCLES
        {
            self.handle_hblank_start(registers);
        }

        if prev_scanline_mclk < VBLANK_START_MCLK_CYCLES
            && self.state.scanline_mclk >= VBLANK_START_MCLK_CYCLES
        {
            if self.state.scanline == self.latched.active_scanlines_per_frame - 1 {
                self.handle_vblank_start(registers, scanlines_in_current_frame);
            } else if self.state.scanline == self.state.scanlines_in_current_frame - 1 {
                self.state.vblank_flag = false;
                registers.notify_vblank_end();
            }
        }

        if self.state.scanline_mclk >= MCLK_CYCLES_PER_SCANLINE {
            self.state.scanline_mclk -= MCLK_CYCLES_PER_SCANLINE;
            self.state.scanline += 1;

            if self.state.scanline_mclk >= LATCH_REGISTERS_MCLK_CYCLES {
                self.latch_registers();
            }

            if self.state.scanline == VerticalResolution::V30.active_scanlines_per_frame()
                && !self.state.vblank_flag
            {
                // Workaround for a timing edge case related to V28/V30 mode switch
                // TODO is it even allowed to switch between V28 and V30 outside of VBlank?
                self.state.vblank_flag = true;
                self.state.scanlines_in_current_frame = scanlines_in_current_frame;
            }

            if self.state.scanline >= self.state.scanlines_in_current_frame {
                self.state.scanline = 0;
            } else if self.state.scanline == self.state.scanlines_in_current_frame - 1 {
                // First HINT before rendering line 0
                self.state.h_interrupt_this_line = true;
            }

            if self.state.scanline_mclk >= RENDER_LINE_MCLK_CYCLES {
                self.handle_hblank_end();
                self.state.cycles_till_next_render =
                    MCLK_CYCLES_PER_SCANLINE + RENDER_LINE_MCLK_CYCLES - self.state.scanline_mclk;
            }
        } else if prev_scanline_mclk < RENDER_LINE_MCLK_CYCLES
            && self.state.scanline_mclk >= RENDER_LINE_MCLK_CYCLES
        {
            self.handle_hblank_end();
            self.state.cycles_till_next_render =
                MCLK_CYCLES_PER_SCANLINE + RENDER_LINE_MCLK_CYCLES - self.state.scanline_mclk;
        }
    }

    fn latch_registers(&mut self) {
        self.latched = self.registers.clone();

        // In case VDP was switched to blank mode with a pending frame buffer swap
        if self.latched.frame_buffer_mode == FrameBufferMode::Blank
            && self.state.display_frame_buffer != self.registers.display_frame_buffer
        {
            self.state.display_frame_buffer = self.registers.display_frame_buffer;
        }
    }

    fn handle_hblank_start(&mut self, registers: &mut SystemRegisters) {
        if self.state.h_interrupt_counter == 0 {
            self.state.h_interrupt_counter = self.registers.h_interrupt_interval;
            registers.notify_h_interrupt();
        } else {
            self.state.h_interrupt_counter -= 1;
        }
    }

    fn handle_hblank_end(&mut self) {
        let active_scanlines_per_frame = self.latched.active_scanlines_per_frame;

        if self.state.h_interrupt_interval_written {
            // HINT interval changes are only latched after HBlanks that could have triggered HINTs
            if self.registers.h_interrupt_in_vblank
                || self.state.scanline <= active_scanlines_per_frame
            {
                self.state.h_interrupt_counter = self.registers.h_interrupt_interval;
                self.state.h_interrupt_interval_written = false;
            }
        }

        if self.state.scanline < active_scanlines_per_frame {
            self.render_line();
        }
    }

    fn handle_vblank_start(
        &mut self,
        registers: &mut SystemRegisters,
        scanlines_in_current_frame: u16,
    ) {
        if self.state.vblank_flag {
            return;
        }

        registers.notify_vblank_start();

        // Beginning of VBlank; frame buffer switches take effect
        self.state.display_frame_buffer = self.registers.display_frame_buffer;

        // Grab scanlines in frame at start of VBlank to avoid a dependency on which order
        // the VDPs execute in, since interlacing state is latched at the start of line 0
        self.state.scanlines_in_current_frame = scanlines_in_current_frame;

        // No HINTs during VBlank (unless the HEN bit is set)
        self.state.h_interrupt_this_line = false;

        self.state.vblank_flag = true;
    }

    /// How much of this time there is until the next event.
    #[inline]
    pub fn mclk_cycles_to_event(&self, mclk_cycles: u64, h_interrupt_enabled: bool) -> u64 {
        // Each event is at the end of a quiet part, except this one and the end of an auto fill
        if self.is_quiet(mclk_cycles) && mclk_cycles <= self.state.cycles_till_next_render {
            mclk_cycles
        } else {
            cmp::min(self.mclk_cycles_until_next_event(h_interrupt_enabled), mclk_cycles)
        }
    }

    fn mclk_cycles_until_next_event(&self, h_interrupt_enabled: bool) -> u64 {
        // Sync at every line render and register latch
        let mut cycles_till_next = self.state.cycles_till_next_render;

        let cycles_till_register_latch = if self.state.scanline_mclk < LATCH_REGISTERS_MCLK_CYCLES {
            LATCH_REGISTERS_MCLK_CYCLES - self.state.scanline_mclk
        } else {
            MCLK_CYCLES_PER_SCANLINE - self.state.scanline_mclk + LATCH_REGISTERS_MCLK_CYCLES
        };
        cycles_till_next = cmp::min(cycles_till_next, cycles_till_register_latch);

        // Sync at HINT if HINT will trigger on this line
        if h_interrupt_enabled
            && self.state.h_interrupt_counter == 0
            && self.state.scanline_mclk < HBLANK_START_MCLK_CYCLES
        {
            cycles_till_next =
                cmp::min(cycles_till_next, HBLANK_START_MCLK_CYCLES - self.state.scanline_mclk);
        }

        // Sync at VBlank start
        if self.state.scanline == self.latched.active_scanlines_per_frame - 1
            && self.state.scanline_mclk < VBLANK_START_MCLK_CYCLES
        {
            cycles_till_next =
                cmp::min(cycles_till_next, VBLANK_START_MCLK_CYCLES - self.state.scanline_mclk);
        }

        // Sync at auto fill end if an auto fill is in progress
        if self.state.auto_fill_mclk_remaining != 0 {
            cycles_till_next = cmp::min(cycles_till_next, self.state.auto_fill_mclk_remaining);
        }

        cycles_till_next
    }

    fn render_line(&mut self) {
        self.state.fully_blank_frame |= self.state.scanline == 0;
        self.state.fully_blank_frame &= self.latched.frame_buffer_mode == FrameBufferMode::Blank;

        match self.latched.frame_buffer_mode {
            FrameBufferMode::Blank => {
                self.rendered_frame[self.state.scanline as usize].fill(0);
            }
            FrameBufferMode::PackedPixel => self.render_packed_pixel(),
            FrameBufferMode::DirectColor => self.render_direct_color(),
            FrameBufferMode::RunLength => self.render_run_length(),
        }
    }

    fn priority_mask_fn(&self) -> impl Fn(u16) -> u16 + 'static {
        let vdp_priority = u16::from(self.latched.priority) << 15;
        move |pixel| pixel ^ vdp_priority
    }

    fn render_packed_pixel(&mut self) {
        let line = self.state.scanline as usize;
        let frame_buffer = front_frame_buffer!(self);
        let line_addr = frame_buffer[line];

        let mask_fn = self.priority_mask_fn();

        if self.screen_left_shift(line_addr) {
            for pixel in 0..FRAME_WIDTH as u16 {
                let frame_buffer_addr = line_addr.wrapping_add((pixel + 1) >> 1);
                let color = (frame_buffer[frame_buffer_addr as usize] >> (8 * (pixel & 1))) & 0xFF;

                self.rendered_frame[line][pixel as usize] = mask_fn(self.cram[color as usize]);
            }
        } else {
            for pixel in (0..FRAME_WIDTH as u16).step_by(2) {
                let frame_buffer_addr = line_addr.wrapping_add(pixel >> 1);
                let [msb, lsb] = frame_buffer[frame_buffer_addr as usize].to_be_bytes();

                self.rendered_frame[line][pixel as usize] = mask_fn(self.cram[msb as usize]);
                self.rendered_frame[line][(pixel + 1) as usize] = mask_fn(self.cram[lsb as usize]);
            }
        }
    }

    fn render_direct_color(&mut self) {
        let line = self.state.scanline as usize;
        let frame_buffer = front_frame_buffer!(self);
        let mut line_addr = frame_buffer[line];

        let mask_fn = self.priority_mask_fn();

        if self.screen_left_shift(line_addr) {
            line_addr = line_addr.wrapping_add(1);
        }

        for pixel in 0..FRAME_WIDTH as u16 {
            let color = frame_buffer[line_addr as usize];
            self.rendered_frame[line][pixel as usize] = mask_fn(color);

            line_addr = line_addr.wrapping_add(1);
        }
    }

    fn render_run_length(&mut self) {
        let line = self.state.scanline as usize;
        let frame_buffer = front_frame_buffer!(self);
        let mut line_addr = frame_buffer[line];

        let mask_fn = self.priority_mask_fn();

        let mut skip_first = self.screen_left_shift(line_addr);

        let mut pixel = 0;
        while pixel < FRAME_WIDTH {
            let [run_length_byte, color_idx] = frame_buffer[line_addr as usize].to_be_bytes();
            line_addr = line_addr.wrapping_add(1);

            let color = self.cram[color_idx as usize];
            let mut run_length = u16::from(run_length_byte) + 1;

            while pixel < FRAME_WIDTH && run_length != 0 {
                run_length -= 1;
                if skip_first {
                    skip_first = false;
                    continue;
                }

                self.rendered_frame[line][pixel as usize] = mask_fn(color);
                pixel += 1;
            }
        }
    }

    fn screen_left_shift(&self, line_address: u16) -> bool {
        // Screen shift does not apply when the low byte of the line address is 0xFF
        // Mentioned in 32X hardware manual supplement and verified on hardware
        self.latched.screen_left_shift && line_address.lsb() != 0xFF
    }

    pub fn read_register(&self, address: u32) -> u16 {
        match address & 0xF {
            0x0 => self.registers.read_display_mode(self.timing_mode),
            0x2 => self.registers.read_screen_shift(),
            0x4 => self.registers.read_auto_fill_length(),
            0x6 => self.registers.read_auto_fill_start_address(),
            0xA => self.read_frame_buffer_control(),
            _ => 0,
        }
    }

    pub fn write_register(&mut self, address: u32, value: u16) {
        match address & 0xF {
            0x0 => self.registers.write_display_mode(value),
            0x2 => self.registers.write_screen_shift(value),
            0x4 => self.registers.write_auto_fill_length(value),
            0x6 => self.registers.write_auto_fill_start_address(value),
            0x8 => {
                self.registers.write_auto_fill_data(value);

                // Writing auto fill data initiates auto fill
                self.do_auto_fill();
            }
            0xA => {
                self.registers.write_frame_buffer_control(value);
                if self.state.vblank_flag
                    || self.latched.frame_buffer_mode == FrameBufferMode::Blank
                {
                    self.state.display_frame_buffer = self.registers.display_frame_buffer;
                }
            }
            // Unused, or not the address of a word
            _ => {}
        }
    }

    pub fn read_frame_buffer(&self, address: u32) -> u16 {
        let frame_buffer = back_frame_buffer!(self);
        frame_buffer[((address & 0x1FFFF) >> 1) as usize]
    }

    pub fn write_frame_buffer_byte(&mut self, address: u32, value: u8) {
        if value == 0 {
            return;
        }

        let frame_buffer = back_frame_buffer_mut!(self);
        let frame_buffer_addr = ((address & 0x1FFFF) >> 1) as usize;

        if !address.bit(0) {
            frame_buffer[frame_buffer_addr].set_msb(value);
        } else {
            frame_buffer[frame_buffer_addr].set_lsb(value);
        }
    }

    pub fn write_frame_buffer_word(&mut self, address: u32, value: u16) {
        let frame_buffer = back_frame_buffer_mut!(self);
        frame_buffer[((address & 0x1FFFF) >> 1) as usize] = value;
    }

    pub fn frame_buffer_overwrite_word(&mut self, address: u32, value: u16) {
        if value == 0 {
            return;
        }

        let frame_buffer = back_frame_buffer_mut!(self);
        let frame_buffer_addr = ((address & 0x1FFFF) >> 1) as usize;

        let [msb, lsb] = value.to_be_bytes();

        if msb != 0 {
            frame_buffer[frame_buffer_addr].set_msb(msb);
        }

        if lsb != 0 {
            frame_buffer[frame_buffer_addr].set_lsb(lsb);
        }
    }

    pub fn frame_buffer_write_latency(&mut self, cycles: u64) -> u64 {
        if cycles <= self.state.last_fb_write_cycles {
            // Can happen if both SH-2s are writing to the frame buffer simultaneously
            // Just ignore and return minimum latency
            return 1;
        }

        // Progress times in FIFO, one entry after the other
        let cycle_diff = cycles - self.state.last_fb_write_cycles;
        let mut cycles_left = cycle_diff;
        while cycles_left != 0
            && let Some(front) = self.state.fb_write_timing_fifo.front_mut()
        {
            let passed = cmp::min(*front, cycles_left);
            *front -= passed;
            cycles_left -= passed;
            if *front == 0 {
                self.state.fb_write_timing_fifo.pop_front();
            }
        }

        // VDP can only accept 1 write every 4 cycles
        let initial_write_time = if cycle_diff < 3 { 3 - (cycle_diff - 1) } else { 1 };

        // If the 4-entry FIFO is full, must wait for an empty slot
        let fifo_wait_time = if self.state.fb_write_timing_fifo.len() == 4 {
            1 + self.state.fb_write_timing_fifo.pop_front().unwrap()
        } else {
            0
        };

        let wait_cycles = cmp::max(initial_write_time, fifo_wait_time);

        self.state.fb_write_timing_fifo.push_back(5);
        self.state.last_fb_write_cycles = cycles + wait_cycles - 1;

        wait_cycles
    }

    pub fn read_cram(&self, address: u32) -> u16 {
        // TODO block access to CRAM when in use?
        self.cram[((address & 0x1FF) >> 1) as usize]
    }

    pub fn write_cram(&mut self, address: u32, value: u16) {
        // TODO block access to CRAM while in use?
        self.cram[((address & 0x1FF) >> 1) as usize] = value;
    }

    // Interrupt mask bit 7: HEN (H interrupts enabled during VBlank)
    pub fn hen_bit(&self) -> bool {
        self.registers.h_interrupt_in_vblank
    }

    // Interrupt mask bit 7: HEN (H interrupts enabled during VBlank)
    pub fn write_hen_bit(&mut self, hen: bool) {
        self.registers.h_interrupt_in_vblank = hen;
    }

    // SH-2: $4004
    pub fn h_interrupt_interval(&self) -> u16 {
        self.registers.h_interrupt_interval
    }

    // SH-2: $4004
    pub fn write_h_interrupt_interval(&mut self, value: u16) {
        self.registers.h_interrupt_interval = value & 0xFF;
        self.state.h_interrupt_interval_written = true;
    }

    // 68000: $A1518A
    // SH-2: $410A
    fn read_frame_buffer_control(&self) -> u16 {
        let in_vblank = self.state.vblank_flag;
        let in_hblank = self.in_hblank();

        let cram_accessible = in_vblank || in_hblank;

        // Metal Head depends on the FEN bit reading 1 during DRAM refresh (beginning of HBlank every line)
        // or else it will freeze after the Sega splash screen
        let frame_buffer_busy = self.state.auto_fill_mclk_remaining != 0
            || DRAM_REFRESH_MCLK_CYCLES.contains(&self.state.scanline_mclk);

        (u16::from(in_vblank) << 15)
            | (u16::from(in_hblank) << 14)
            | (u16::from(cram_accessible) << 13)
            | (u16::from(frame_buffer_busy) << 1)
            | (self.state.display_frame_buffer as u16)
    }

    fn do_auto_fill(&mut self) {
        let frame_buffer = back_frame_buffer_mut!(self);

        let data = self.registers.auto_fill_data;
        for _ in 0..self.registers.auto_fill_length {
            frame_buffer[self.registers.auto_fill_start_address as usize] = data;
            self.registers.increment_auto_fill_address();
        }

        // Note: Auto fill finishing too quickly will cause major glitches in Mortal Kombat II.
        //
        // At VINT, the master SH-2 immediately starts drawing the next frame without syncing with
        // the 68000. It first zeroes out the frame buffer using auto fills and then starts drawing
        // sprites and the HUD.
        //
        // If the auto fills finish before the 68000 interrupts the master SH-2 to send updated I/O
        // data and then the SH-2 sees that user inputs have changed, it will get very confused and
        // draw a single glitched frame that was partly drawn using the previous inputs and partly
        // drawn using the new inputs. Depending on emulated SH-2 speed, this can also cause
        // gameplay glitches as the game may briefly stop responding to user inputs.
        //
        // Official documentation appears to say that auto fill takes (7 + 3 * length) Sclk cycles
        let auto_fill_sclk = 7 + 3 * u64::from(self.registers.auto_fill_length);
        self.state.auto_fill_mclk_remaining = auto_fill_sclk * 7 / 3;
    }

    fn in_hblank(&self) -> bool {
        !(HBLANK_END_MCLK_CYCLES..HBLANK_START_MCLK_CYCLES).contains(&self.state.scanline_mclk)
    }

    /// Whether a savestate gave it only values that it can have. `scanline` and `mclk` are where
    /// the console's own VDP is, and the two are always at the same place.
    pub fn is_sane(&self, scanline: u16, mclk: u64) -> bool {
        let state = &self.state;
        let registers = |r: &Registers| {
            r.active_scanlines_per_frame == r.v_resolution.active_scanlines_per_frame()
                && (1..=256).contains(&r.auto_fill_length)
                && r.h_interrupt_interval < 256
        };
        (state.scanline, state.scanline_mclk) == (scanline, mclk)
            && state.cycles_till_next_render != 0
            && state.auto_fill_mclk_remaining < 10_000
            && state.h_interrupt_counter < 256
            && state.fb_write_timing_fifo.len() <= 4
            && state.fb_write_timing_fifo.iter().all(|cycles| (1..=5).contains(cycles))
            && state.last_fb_write_cycles < 1 << 62
            && registers(&self.registers)
            && registers(&self.latched)
    }

    /// Puts the 32X's picture and the console's together.
    pub fn composite_frame(&mut self, genesis_vdp: &mut GenesisVdp) {
        // As it is, unless something below changes that
        self.state.next_render_buffer = WhichFrameBuffer::Genesis;
        if self.state.fully_blank_frame {
            return;
        }

        let size = genesis_vdp.frame_size();
        let interlaced = genesis_vdp.is_interlaced_frame();
        let odd = genesis_vdp.is_interlaced_odd();
        if size.width == 256 {
            // With the console in H32, its dots are not as wide as the 32X's. Each is made as
            // many dots wide as both need, so that none has to be blended. NFL Quarterback Club
            // uses H32 in its menus.
            self.state.next_render_buffer = WhichFrameBuffer::ExpandedH32;
            for line in 0..size.height as usize {
                let from = &genesis_vdp.frame_buffer()[line * 256..][..256];
                let to = &mut self.expanded_frame_buffer[line * EXPANDED_WIDTH as usize..]
                    [..EXPANDED_WIDTH as usize];
                let (dots, rest) = to.split_at_mut(5 * 256);
                for (dots, &color) in dots.as_chunks_mut::<5>().0.iter_mut().zip(from) {
                    dots.fill(color);
                }
                // The 32X is always in front here
                rest.fill(Color::rgba(0, 0, 0, 0));
            }
            self.draw_over::<4>(None, EXPANDED_WIDTH, H32_H_OFFSET, interlaced, odd);
        } else {
            self.draw_over::<1>(Some(genesis_vdp), size.width, 0, interlaced, odd);
        }
    }

    /// Draws the 32X's dots, each `WIDE` dots wide, where they are in front. It draws on the
    /// console's picture, or else on the wide one.
    fn draw_over<const WIDE: usize>(
        &mut self,
        genesis_vdp: Option<&mut GenesisVdp>,
        width: u32,
        left: u32,
        interlaced: bool,
        odd: bool,
    ) {
        let frame_buffer = match genesis_vdp {
            Some(vdp) => vdp.frame_buffer_mut().as_mut_slice(),
            None => self.expanded_frame_buffer.as_mut_slice(),
        };
        let (width, left) = (width as usize, left as usize);
        let lines = usize::from(self.latched.active_scanlines_per_frame);

        for (line, pixels) in self.rendered_frame[..lines].iter().enumerate() {
            let line = (line << usize::from(interlaced)) + usize::from(odd);
            let row = &mut frame_buffer[line * width + left..][..WIDE * FRAME_WIDTH as usize];
            for (dots, &pixel) in row.as_chunks_mut::<WIDE>().0.iter_mut().zip(pixels) {
                for dot in dots {
                    if pixel.bit(15) || dot.a == 0 {
                        *dot = u16_to_rgb(pixel);
                    }
                }
            }
        }

        // TODO how do interlaced modes actually work with 32X? Needs testing
        if interlaced {
            for line in 0..lines {
                let from = 2 * line + usize::from(odd);
                frame_buffer.copy_within(from * width..(from + 1) * width, (from ^ 1) * width);
            }
        }
    }

    /// The picture, when it is not in the console's own VDP.
    pub fn picture(&self, genesis_size: FrameSize) -> Option<(&[Color], FrameSize)> {
        if self.state.next_render_buffer == WhichFrameBuffer::Genesis {
            return None;
        }
        let size = FrameSize { width: EXPANDED_WIDTH, height: genesis_size.height };
        Some((&self.expanded_frame_buffer[..(size.width * size.height) as usize], size))
    }
}

/// A frame's dots, which were never on the stack.
fn blank_frame() -> Box<[[u16; FRAME_WIDTH as usize]; V30_FRAME_HEIGHT as usize]> {
    match vec![[0; FRAME_WIDTH as usize]; V30_FRAME_HEIGHT as usize].into_boxed_slice().try_into() {
        Ok(frame) => frame,
        Err(_) => unreachable!("it was made with this length"),
    }
}

const RGB_5_TO_8: &[u8; 32] = &[
    0, 8, 16, 25, 33, 41, 49, 58, 66, 74, 82, 90, 99, 107, 115, 123, 132, 140, 148, 156, 165, 173,
    181, 189, 197, 206, 214, 222, 230, 239, 247, 255,
];

fn u16_to_rgb(pixel: u16) -> Color {
    let part = |shift: u32| RGB_5_TO_8[usize::from((pixel >> shift) & 0x1F)];
    Color::rgba(part(0), part(5), part(10), 255)
}

#[cfg(test)]
mod tests {
    use super::*;
    use forge_state::{StateIo, Stateful};

    fn random(seed: &mut u32, end: u64) -> u64 {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 17;
        *seed ^= *seed << 5;
        u64::from(*seed >> 8) % end
    }

    fn bytes(value: &mut impl Stateful) -> Vec<u8> {
        let mut io = StateIo::save();
        io.io(value);
        io.into_bytes()
    }

    #[test]
    fn nothing_happens_in_a_quiet_part_of_a_line() {
        let seed = &mut 0x1234_5678;
        for longest in [8, 60, 5000] {
            let mut fast = (Vdp::new(TimingMode::Ntsc), SystemRegisters::new(true));
            let mut exact = fast.clone();
            for _ in 0..40_000 {
                let (event, value) = (random(seed, 400), random(seed, 900));
                for (vdp, registers) in [&mut fast, &mut exact] {
                    match event {
                        0 => vdp.state.auto_fill_mclk_remaining = value,
                        1 => vdp.registers.h_interrupt_in_vblank = value & 1 != 0,
                        2 => vdp.write_h_interrupt_interval(value as u16 & 3),
                        3 => registers.master_interrupts.h_enabled = value & 1 != 0,
                        4 => registers.master_interrupts.h_pending = false,
                        _ => {}
                    }
                }
                let cycles = 1 + random(seed, longest);
                let enabled = exact.1.either_h_interrupt_enabled();
                let part = cmp::min(exact.0.mclk_cycles_until_next_event(enabled), cycles);
                assert_eq!(fast.0.mclk_cycles_to_event(cycles, enabled), part);

                fast.0.tick(part, &mut fast.1, 262);
                exact.0.tick_events(part, &mut exact.1, 262);
                assert_eq!(bytes(&mut fast.0.state), bytes(&mut exact.0.state));
                assert_eq!(bytes(&mut fast.1), bytes(&mut exact.1));
            }
        }
    }

    #[test]
    fn writes_to_the_frame_buffer_wait_for_as_long_as_when_each_cycle_passes_by_itself() {
        let seed = &mut 0x1234_5678;
        let mut vdp = Vdp::new(TimingMode::Ntsc);
        let (mut fifo, mut last) = (VecDeque::<u64>::new(), 0);
        let mut now = 0;
        for _ in 0..100_000 {
            now += [random(seed, 4), random(seed, 30)][random(seed, 2) as usize];
            let cycles = now.saturating_sub(3 * u64::from(random(seed, 20) == 0));

            let expected = if cycles <= last {
                1
            } else {
                for _ in last..cycles {
                    if let Some(front) = fifo.front_mut() {
                        *front -= 1;
                        if *front == 0 {
                            fifo.pop_front();
                        }
                    }
                }
                let passed = cycles - last;
                let first = if passed < 3 { 4 - passed } else { 1 };
                let full = if fifo.len() == 4 { 1 + fifo.pop_front().unwrap() } else { 0 };
                fifo.push_back(5);
                last = cycles + first.max(full) - 1;
                first.max(full)
            };
            assert_eq!(vdp.frame_buffer_write_latency(cycles), expected);
            assert_eq!(vdp.state.fb_write_timing_fifo, fifo);
            assert_eq!(vdp.state.last_fb_write_cycles, last);
            now += expected;
        }
    }
}
