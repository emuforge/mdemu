//! SN76489 PSG (programmable sound generator)

use forge_state::{StateIo, Stateful};
use md_bits::GetBit;
use std::{array, cmp};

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

    fn clock(&mut self) {
        self.counter = self.counter.saturating_sub(1);
        if self.counter == 0 {
            // Tone of 0 functions as 1, where the output inverts every PSG clock
            self.counter = cmp::max(self.tone, 1);
            self.current_output = self.current_output.invert();
        }
    }

    fn sample(self, volume_table: &[f64; 16]) -> f64 {
        f64::from(self.current_output) * volume_table[self.attenuation as usize]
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

    fn sample(&self, volume_table: &[f64; 16]) -> f64 {
        f64::from(self.current_lfsr_output) * volume_table[self.attenuation as usize]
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sn76489TickEffect {
    None,
    Clocked,
}

#[derive(Debug, Clone)]
pub struct Sn76489 {
    square_wave_channels: [SquareWaveGenerator; 3],
    noise_channel: NoiseGenerator,
    latched_register: Register,
    divider: u8,
}

forge_state::state_struct!(Sn76489 {
    square_wave_channels,
    noise_channel,
    latched_register,
    divider
});

const SN76489_DIVIDER: u8 = 16;

impl Sn76489 {
    pub fn new() -> Self {
        Self {
            square_wave_channels: array::from_fn(|_| SquareWaveGenerator::new()),
            noise_channel: NoiseGenerator::new(),
            latched_register: Register::Tone0,
            divider: SN76489_DIVIDER,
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
        if value.bit(7) {
            // LATCH/DATA byte
            self.latched_register = Register::from_latch_byte(value);
            self.write_register_low_bits(value);
        } else {
            // DATA byte
            self.write_register_high_bits(value);
        }
    }

    #[inline]
    pub fn tick(&mut self) -> Sn76489TickEffect {
        self.divider -= 1;
        if self.divider == 0 {
            self.divider = SN76489_DIVIDER;

            for channel in &mut self.square_wave_channels {
                channel.clock();
            }
            self.noise_channel.clock(self.square_wave_channels[2].tone);

            Sn76489TickEffect::Clocked
        } else {
            Sn76489TickEffect::None
        }
    }

    /// Runs for these cycles, and stops after one that makes a sample. Says whether it did. What is
    /// left of the cycles stays. Nothing happens in the cycles between two samples.
    #[inline]
    pub fn run_to_sample(&mut self, cycles: &mut u32) -> bool {
        let before = u32::from(self.divider) - 1;
        if *cycles <= before {
            self.divider -= *cycles as u8;
            *cycles = 0;
            return false;
        }
        *cycles -= before + 1;
        self.divider = 1;
        self.tick() == Sn76489TickEffect::Clocked
    }

    /// Whether its values fit the chip's registers.
    pub fn is_sane(&self) -> bool {
        (1..=SN76489_DIVIDER).contains(&self.divider)
            && self.noise_channel.attenuation < 16
            && self.square_wave_channels.iter().all(|c| c.tone < 0x400 && c.attenuation < 16)
    }

    /// All four channels together, from 0 to 1.
    pub fn sample(&self) -> f64 {
        let volumes = &ATTENUATION_TO_VOLUME;
        let [a, b, c] = self.square_wave_channels.map(|channel| channel.sample(volumes));
        (a + b + c + self.noise_channel.sample(volumes)) / 4.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_to_each_sample_is_the_same_as_each_cycle() {
        let mut each = Sn76489::new();
        for value in [0x81, 0x00, 0x90, 0xA5, 0x03, 0xB3, 0xCF, 0x3F, 0xD6, 0xE7, 0xF1] {
            each.write(value);
        }
        let mut all = each.clone();
        for n in 0..20_000_u32 {
            let mut cycles = n * 7 % 83;
            let mut samples = Vec::new();
            for _ in 0..cycles {
                if each.tick() == Sn76489TickEffect::Clocked {
                    samples.push(each.sample());
                }
            }
            let mut other = Vec::new();
            while all.run_to_sample(&mut cycles) {
                other.push(all.sample());
            }
            assert_eq!((samples, cycles), (other, 0));
            assert_eq!(format!("{each:?}"), format!("{all:?}"));
        }
    }
}
