//! YM2612 FM synthesis sound chip, also known as the OPN2
//!
//! This implementation is mostly based on community research documented here:
//! <http://gendev.spritesmind.net/forum/viewtopic.php?f=24&t=386>

mod block;
mod envelope;
mod lfo;
mod phase;
mod timer;

use crate::ym2612::envelope::EnvelopeGenerator;
use crate::ym2612::lfo::LowFrequencyOscillator;
use crate::ym2612::phase::PhaseGenerator;
use crate::ym2612::timer::{TimerA, TimerB, TimerControl, TimerTickEffect};
use forge_state::{StateIo, Stateful};
use md_bits::GetBit;
use std::sync::LazyLock;
use std::{array, mem};

const FM_SAMPLE_DIVIDER: u8 = 24;

// Phase is 10 bits
const PHASE_MASK: u16 = 0x03FF;
const HALF_PHASE_MASK: u16 = PHASE_MASK >> 1;

// Operator output is signed 14-bit
const OPERATOR_OUTPUT_MIN: i16 = -0x2000;
const OPERATOR_OUTPUT_MAX: i16 = 0x1FFF;

// The DAC has 9 bits, so the lowest 5 bits of the 14-bit channel outputs are masked out
const QUANTIZATION_MASK: i16 = !((1 << 5) - 1);

// Group 1 is channels 1-3 (idx 0-2), group 2 is channels 4-6 (idx 3-5)
const GROUP_1_BASE_CHANNEL: usize = 0;
const GROUP_2_BASE_CHANNEL: usize = 3;

fn compute_key_code(f_number: u16, block: u8) -> u8 {
    // Bits 4-2: Block
    // Bit 1: F11
    // Bit 0: (F11 & (F10 | F9 | F8)) | (!F11 & F10 & F9 & F8)
    let f11 = f_number.bit(10);
    let f10 = f_number.bit(9);
    let f9 = f_number.bit(8);
    let f8 = f_number.bit(7);
    (block << 2)
        | (u8::from(f11) << 1)
        | u8::from((f11 && (f10 || f9 || f8)) || (!f11 && f10 && f9 && f8))
}

#[derive(Debug, Clone, Default)]
struct FmOperator {
    phase: PhaseGenerator,
    envelope: EnvelopeGenerator,
    am_enabled: bool,
    current_output: i16,
    last_output: i16,
    // Values used in output calculation that are copied here for convenience
    lfo_counter: u8,
    am_sensitivity: u8,
}

forge_state::state_struct!(FmOperator {
    phase,
    envelope,
    am_enabled,
    current_output,
    last_output,
    lfo_counter,
    am_sensitivity
});

impl FmOperator {
    fn update_frequency(&mut self, f_number: u16, block: u8) {
        self.phase.f_number = f_number;
        self.phase.block = block;
        self.envelope.update_key_scale_rate(f_number, block);
    }

    fn update_key_scale(&mut self, key_scale: u8) {
        self.envelope.key_scale = key_scale;
        self.envelope.update_key_scale_rate(self.phase.f_number, self.phase.block);
    }

    fn key_on_or_off(&mut self, value: bool) {
        if value {
            if !self.envelope.is_key_on() {
                self.phase.reset();
                self.envelope.key_on();
            }
        } else {
            self.envelope.key_off();
        }
    }

    fn sample_clock(&mut self, modulation_input: i16) -> i16 {
        let phase = self.phase.current_phase().wrapping_add_signed(modulation_input);

        // Phase is a 10-bit value that represents a number in the range 0 to 2*PI.
        // Actual hardware splits this into a sign bit and a half-phase value from 0 to PI, computes
        // the amplitude based on the half-phase, and then applies the sign bit at final output
        let sign = phase.bit(9);
        let sine_attenuation = phase_to_attenuation(phase);

        let envelope_attenuation = self.envelope.current_attenuation();
        let envelope_am_attenuation = if self.am_enabled {
            let am_attenuation = lfo::amplitude_modulation(self.lfo_counter, self.am_sensitivity);
            (envelope_attenuation + am_attenuation).clamp(0, envelope::MAX_ATTENUATION)
        } else {
            envelope_attenuation
        };

        // Add phase attenuation (4.8 fixed-point) and envelope/AM attenuation (4.6 fixed-point)
        let total_attenuation = sine_attenuation + (envelope_am_attenuation << 2);

        // Compute final output, adding the sign bit back in
        let amplitude = attenuation_to_amplitude(total_attenuation);
        let output = if sign { -(amplitude as i16) } else { amplitude as i16 };

        self.last_output = self.current_output;
        self.current_output = output;

        output
    }
}

/// Both tables that an operator's output needs.
// Logic based on http://gendev.spritesmind.net/forum/viewtopic.php?p=6114#p6114
struct Tables {
    // Actual hardware has a 256-entry quarter-sine table. This is emulated using a half-sine table
    // for simplicity, but the values are calculated the same way
    log_sine: [u16; 512],
    // This is a lookup table for 2^(-n), where n is a value between 0 and 1
    pow2: [u16; 256],
}

impl Tables {
    /// To be asked for once and not for each sample, as it looks each time whether they are made.
    #[inline]
    fn get() -> &'static Self {
        static TABLES: LazyLock<Tables> = LazyLock::new(Tables::new);
        &TABLES
    }

    fn new() -> Self {
        let log_sine = array::from_fn(|mut i| {
            use std::f64::consts::PI;

            if i.bit(8) {
                // Second quarter-phase
                i = (!i) & 0xFF;
            }

            // The table indices represent numbers in the range 0 to PI/2, but slightly offset in order
            // to avoid computing log2(0)
            let n = ((i << 1) | 1) as f64;
            let sine = (n / 512.0 * PI / 2.0).sin();

            // The table stores attenuation values, but on a log2 scale instead of log10
            let attenuation = -sine.log2();

            // Table contains 12-bit values that represent 4.8 fixed-point
            (attenuation * f64::from(1 << 8)).round() as u16
        });
        let pow2 = array::from_fn(|i| {
            // Index i represents the number (i + 1)/256
            let n = ((i + 1) as f64) / 256.0;
            let inverse_pow2 = 2.0_f64.powf(-n);

            // Table contains 11-bit values that represent 0.11 fixed-point
            (inverse_pow2 * f64::from(1 << 11)).round() as u16
        });
        Self { log_sine, pow2 }
    }
}

#[inline]
fn phase_to_attenuation(phase: u16) -> u16 {
    Tables::get().log_sine[(phase & HALF_PHASE_MASK) as usize]
}

#[inline]
fn attenuation_to_amplitude(attenuation: u16) -> u16 {
    // Attenuation is interpreted as a 5.8 fixed-point number on a log2 scale
    let int_part = (attenuation >> 8) & 0x1F;
    if int_part >= 13 {
        // Final result is guaranteed to shift down to 0
        // Int part is applied as a right shift to 13-bit values
        return 0;
    }

    let fract_part = attenuation & 0xFF;
    let fract_pow2 = Tables::get().pow2[fract_part as usize];
    (fract_pow2 << 2) >> int_part
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FrequencyMode {
    #[default]
    Single,
    Multiple,
}

forge_state::state_enum!(FrequencyMode { Single, Multiple });

#[derive(Debug, Clone)]
struct FmChannel {
    operators: [FmOperator; 4],
    mode: FrequencyMode,
    pending_ch_f_number_high: u8,
    channel_f_number: u16,
    pending_ch_block: u8,
    channel_block: u8,
    pending_op_f_numbers_high: [u8; 3],
    operator_f_numbers: [u16; 3],
    pending_op_blocks: [u8; 3],
    operator_blocks: [u8; 3],
    algorithm: u8,
    feedback_level: u8,
    am_sensitivity: u8,
    fm_sensitivity: u8,
    l_output: bool,
    r_output: bool,
    current_output: i16,
}

forge_state::state_struct!(FmChannel {
    operators,
    mode,
    pending_ch_f_number_high,
    channel_f_number,
    pending_ch_block,
    channel_block,
    pending_op_f_numbers_high,
    operator_f_numbers,
    pending_op_blocks,
    operator_blocks,
    algorithm,
    feedback_level,
    am_sensitivity,
    fm_sensitivity,
    l_output,
    r_output,
    current_output
});

impl FmChannel {
    fn is_sane(&self) -> bool {
        let output = OPERATOR_OUTPUT_MIN..=OPERATOR_OUTPUT_MAX;
        let operator = |op: &FmOperator| {
            op.phase.is_sane()
                && op.envelope.is_sane()
                && op.lfo_counter < 128
                && op.am_sensitivity < 4
                && output.contains(&op.current_output)
                && output.contains(&op.last_output)
        };
        self.operators.iter().all(operator)
            && self.channel_f_number < 0x800
            && self.operator_f_numbers.iter().all(|&f| f < 0x800)
            && [self.pending_ch_f_number_high, self.pending_ch_block, self.channel_block]
                .iter()
                .chain(&self.pending_op_f_numbers_high)
                .chain(&self.pending_op_blocks)
                .chain(&self.operator_blocks)
                .chain(&[self.algorithm, self.feedback_level, self.fm_sensitivity])
                .all(|&bits| bits < 8)
            && self.am_sensitivity < 4
            && output.contains(&self.current_output)
    }

    fn new() -> Self {
        Self {
            operators: array::from_fn(|_| FmOperator::default()),
            mode: FrequencyMode::Single,
            pending_ch_f_number_high: 0,
            channel_f_number: 0,
            pending_ch_block: 0,
            channel_block: 0,
            pending_op_f_numbers_high: [0; 3],
            operator_f_numbers: [0; 3],
            pending_op_blocks: [0; 3],
            operator_blocks: [0; 3],
            algorithm: 0,
            feedback_level: 0,
            am_sensitivity: 0,
            fm_sensitivity: 0,
            l_output: true,
            r_output: true,
            current_output: 0,
        }
    }

    #[inline]
    fn clock(&mut self, lfo_counter: u8, quantization_mask: i16) {
        for operator in &mut self.operators {
            operator.phase.clock(lfo_counter, self.fm_sensitivity);
            operator.envelope.clock(&mut operator.phase);

            operator.lfo_counter = lfo_counter;
            operator.am_sensitivity = self.am_sensitivity;
        }

        self.generate_sample(quantization_mask);
    }

    fn generate_sample(&mut self, out_mask: i16) {
        macro_rules! carrier_sum {
            ($($carrier:expr),*) => {
                {
                    let mut sum = 0;
                    $(sum += $carrier & out_mask;)*
                    sum.clamp(OPERATOR_OUTPUT_MIN & out_mask, OPERATOR_OUTPUT_MAX & out_mask)
                }
            }
        }

        let op1_feedback = match self.feedback_level {
            0 => 0,
            f => (self.operators[0].current_output + self.operators[0].last_output) >> (10 - f),
        };

        // Operator order is 1 -> 3 -> 2 -> 4, per http://gendev.spritesmind.net/forum/viewtopic.php?p=30063#p30063
        // Additionally, when two operators execute consecutively, if the first one modulates the
        // second one, it will use the operator output from the previous cycle instead of the current
        // cycle. This is due to how the chip pipelines operator evaluation internally.
        let sample = match self.algorithm {
            0 => {
                // O1 -> O2 -> O3 -> O4 -> Output
                let m1 = self.operators[0].sample_clock(op1_feedback);

                let m2_old = self.operators[1].current_output;
                self.operators[1].sample_clock(m1 >> 1);

                let m3 = self.operators[2].sample_clock(m2_old >> 1);
                let c4 = self.operators[3].sample_clock(m3 >> 1);

                c4 & out_mask
            }
            1 => {
                // O1 --|
                //      --> O3 -> O4 -> Output
                // O2 --|
                let m1_old = self.operators[0].current_output;
                self.operators[0].sample_clock(op1_feedback);

                let m2_old = self.operators[1].current_output;
                self.operators[1].sample_clock(0);

                let m3 = self.operators[2].sample_clock((m1_old + m2_old) >> 1);
                let c4 = self.operators[3].sample_clock(m3 >> 1);

                c4 & out_mask
            }
            2 => {
                //       O1 --|
                //            --> O4 -> Output
                // O2 -> O3 --|
                let m1 = self.operators[0].sample_clock(op1_feedback);

                let m2_old = self.operators[1].current_output;
                self.operators[1].sample_clock(0);

                let m3 = self.operators[2].sample_clock(m2_old >> 1);
                let c4 = self.operators[3].sample_clock((m1 + m3) >> 1);

                c4 & out_mask
            }
            3 => {
                // O1 -> O2 --|
                //            --> O4 -> Output
                //       O3 --|
                let m1 = self.operators[0].sample_clock(op1_feedback);

                let m2_old = self.operators[1].current_output;
                self.operators[1].sample_clock(m1 >> 1);

                let m3 = self.operators[2].sample_clock(0);
                let c4 = self.operators[3].sample_clock((m2_old + m3) >> 1);

                c4 & out_mask
            }
            4 => {
                // O1 -> O2 --|
                //            --> Output
                // O3 -> O4 --|
                let m1 = self.operators[0].sample_clock(op1_feedback);
                let c2 = self.operators[1].sample_clock(m1 >> 1);
                let m3 = self.operators[2].sample_clock(0);
                let c4 = self.operators[3].sample_clock(m3 >> 1);

                carrier_sum!(c2, c4)
            }
            5 => {
                //      --> O2 --|
                //      |        |
                // O1 --|-> O3 ----> Output
                //      |        |
                //      --> O4 --|
                let m1_old = self.operators[0].current_output;
                let m1 = self.operators[0].sample_clock(op1_feedback);
                let c2 = self.operators[1].sample_clock(m1 >> 1);
                let c3 = self.operators[2].sample_clock(m1_old >> 1);
                let c4 = self.operators[3].sample_clock(m1 >> 1);

                carrier_sum!(c2, c3, c4)
            }
            6 => {
                // O1 --> O2 --|
                //             |
                //        O3 ----> Output
                //             |
                //        O4 --|
                let m1 = self.operators[0].sample_clock(op1_feedback);
                let c2 = self.operators[1].sample_clock(m1 >> 1);
                let c3 = self.operators[2].sample_clock(0);
                let c4 = self.operators[3].sample_clock(0);

                carrier_sum!(c2, c3, c4)
            }
            7 => {
                // O1 --|
                //      |
                // O2 --|
                //      --> Output
                // O3 --|
                //      |
                // O4 --|
                let c1 = self.operators[0].sample_clock(op1_feedback);
                let c2 = self.operators[1].sample_clock(0);
                let c3 = self.operators[2].sample_clock(0);
                let c4 = self.operators[3].sample_clock(0);

                carrier_sum!(c1, c2, c3, c4)
            }
            _ => panic!("invalid algorithm: {}", self.algorithm),
        };

        self.current_output = sample;
    }

    // Update phase generator F-numbers & blocks after channel-level F-number, block, or frequency mode is updated
    fn update_phase_generators(&mut self) {
        match self.mode {
            FrequencyMode::Single => {
                let f_number = self.channel_f_number;
                let block = self.channel_block;
                for operator in &mut self.operators {
                    operator.update_frequency(f_number, block);
                }
            }
            FrequencyMode::Multiple => {
                for i in 0..3 {
                    let f_number = self.operator_f_numbers[i];
                    let block = self.operator_blocks[i];

                    self.operators[i].update_frequency(f_number, block);
                }

                let last_f_number = self.channel_f_number;
                let last_block = self.channel_block;

                self.operators[3].update_frequency(last_f_number, last_block);
            }
        }
    }
}

impl Default for FmChannel {
    fn default() -> Self {
        Self::new()
    }
}

// The YM2612 always raises the BUSY line for exactly 32 internal cycles after a register write
const WRITE_BUSY_CYCLES: u8 = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RegisterGroup {
    // Channel 1-3 and global registers
    #[default]
    One,
    // Channel 4-6 registers
    Two,
}

forge_state::state_enum!(RegisterGroup { One, Two });

/// What a sample needs that can change without the channels.
#[derive(Debug, Clone, Copy)]
struct Moment {
    lfo: u8,
    /// What channel 6 puts out instead of its own sound, when the DAC is on.
    dac: Option<i16>,
}

/// How many samples a channel makes at once, at most.
const BLOCK: usize = 128;

/// Samples are due at once, and made when they are taken, when something is written that can
/// change them, or when a state is saved. A channel's sound depends on no other channel. So a write
/// to one leaves the others waiting, and one to the DAC, the LFO or the timers leaves all of them.
#[derive(Debug, Clone, Default)]
struct Waiting {
    moments: Vec<Moment>,
    /// Of the channels that have made theirs.
    left: Vec<i32>,
    right: Vec<i32>,
    /// How many samples each of the channels has made.
    made: [usize; 6],
}

#[derive(Debug, Clone)]
pub struct Ym2612 {
    channels: [FmChannel; 6],
    dac_channel_enabled: bool,
    dac_channel_sample: u8,
    lfo: LowFrequencyOscillator,
    selected_register: u8,
    selected_register_group: RegisterGroup,
    sample_divider: u8,
    busy_cycles_remaining: u8,
    timer_a: TimerA,
    timer_b: TimerB,
    csm_enabled: bool,
    output_samples: Vec<(i32, i32)>,
    waiting: Waiting,
    /// Whether the YM2612 Model 1 DAC ladder distortion is active (`false` = YM3438 Model 2).
    ladder_effect: bool,
}

impl Stateful for Ym2612 {
    fn state(&mut self, io: &mut StateIo) {
        // Nothing waits after this, also when another state is loaded now
        self.make_samples();
        let Self {
            channels,
            dac_channel_enabled,
            dac_channel_sample,
            lfo,
            selected_register,
            selected_register_group,
            sample_divider,
            busy_cycles_remaining,
            timer_a,
            timer_b,
            csm_enabled,
            output_samples,
            waiting: _,
            ladder_effect: _,
        } = self;
        channels.state(io);
        dac_channel_enabled.state(io);
        dac_channel_sample.state(io);
        lfo.state(io);
        selected_register.state(io);
        selected_register_group.state(io);
        sample_divider.state(io);
        busy_cycles_remaining.state(io);
        timer_a.state(io);
        timer_b.state(io);
        csm_enabled.state(io);
        output_samples.state(io);
    }
}

impl Ym2612 {
    pub fn new() -> Self {
        Self::new_internal(FM_SAMPLE_DIVIDER, Vec::with_capacity(500), true)
    }

    fn new_internal(
        sample_divider: u8,
        output_samples: Vec<(i32, i32)>,
        ladder_effect: bool,
    ) -> Self {
        Self {
            channels: array::from_fn(|_| FmChannel::default()),
            dac_channel_enabled: false,
            dac_channel_sample: 128,
            lfo: LowFrequencyOscillator::new(),
            selected_register: 0,
            selected_register_group: RegisterGroup::default(),
            sample_divider,
            busy_cycles_remaining: 0,
            timer_a: TimerA::new(),
            timer_b: TimerB::new(),
            csm_enabled: false,
            output_samples,
            waiting: Waiting::default(),
            ladder_effect,
        }
    }

    /// Enables or disables the YM2612 Model 1 DAC ladder effect (`false` selects YM3438).
    pub fn set_ladder_effect(&mut self, enabled: bool) {
        self.make_samples();
        self.ladder_effect = enabled;
    }

    /// Whether its values fit the chip's registers.
    pub fn is_sane(&self) -> bool {
        (1..=FM_SAMPLE_DIVIDER).contains(&self.sample_divider)
            && self.output_samples.len() < 4096
            && self.lfo.is_sane()
            && self.timer_a.is_sane()
            && self.timer_b.is_sane()
            && self.channels.iter().all(FmChannel::is_sane)
    }

    pub fn reset(&mut self) {
        self.make_samples();
        *self = Self::new_internal(
            self.sample_divider,
            mem::take(&mut self.output_samples),
            self.ladder_effect,
        );
    }

    // Set the address register and set group to 1 (system registers + channels 1-3)
    pub fn write_address_1(&mut self, value: u8) {
        self.selected_register = value;
        self.selected_register_group = RegisterGroup::One;
    }

    // Set the address register and set group to 2 (channels 4-6)
    pub fn write_address_2(&mut self, value: u8) {
        self.selected_register = value;
        self.selected_register_group = RegisterGroup::Two;
    }

    // Write to the data port
    // Whether this is a group 1 or 2 write depends solely on which address register was last written
    pub fn write_data(&mut self, value: u8) {
        match self.selected_register_group {
            RegisterGroup::One => self.write_group_1_register(value),
            RegisterGroup::Two => self.write_group_2_register(value),
        }
    }

    // Write to the data port for group 1 (system registers + channels 1-3)
    fn write_group_1_register(&mut self, value: u8) {
        self.busy_cycles_remaining = WRITE_BUSY_CYCLES;

        let register = self.selected_register;
        match register {
            0x22 => {
                // LFO configuration register
                let lfo_enabled = value.bit(3);
                self.lfo.set_enabled(lfo_enabled);

                let lfo_frequency = value & 0x07;
                self.lfo.set_frequency(lfo_frequency);
            }
            0x24 => {
                // Timer A interval bits 9-2
                self.timer_a.write_interval_high(value);
            }
            0x25 => {
                // Timer A interval bits 1-0
                self.timer_a.write_interval_low(value);
            }
            0x26 => {
                // Timer B interval
                self.timer_b.interval = value;
            }
            0x27 => {
                // Channel 3 mode + timer control
                let mode =
                    if value & 0xC0 != 0 { FrequencyMode::Multiple } else { FrequencyMode::Single };
                self.csm_enabled = value & 0xC0 == 0x80;

                // Mode applies only to channel 3
                if self.channels[2].mode != mode {
                    let channel = self.channel_for_write(2);
                    channel.mode = mode;
                    channel.update_phase_generators();
                }

                self.timer_a.write_control(TimerControl {
                    enabled: value.bit(0),
                    overflow_flag_enabled: value.bit(2),
                    clear_overflow_flag: value.bit(4),
                });

                self.timer_b.write_control(TimerControl {
                    enabled: value.bit(1),
                    overflow_flag_enabled: value.bit(3),
                    clear_overflow_flag: value.bit(5),
                });
            }
            0x28 => {
                let base_channel =
                    if value.bit(2) { GROUP_2_BASE_CHANNEL } else { GROUP_1_BASE_CHANNEL };
                let offset = value & 0x03;
                if offset < 3 {
                    let channel_idx = base_channel + (value & 0x03) as usize;
                    let channel = self.channel_for_write(channel_idx);
                    channel.operators[0].key_on_or_off(value.bit(4));
                    channel.operators[1].key_on_or_off(value.bit(5));
                    channel.operators[2].key_on_or_off(value.bit(6));
                    channel.operators[3].key_on_or_off(value.bit(7));
                }
            }
            0x2A => {
                self.dac_channel_sample = value;
            }
            0x2B => {
                self.dac_channel_enabled = value.bit(7);
            }
            0x30..=0x9F => {
                self.write_operator_level_register(register, value, GROUP_1_BASE_CHANNEL);
            }
            0xA0..=0xBF => {
                self.write_channel_level_register(register, value, GROUP_1_BASE_CHANNEL);
            }
            _ => {}
        }
    }

    // Write to the data port for group 2 (channels 4-6)
    fn write_group_2_register(&mut self, value: u8) {
        self.busy_cycles_remaining = WRITE_BUSY_CYCLES;

        let register = self.selected_register;
        match register {
            0x30..=0x9F => {
                self.write_operator_level_register(register, value, GROUP_2_BASE_CHANNEL);
            }
            0xA0..=0xBF => {
                self.write_channel_level_register(register, value, GROUP_2_BASE_CHANNEL);
            }
            _ => {}
        }
    }

    /// Its status, at each of its four addresses. Consoles were sold with a YM2612 or with a
    /// YM3438, and they differ in this: on a YM2612, three of the addresses have the status from
    /// before, which fades. This is the YM3438's way, as in the base.
    pub fn read_register(&self) -> u8 {
        (u8::from(self.busy_cycles_remaining != 0) << 7)
            | (u8::from(self.timer_b.overflow_flag()) << 1)
            | u8::from(self.timer_a.overflow_flag())
    }

    /// How many ticks it takes at least until [`Ym2612::read_register`] can give something else, if
    /// nothing is written.
    pub fn quiet_ticks(&self) -> u32 {
        let samples = self.timer_a.quiet_ticks().min(self.timer_b.quiet_ticks());
        // The first sample is after what is left of the divider
        let flags = (samples - 1)
            .saturating_mul(FM_SAMPLE_DIVIDER.into())
            .saturating_add(self.sample_divider.into());
        match self.busy_cycles_remaining {
            0 => flags,
            busy => flags.min(busy.into()),
        }
    }

    #[inline]
    pub fn tick(&mut self, mut ticks: u32) {
        self.busy_cycles_remaining =
            u32::from(self.busy_cycles_remaining).saturating_sub(ticks) as u8;

        while ticks >= u32::from(self.sample_divider) {
            ticks -= u32::from(self.sample_divider);
            self.sample_divider = FM_SAMPLE_DIVIDER;
            self.sample_clock();
        }
        self.sample_divider -= ticks as u8;
    }

    /// A sample is due. The LFO and the timers are clocked now, and the channels later.
    fn sample_clock(&mut self) {
        self.lfo.tick();

        self.timer_b.tick();
        let timer_a_effect = self.timer_a.tick();

        if self.csm_enabled && timer_a_effect == TimerTickEffect::Overflowed {
            // CSM: Whenever Timer A overflows, instantaneously key on & off all operators in
            // channel 3 that are not already keyed on
            for operator in &mut self.channel_for_write(2).operators {
                if !operator.envelope.is_key_on() {
                    operator.key_on_or_off(true);
                    operator.key_on_or_off(false);
                }
            }
        }

        // With its DAC on, channel 6 plays the PCM sample instead of its FM output
        // The unsigned 8-bit sample becomes a signed 14-bit sample
        let dac = self.dac_channel_enabled.then(|| (i16::from(self.dac_channel_sample) - 128) << 6);
        self.waiting.moments.push(Moment { lfo: self.lfo.counter(), dac });
    }

    /// A channel that has made all samples that are due. It is needed before anything in the
    /// channel changes that its samples depend on.
    fn channel_for_write(&mut self, idx: usize) -> &mut FmChannel {
        self.make_channel_samples(idx);
        &mut self.channels[idx]
    }

    fn make_channel_samples(&mut self, idx: usize) {
        let channel = &mut self.channels[idx];
        let Waiting { moments, left, right, made } = &mut self.waiting;
        let from = mem::replace(&mut made[idx], moments.len());
        if from == moments.len() {
            return;
        }
        left.resize(moments.len(), 0);
        right.resize(moments.len(), 0);

        let sums = left[from..].chunks_mut(BLOCK).zip(right[from..].chunks_mut(BLOCK));
        for (moments, (left, right)) in moments[from..].chunks(BLOCK).zip(sums) {
            let mut samples = [0; BLOCK];
            let samples = &mut samples[..moments.len()];
            let has_dac = idx == 5;
            let heard = !has_dac || moments.iter().any(|moment| moment.dac.is_none());
            channel.run(moments, heard, samples);
            if has_dac {
                for (sample, moment) in samples.iter_mut().zip(moments) {
                    *sample = moment.dac.unwrap_or(*sample);
                }
            }
            let ladder_effect = self.ladder_effect;
            for (sums, pan_enabled) in [(left, channel.l_output), (right, channel.r_output)] {
                for (sum, &sample) in sums.iter_mut().zip(&*samples) {
                    *sum += i32::from(Self::apply_panning(sample, pan_enabled, ladder_effect));
                }
            }
        }
    }

    /// Makes all samples that are due.
    fn make_samples(&mut self) {
        (0..6).for_each(|idx| self.make_channel_samples(idx));
        let Waiting { moments, left, right, made } = &mut self.waiting;
        // Each channel has a range of [-8192, 8191], and then the ladder effect's
        self.output_samples.extend(left.drain(..).zip(right.drain(..)));
        moments.clear();
        *made = [0; 6];
    }

    pub fn drain_output_samples(&mut self) -> impl Iterator<Item = (i32, i32)> {
        self.make_samples();
        self.output_samples.drain(..)
    }

    fn apply_panning(sample: i16, pan_enabled: bool, ladder_effect: bool) -> i16 {
        if !ladder_effect {
            return if pan_enabled { sample } else { 0 };
        }
        let pan_enabled: i16 = pan_enabled.into();

        // Ladder effect emulation
        // If channel is not muted through panning, add +4 to non-negative samples and -3 to negative
        // If muted, output a constant +4 for non-negative samples and -4 for negative
        // See https://gendev.spritesmind.net/forum/viewtopic.php?p=32605#p32605
        let adjustment = if sample >= 0 { 4 } else { -(4 - pan_enabled) };

        sample * pan_enabled + (adjustment << 5)
    }

    fn write_operator_level_register(&mut self, register: u8, value: u8, base_channel_idx: usize) {
        assert!((0x30..=0x9F).contains(&register));

        let channel_offset = register & 0x03;
        if channel_offset == 3 {
            // Invalid; only 3 channels per group
            return;
        }

        let channel_idx = base_channel_idx + channel_offset as usize;
        // Operator comes from bits 2 and 3 of register, except swapped (01=Operator 3, 10=Operator 2)
        let operator_idx = (((register & 0x08) >> 3) | ((register & 0x04) >> 1)) as usize;

        let operator = &mut self.channel_for_write(channel_idx).operators[operator_idx];
        match register >> 4 {
            0x03 => {
                operator.phase.multiple = value & 0x0F;
                operator.phase.detune = (value >> 4) & 0x07;
            }
            0x04 => {
                operator.envelope.total_level = value & 0x7F;
            }
            0x05 => {
                operator.envelope.attack_rate = value & 0x1F;
                operator.update_key_scale(value >> 6);
            }
            0x06 => {
                operator.envelope.decay_rate = value & 0x1F;
                operator.am_enabled = value.bit(7);
            }
            0x07 => {
                operator.envelope.sustain_rate = value & 0x1F;
            }
            0x08 => {
                operator.envelope.release_rate = value & 0x0F;
                operator.envelope.sustain_level = value >> 4;
            }
            0x09 => {
                operator.envelope.write_ssg_register(value);
            }
            _ => unreachable!("register is in 0x30..=0x9F"),
        }
    }

    fn write_channel_level_register(&mut self, register: u8, value: u8, base_channel_idx: usize) {
        assert!((0xA0..=0xBF).contains(&register));

        match register {
            0xA0..=0xA2 => {
                // F-number low bits
                let channel_idx = base_channel_idx + (register & 0x03) as usize;
                let channel = self.channel_for_write(channel_idx);

                channel.channel_f_number =
                    u16::from_le_bytes([value, channel.pending_ch_f_number_high]);
                channel.channel_block = channel.pending_ch_block;

                channel.update_phase_generators();
            }
            0xA4..=0xA6 => {
                // F-number high bits and block
                // Writes to this register do not take effect until low bits are written
                let channel_idx = base_channel_idx + (register & 0x03) as usize;
                let channel = &mut self.channels[channel_idx];
                channel.pending_ch_f_number_high = value & 7;
                channel.pending_ch_block = (value >> 3) & 7;
            }
            0xA8..=0xAA => {
                // Operator-level F-number low bits for channel 3
                let channel_idx = base_channel_idx + 2;
                let operator_idx = match register {
                    0xA8 => 2,
                    0xA9 => 0,
                    0xAA => 1,
                    _ => unreachable!("nested match expressions"),
                };
                let channel = self.channel_for_write(channel_idx);

                let f_num_high = channel.pending_op_f_numbers_high[operator_idx];
                channel.operator_f_numbers[operator_idx] = u16::from_le_bytes([value, f_num_high]);
                channel.operator_blocks[operator_idx] = channel.pending_op_blocks[operator_idx];
                if channel.mode == FrequencyMode::Multiple {
                    channel.update_phase_generators();
                }
            }
            0xAC..=0xAE => {
                // Operator-level F-number high bits and block for channel 3
                // Writes to this register do not take effect until low bits are written
                let channel_idx = base_channel_idx + 2;
                let operator_idx = match register {
                    0xAC => 2,
                    0xAD => 0,
                    0xAE => 1,
                    _ => unreachable!("nested match expressions"),
                };
                let channel = &mut self.channels[channel_idx];
                channel.pending_op_f_numbers_high[operator_idx] = value & 7;
                channel.pending_op_blocks[operator_idx] = (value >> 3) & 7;
            }
            0xB0..=0xB2 => {
                // Algorithm and operator 1 feedback level
                let channel_idx = base_channel_idx + (register & 0x03) as usize;
                let channel = self.channel_for_write(channel_idx);
                channel.algorithm = value & 0x07;
                channel.feedback_level = (value >> 3) & 0x07;
            }
            0xB4..=0xB6 => {
                // Stereo control and LFO sensitivity
                let channel_idx = base_channel_idx + (register & 0x03) as usize;
                let channel = self.channel_for_write(channel_idx);
                channel.l_output = value.bit(7);
                channel.r_output = value.bit(6);
                channel.am_sensitivity = (value >> 4) & 0x03;
                channel.fm_sensitivity = value & 0x07;
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ladder_effect_moves_quiet_samples_away_from_zero() {
        for (sample, off, on) in [(0, 4, 4), (6, 4, 10), (-6, -4, -9)] {
            assert_eq!(Ym2612::apply_panning(sample << 5, false, true), off << 5);
            assert_eq!(Ym2612::apply_panning(sample << 5, true, true), on << 5);
        }
    }

    #[test]
    fn a_write_makes_it_busy_for_32_cycles() {
        let mut chip = Ym2612::new();
        chip.write_address_1(0x30);
        chip.write_data(0xFF);
        chip.tick(31);
        assert_eq!(chip.read_register(), 0x80);
        chip.tick(1);
        assert_eq!(chip.read_register(), 0);
    }

    /// The Z80 is parked for as long as this says, so it must never be too long.
    #[test]
    fn what_is_read_does_not_change_before_the_quiet_ticks_have_passed() {
        let mut seed = 0x2612_u64;
        let mut random = |below: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % below
        };
        let (mut changes, mut at_once) = (0, 0);
        for _ in 0..3000 {
            let mut chip = Ym2612::new();
            for _ in 0..random(8) {
                // Short intervals, all bits that control the timers, and some time between
                let (address, value) = match random(4) {
                    0 => (0x24, 0xF8 | random(8) as u8),
                    1 => (0x25, random(4) as u8),
                    2 => (0x26, 0xF0 | random(16) as u8),
                    _ => (0x27, random(64) as u8),
                };
                chip.write_address_1(address);
                chip.write_data(value);
                chip.tick(random(900) as u32);
            }
            chip.write_address_1(0x27);
            chip.write_data(random(64) as u8);
            chip.tick(random(200) as u32);
            let (before, quiet) = (chip.read_register(), chip.quiet_ticks());
            assert!(quiet > 0);
            for tick in 1..quiet.min(6000) {
                chip.tick(1);
                assert_eq!(chip.read_register(), before, "{tick} of {quiet}");
            }
            if quiet < 6000 {
                chip.tick(1);
                changes += 1;
                at_once += u32::from(chip.read_register() != before);
            }
        }
        assert!(changes > 500 && at_once > 300, "{changes} {at_once}");
    }

    /// The tables are made with functions that can differ between machines. What is kept of them
    /// must not.
    #[test]
    fn the_tables_are_the_same_on_every_machine() {
        let hash = |values: &mut dyn Iterator<Item = u16>| {
            values.fold(0xCBF2_9CE4_8422_2325_u64, |h, v| {
                (h ^ u64::from(v)).wrapping_mul(0x0100_0000_01B3)
            })
        };
        assert_eq!(hash(&mut (0..512).map(phase_to_attenuation)), 323504688639208925);
        assert_eq!(hash(&mut (0..0x400).map(attenuation_to_amplitude)), 8681895550828762171);
    }

    /// Clocks the chip cycle by cycle, with each channel's exact sample.
    fn tick_exactly(chip: &mut Ym2612, ticks: u32) {
        for _ in 0..ticks {
            chip.busy_cycles_remaining = chip.busy_cycles_remaining.saturating_sub(1);
            chip.sample_divider -= 1;
            if chip.sample_divider != 0 {
                continue;
            }
            chip.sample_divider = FM_SAMPLE_DIVIDER;
            chip.lfo.tick();
            chip.timer_b.tick();
            let effect = chip.timer_a.tick();
            if chip.csm_enabled && effect == TimerTickEffect::Overflowed {
                for operator in &mut chip.channels[2].operators {
                    if !operator.envelope.is_key_on() {
                        operator.key_on_or_off(true);
                        operator.key_on_or_off(false);
                    }
                }
            }
            let mut sums = (0, 0);
            for (i, channel) in chip.channels.iter_mut().enumerate() {
                channel.clock(chip.lfo.counter(), QUANTIZATION_MASK);
                let sample = if i == 5 && chip.dac_channel_enabled {
                    (i16::from(chip.dac_channel_sample) - 128) << 6
                } else {
                    channel.current_output
                };
                sums.0 += i32::from(Ym2612::apply_panning(sample, channel.l_output, true));
                sums.1 += i32::from(Ym2612::apply_panning(sample, channel.r_output, true));
            }
            chip.output_samples.push(sums);
        }
    }

    fn state(chip: &mut Ym2612) -> Vec<u8> {
        let mut io = StateIo::save();
        chip.state(&mut io);
        io.into_bytes()
    }

    #[test]
    fn many_samples_at_once_are_the_same_as_each_cycle() {
        let mut seed = 1_u64;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            ((seed >> 33) as u32) % below
        };
        // Writes are rare in some rounds, so that long blocks and envelopes to their end are there
        for round in 0..150 {
            let (mut exact, mut fast) = (Ym2612::new(), Ym2612::new());
            let ssg = round % 5 == 0;
            let longest = [60, 600, 6_000, 60_000][round % 4];
            let mut samples = 0;
            while samples < 12_000 {
                for _ in 0..random(12) {
                    let register = match random(12) {
                        0..=3 => 0x28,
                        4 => [0x22, 0x24, 0x25, 0x26, 0x27, 0x2A, 0x2B][random(7) as usize],
                        5..=6 => 0xA0 + random(0x18),
                        _ => 0x30 + random(0x60),
                    } as u8;
                    let value = match (register, random(4)) {
                        // Key on for most, and slow rates, quiet operators and no SSG-EG at times
                        (0x28, 1..) => 0xF0 | random(8) as u8,
                        (0x50..=0x8F, 0) => random(8) as u8,
                        (0x90..=0x9F, _) if !ssg => random(8) as u8,
                        _ => random(256) as u8,
                    };
                    let second = random(2) == 1 && register >= 0x30;
                    for chip in [&mut exact, &mut fast] {
                        if second {
                            chip.write_address_2(register);
                        } else {
                            chip.write_address_1(register);
                        }
                        chip.write_data(value);
                    }
                }
                let ticks = random(longest);
                samples += ticks / u32::from(FM_SAMPLE_DIVIDER);
                tick_exactly(&mut exact, ticks);
                fast.tick(ticks);
                assert_eq!(exact.read_register(), fast.read_register());
                match random(40) {
                    0 => assert!(state(&mut exact) == state(&mut fast), "round {round}"),
                    1 => {
                        exact.reset();
                        fast.reset();
                    }
                    2..=8 => {
                        let exact = mem::take(&mut exact.output_samples);
                        let fast: Vec<_> = fast.drain_output_samples().collect();
                        assert!(exact == fast, "round {round}");
                    }
                    _ => {}
                }
            }
            assert!(state(&mut exact) == state(&mut fast), "round {round}");
        }
    }
}
