//! SN76489 PSG (programmable sound generator)

use forge_state::{StateIo, Stateful};
use md_bits::GetBit;
use std::{array, cmp, iter, mem};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WaveOutput {
    Negative = 0,
    Positive = 1,
}

forge_state::state_enum!(WaveOutput { Negative, Positive });

impl WaveOutput {
    fn invert(self) -> Self {
        match self {
            Self::Negative => Self::Positive,
            Self::Positive => Self::Negative,
        }
    }
}

impl From<WaveOutput> for f64 {
    fn from(value: WaveOutput) -> Self {
        match value {
            WaveOutput::Negative => 0.0,
            WaveOutput::Positive => 1.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct SquareWaveGenerator {
    counter: u16,
    current_output: WaveOutput,
    tone: u16,
    attenuation: u8,
}

forge_state::state_struct!(SquareWaveGenerator { counter, current_output, tone, attenuation });

// Each step up in attenuation decreases volume by 2dB, except for the step up to 15 which silences
// A delta of -2dB is equal to a multiplier of 10^(-1/10) ~= 0.7943
const ATTENUATION_TO_VOLUME: [f64; 16] = [
    1.0,
    0.7943282347242815,
    0.6309573444801932,
    0.5011872336272722,
    0.3981071705534972,
    0.3162277660168379,
    0.25118864315095796,
    0.19952623149688792,
    0.15848931924611132,
    0.1258925411794167,
    0.09999999999999998,
    0.07943282347242814,
    0.06309573444801932,
    0.05011872336272722,
    0.03981071705534972,
    0.0,
];

impl SquareWaveGenerator {
    fn new() -> Self {
        Self { counter: 1, current_output: WaveOutput::Negative, tone: 0, attenuation: 0x0F }
    }

    fn update_tone_low_bits(&mut self, data: u8) {
        self.tone = (self.tone & 0xFFF0) | u16::from(data & 0x0F);
    }

    fn update_tone_high_bits(&mut self, data: u8) {
        self.tone = (self.tone & 0x000F) | (u16::from(data & 0x3F) << 4);
    }

    /// The same as this many clocks.
    fn pass(&mut self, clocks: usize) {
        // 0 is 1 here, as both change the output with the next clock
        let first = usize::from(cmp::max(self.counter, 1));
        if clocks < first {
            self.counter -= clocks as u16;
            return;
        }
        let period = usize::from(cmp::max(self.tone, 1));
        let after = clocks - first;
        self.counter = (period - after % period) as u16;
        if (after / period).is_multiple_of(2) {
            self.current_output = self.current_output.invert();
        }
    }

    fn clock(&mut self) {
        self.counter = self.counter.saturating_sub(1);
        if self.counter == 0 {
            // Tone of 0 functions as 1, where the output inverts every PSG clock
            self.counter = cmp::max(self.tone, 1);
            self.current_output = self.current_output.invert();
        }
    }

    fn volume(self) -> f64 {
        ATTENUATION_TO_VOLUME[self.attenuation as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseMode {
    Periodic,
    White,
}

forge_state::state_enum!(NoiseMode { Periodic, White });

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoiseReload {
    Value(u16),
    Tone2,
}

impl NoiseReload {
    fn from_noise_register(value: u8) -> Self {
        match value & 0x03 {
            0x00 => Self::Value(0x10),
            0x01 => Self::Value(0x20),
            0x02 => Self::Value(0x40),
            0x03 => Self::Tone2,
            _ => unreachable!("value & 0x03 is always <= 0x03"),
        }
    }

    fn value(self, tone2: u16) -> u16 {
        match self {
            Self::Value(value) => value,
            Self::Tone2 => tone2,
        }
    }
}

impl Stateful for NoiseReload {
    fn state(&mut self, io: &mut StateIo) {
        // Three speeds of its own, or that of the third tone, as in the register.
        let mut bits = match self {
            Self::Value(0x10) => 0u8,
            Self::Value(0x20) => 1,
            Self::Value(_) => 2,
            Self::Tone2 => 3,
        };
        bits.state(io);
        if io.loading() {
            *self = Self::from_noise_register(bits);
        }
    }
}

#[derive(Debug, Clone)]
struct NoiseGenerator {
    counter: u16,
    current_counter_output: WaveOutput,
    counter_reload: NoiseReload,
    lfsr: u16,
    current_lfsr_output: WaveOutput,
    noise_type: NoiseMode,
    attenuation: u8,
}

forge_state::state_struct!(NoiseGenerator {
    counter,
    current_counter_output,
    counter_reload,
    lfsr,
    current_lfsr_output,
    noise_type,
    attenuation
});

const INITIAL_LFSR: u16 = 0x8000;

impl NoiseGenerator {
    fn new() -> Self {
        Self {
            counter: 0,
            current_counter_output: WaveOutput::Negative,
            counter_reload: NoiseReload::from_noise_register(0x00),
            lfsr: INITIAL_LFSR,
            current_lfsr_output: WaveOutput::Negative,
            noise_type: NoiseMode::Periodic,
            attenuation: 0x0F,
        }
    }

    fn shift_lfsr(&mut self) {
        self.current_lfsr_output =
            if self.lfsr.bit(0) { WaveOutput::Positive } else { WaveOutput::Negative };

        let input_bit = match self.noise_type {
            NoiseMode::Periodic => self.lfsr.bit(0),
            NoiseMode::White => self.lfsr.bit(0) ^ self.lfsr.bit(3),
        };

        self.lfsr = (self.lfsr >> 1) | (u16::from(input_bit) << 15);
    }

    fn write_data(&mut self, data: u8) {
        self.counter_reload = NoiseReload::from_noise_register(data);
        self.noise_type = if data.bit(2) { NoiseMode::White } else { NoiseMode::Periodic };

        self.lfsr = INITIAL_LFSR;
    }

    fn clock(&mut self, tone2: u16) {
        self.counter = self.counter.saturating_sub(1);
        if self.counter != 0 {
            return;
        }

        self.counter = self.counter_reload.value(tone2);
        self.current_counter_output = self.current_counter_output.invert();
        if self.current_counter_output == WaveOutput::Positive {
            self.shift_lfsr();
        }
    }

    /// The same as this many clocks.
    fn pass(&mut self, mut clocks: usize, tone2: u16) {
        while clocks != 0 {
            let quiet = usize::from(self.counter.saturating_sub(1)).min(clocks);
            self.counter -= quiet as u16;
            clocks -= quiet;
            if clocks != 0 {
                self.clock(tone2);
                clocks -= 1;
            }
        }
    }

    fn volume(&self) -> f64 {
        ATTENUATION_TO_VOLUME[self.attenuation as usize]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Register {
    Tone0,
    Tone1,
    Tone2,
    Noise,
    Volume0,
    Volume1,
    Volume2,
    Volume3,
}

forge_state::state_enum!(Register {
    Tone0,
    Tone1,
    Tone2,
    Noise,
    Volume0,
    Volume1,
    Volume2,
    Volume3
});

impl Register {
    fn from_latch_byte(value: u8) -> Self {
        match value & 0x70 {
            0x00 => Self::Tone0,
            0x10 => Self::Volume0,
            0x20 => Self::Tone1,
            0x30 => Self::Volume1,
            0x40 => Self::Tone2,
            0x50 => Self::Volume2,
            0x60 => Self::Noise,
            0x70 => Self::Volume3,
            _ => unreachable!("value & 0x70 is always one of the above values"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Sn76489 {
    square_wave_channels: [SquareWaveGenerator; 3],
    noise_channel: NoiseGenerator,
    latched_register: Register,
    divider: u8,
    /// Cycles that have passed, and for which nothing was done yet. Only a write can change what
    /// happens in them.
    waiting_cycles: u32,
    /// The samples that nobody took yet.
    samples: Vec<f64>,
}

impl Stateful for Sn76489 {
    fn state(&mut self, io: &mut StateIo) {
        self.make_samples();
        let Self {
            square_wave_channels,
            noise_channel,
            latched_register,
            divider,
            waiting_cycles: _,
            // They are taken at the end of each frame, and states are from there
            samples,
        } = self;
        square_wave_channels.state(io);
        noise_channel.state(io);
        latched_register.state(io);
        divider.state(io);
        if io.loading() {
            samples.clear();
        }
    }
}

/// The volume that stands for silence.
const SILENT: u8 = 0x0F;

const SN76489_DIVIDER: u8 = 16;

impl Sn76489 {
    pub fn new() -> Self {
        Self {
            square_wave_channels: array::from_fn(|_| SquareWaveGenerator::new()),
            noise_channel: NoiseGenerator::new(),
            latched_register: Register::Tone0,
            divider: SN76489_DIVIDER,
            waiting_cycles: 0,
            samples: Vec::with_capacity(4096),
        }
    }

    fn write_register_low_bits(&mut self, data: u8) {
        match self.latched_register {
            Register::Tone0 => {
                self.square_wave_channels[0].update_tone_low_bits(data);
            }
            Register::Tone1 => {
                self.square_wave_channels[1].update_tone_low_bits(data);
            }
            Register::Tone2 => {
                self.square_wave_channels[2].update_tone_low_bits(data);
            }
            Register::Noise => {
                self.noise_channel.write_data(data);
            }
            Register::Volume0 => {
                self.square_wave_channels[0].attenuation = data & 0x0F;
            }
            Register::Volume1 => {
                self.square_wave_channels[1].attenuation = data & 0x0F;
            }
            Register::Volume2 => {
                self.square_wave_channels[2].attenuation = data & 0x0F;
            }
            Register::Volume3 => {
                self.noise_channel.attenuation = data & 0x0F;
            }
        }
    }

    fn write_register_high_bits(&mut self, data: u8) {
        match self.latched_register {
            Register::Tone0 => {
                self.square_wave_channels[0].update_tone_high_bits(data);
            }
            Register::Tone1 => {
                self.square_wave_channels[1].update_tone_high_bits(data);
            }
            Register::Tone2 => {
                self.square_wave_channels[2].update_tone_high_bits(data);
            }
            _ => {
                self.write_register_low_bits(data);
            }
        }
    }

    pub fn write(&mut self, value: u8) {
        self.make_samples();
        if value.bit(7) {
            // LATCH/DATA byte
            self.latched_register = Register::from_latch_byte(value);
            self.write_register_low_bits(value);
        } else {
            // DATA byte
            self.write_register_high_bits(value);
        }
    }

    /// These cycles have passed. Their samples are made later, many at once.
    #[inline]
    pub fn pass(&mut self, cycles: u32) {
        self.waiting_cycles += cycles;
    }

    /// Takes the samples of all cycles that have passed.
    pub fn drain_samples(&mut self) -> impl Iterator<Item = f64> {
        self.make_samples();
        self.samples.drain(..)
    }

    /// Makes a sample for each 16 cycles that have passed.
    fn make_samples(&mut self) {
        let cycles = mem::take(&mut self.waiting_cycles);
        let first = u32::from(self.divider);
        if cycles < first {
            self.divider -= cycles as u8;
            return;
        }
        let divider = u32::from(SN76489_DIVIDER);
        self.divider = (divider - (cycles - first) % divider) as u8;
        self.make((1 + (cycles - first) / divider) as usize);
    }

    /// Makes this many samples. It goes from one change of a channel that can be heard to the next,
    /// as all samples between them are the same. The volumes stay, so there are only 16 different
    /// samples. A channel that cannot be heard adds 0 to each.
    fn make(&mut self, mut left: usize) {
        let values: [f64; 16] = array::from_fn(|outputs| {
            let wave = |i: u8| f64::from(u8::from(outputs.bit(i)));
            self.sample_of([0, 1, 2, 3].map(wave))
        });
        let tone2 = self.square_wave_channels[2].tone;
        let heard = self.square_wave_channels.map(|channel| channel.attenuation != SILENT);
        let noise_heard = self.noise_channel.attenuation != SILENT;
        for (channel, heard) in self.square_wave_channels.iter_mut().zip(heard) {
            if !heard {
                channel.pass(left);
            }
        }
        if !noise_heard {
            self.noise_channel.pass(left, tone2);
        }

        while left != 0 {
            let mut same = left;
            let mut outputs = 0;
            for (i, channel) in self.square_wave_channels.iter_mut().enumerate() {
                if heard[i] {
                    channel.clock();
                    same = same.min(channel.counter.into());
                    outputs |= (channel.current_output as usize) << i;
                }
            }
            if noise_heard {
                self.noise_channel.clock(tone2);
                // 0 is 1 here, as both end with the next clock
                same = same.min(cmp::max(self.noise_channel.counter, 1).into());
                outputs |= (self.noise_channel.current_lfsr_output as usize) << 3;
            }
            self.samples.extend(iter::repeat_n(values[outputs], same));
            // One of them was clocked already
            for (channel, heard) in self.square_wave_channels.iter_mut().zip(heard) {
                if heard {
                    channel.counter -= same as u16 - 1;
                }
            }
            if noise_heard {
                self.noise_channel.counter -= same as u16 - 1;
            }
            left -= same;
        }
    }

    /// Whether its values fit the chip's registers.
    pub fn is_sane(&self) -> bool {
        (1..=SN76489_DIVIDER).contains(&self.divider)
            && self.noise_channel.attenuation < 16
            && self.square_wave_channels.iter().all(|c| c.tone < 0x400 && c.attenuation < 16)
    }

    /// All four channels together, from 0 to 1, when their waves are these, each 0 or 1.
    fn sample_of(&self, [a, b, c, noise]: [f64; 4]) -> f64 {
        let [x, y, z] = self.square_wave_channels.map(|channel| channel.volume());
        (a * x + b * y + c * z + noise * self.noise_channel.volume()) / 4.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clocks the chip cycle by cycle, with a sample for each clock.
    fn tick_exactly(chip: &mut Sn76489, cycles: u32) {
        for _ in 0..cycles {
            chip.divider -= 1;
            if chip.divider != 0 {
                continue;
            }
            chip.divider = SN76489_DIVIDER;
            for channel in &mut chip.square_wave_channels {
                channel.clock();
            }
            chip.noise_channel.clock(chip.square_wave_channels[2].tone);
            let [a, b, c] = chip.square_wave_channels.map(|channel| {
                f64::from(channel.current_output)
                    * ATTENUATION_TO_VOLUME[channel.attenuation as usize]
            });
            let noise = f64::from(chip.noise_channel.current_lfsr_output)
                * ATTENUATION_TO_VOLUME[chip.noise_channel.attenuation as usize];
            chip.samples.push((a + b + c + noise) / 4.0);
        }
    }

    #[test]
    fn many_samples_at_once_are_the_same_as_each_cycle() {
        let mut seed = 1_u64;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            ((seed >> 33) as u32) % below
        };
        let (mut exact, mut fast) = (Sn76489::new(), Sn76489::new());
        for round in 0..6_000 {
            for _ in 0..random(6) {
                // Often a volume, and often silence. The tones include 0, 1 and other short ones
                let value = match random(8) {
                    0..=1 => 0x90 | random(4) << 5 | random(16),
                    2 => 0x9F | random(4) << 5,
                    3 => 0x80 | random(3) << 5 | random(2),
                    4 => random(2),
                    5 => 0xE0 | random(8),
                    _ => random(256),
                };
                exact.write(value as u8);
                fast.write(value as u8);
            }
            let cycles = random([17, 400, 60_000][round % 3]);
            tick_exactly(&mut exact, cycles);
            for part in [cycles / 3, cycles - cycles / 3] {
                fast.pass(part);
            }
            if random(3) == 0 {
                let exact = mem::take(&mut exact.samples);
                let fast: Vec<_> = fast.drain_samples().collect();
                assert_eq!(exact.len(), fast.len());
                assert!(exact.iter().zip(&fast).all(|(a, b)| a.to_bits() == b.to_bits()));
            }
            // All but the samples
            let state = |chip: &mut Sn76489| {
                let mut io = StateIo::save();
                chip.state(&mut io);
                io.into_bytes()
            };
            if random(3) == 0 {
                assert!(state(&mut exact) == state(&mut fast), "round {round}");
            }
        }
    }
}
