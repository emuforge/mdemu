//! Puts the two sound chips together, at the YM2612's own rate.
//!
//! The YM2612 makes a sample every 1008 cycles of the master clock, and the PSG every 240. So a
//! sample of the YM2612 lasts as long as 4.2 of the PSG's, which is 21 parts of which each of the
//! PSG's has 5. Their mean over exactly that time is what goes with it.
//!
//! How loud the PSG is, and the console's filters, are as in jgenesis: a first model's low pass of
//! 3,390 Hz, and a high pass of 5 Hz, both of the first order. Their numbers are made once with
//! the bilinear transform and written here, as `tan` can differ between machines. Adding and
//! multiplying cannot. A front end changes the rate to the host's.

use crate::mega_cd;
use crate::s32x::Sound;
use crate::video::TimingMode;
use std::collections::VecDeque;

/// Master clock cycles for each sample.
pub const CYCLES: u64 = 1008;

/// How loud the PSG is next to the YM2612: -7 dB.
const PSG_VOLUME: f64 = 0.44668359215096315;
/// How loud the 32X's PWM is: -2 dB.
const PWM_VOLUME: f64 = 0.7943282347242815;
/// The largest that the YM2612's six channels add up to.
const YM2612_MAX: f64 = 49152.0;

/// How many parts of time each sample has.
const YM2612_PARTS: u8 = 21;
const PSG_PARTS: u8 = 5;

/// A filter's numbers. Those of a low pass have the same sign, and those of a high pass do not.
#[derive(Debug, Clone, Copy)]
struct Numbers {
    now: f64,
    before: f64,
    output: f64,
}

impl Numbers {
    const fn low(now: f64, output: f64) -> Self {
        Self { now, before: now, output }
    }

    const fn high(now: f64, output: f64) -> Self {
        Self { now, before: -now, output }
    }
}

const NTSC: [Numbers; 2] = [
    Numbers::high(0.9997051960585813, -0.9994103921171625),
    Numbers::low(0.16849833683676974, -0.6630033263264605),
];
const PAL: [Numbers; 2] = [
    Numbers::high(0.9997024831208208, -0.9994049662416417),
    Numbers::low(0.16982146361641273, -0.6603570727671746),
];

/// What a filter remembers.
#[derive(Debug, Clone, Copy, Default)]
struct Filter {
    input: f64,
    output: f64,
}

forge_state::state_struct!(Filter { input, output });

impl Filter {
    fn next(&mut self, numbers: &Numbers, input: f64) -> f64 {
        let output =
            numbers.now * input + numbers.before * self.input - numbers.output * self.output;
        self.input = input;
        // Nothing that can be heard, and much slower to work with
        self.output = if output.abs() < 1e-30 { 0.0 } else { output };
        self.output
    }
}

#[derive(Debug)]
pub struct Mixer {
    numbers: [Numbers; 2],
    /// Samples that still wait for the other chip.
    psg: VecDeque<f64>,
    ym2612: VecDeque<(i32, i32)>,
    /// How many parts of the first of the PSG's samples are left.
    psg_parts: u8,
    filters: [[Filter; 2]; 2],
    /// Left and right in turn, since the frame began.
    output: Vec<i16>,
}

forge_state::state_struct!(Mixer { psg, ym2612, psg_parts, filters, output } skip { numbers });

impl Mixer {
    pub fn new(timing: TimingMode) -> Self {
        let numbers = match timing {
            TimingMode::Ntsc => NTSC,
            TimingMode::Pal => PAL,
        };
        Self {
            numbers,
            psg: VecDeque::with_capacity(64),
            ym2612: VecDeque::with_capacity(16),
            psg_parts: PSG_PARTS,
            filters: Default::default(),
            output: Vec::with_capacity(2400),
        }
    }

    pub fn start_frame(&mut self) {
        self.output.clear();
    }

    pub fn output(&self) -> &[i16] {
        &self.output
    }

    pub fn push_psg(&mut self, sample: f64) {
        self.psg.push_back(sample);
    }

    pub fn push_ym2612(&mut self, sample: (i32, i32)) {
        self.ym2612.push_back(sample);
    }

    /// Whether what it holds can be what a machine that runs has.
    pub fn is_sane(&self) -> bool {
        (1..=PSG_PARTS).contains(&self.psg_parts)
            && self.psg.len() < 4096
            && self.ym2612.len() < 1024
            && self.psg.iter().all(|s| s.is_finite())
            && self.filters.iter().flatten().all(|f| f.input.is_finite() && f.output.is_finite())
    }

    /// Makes all the samples that the chips are far enough for. `pwm` is a 32X's, which has its
    /// samples at this rate too.
    pub fn mix(&mut self, mut pwm: Option<&mut Sound>, mut disc: Option<&mut mega_cd::Sound>) {
        while !self.ym2612.is_empty() {
            let ready = self.psg.len() * usize::from(PSG_PARTS)
                - usize::from(if self.psg.is_empty() { 0 } else { PSG_PARTS - self.psg_parts });
            if ready < usize::from(YM2612_PARTS) {
                return;
            }
            // None is taken before all are there, or one would go ahead of the others
            if pwm.as_ref().is_some_and(|pwm| !pwm.is_ready())
                || disc.as_ref().is_some_and(|disc| !disc.is_ready())
            {
                return;
            }
            let pwm = pwm.as_mut().and_then(|pwm| pwm.pop()).unwrap_or_default();
            let disc = disc.as_mut().and_then(|disc| disc.pop()).unwrap_or_default();
            let psg = self.psg_mean() * PSG_VOLUME;
            let Some((left, right)) = self.ym2612.pop_front() else { return };
            for (side, sample) in [left, right].into_iter().enumerate() {
                let [high, low] = &mut self.filters[side];
                let mixed = f64::from(sample) / YM2612_MAX + psg + pwm[side] * PWM_VOLUME;
                // The Mega CD's sound does not go through the console's filters
                let filtered =
                    low.next(&self.numbers[1], high.next(&self.numbers[0], mixed)) + disc[side];
                self.output.push((filtered.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            }
        }
    }

    /// The PSG's mean over the time of one of the YM2612's samples.
    fn psg_mean(&mut self) -> f64 {
        let (mut left, mut sum) = (YM2612_PARTS, 0.0);
        while left > 0 {
            let Some(&sample) = self.psg.front() else { break };
            let parts = left.min(self.psg_parts);
            sum += sample * f64::from(parts);
            left -= parts;
            self.psg_parts -= parts;
            if self.psg_parts == 0 {
                self.psg_parts = PSG_PARTS;
                self.psg.pop_front();
            }
        }
        sum / f64::from(YM2612_PARTS)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_psg_has_21_samples_for_each_5_of_the_ym2612() {
        let mut mixer = Mixer::new(TimingMode::Ntsc);
        for _ in 0..5 {
            mixer.push_ym2612((0, 0));
        }
        for n in 0..21 {
            mixer.push_psg(f64::from(n));
            mixer.mix(None, None);
            // The samples end after 4.2, 8.4, 12.6, 16.8 and 21 of the PSG's
            assert_eq!(mixer.output().len() / 2, (n as usize + 1) * 5 / 21, "after {}", n + 1);
        }
        assert!(mixer.psg.is_empty() && mixer.psg_parts == PSG_PARTS);
    }

    #[test]
    fn a_psg_sample_counts_for_as_long_as_it_lasts() {
        let mut mixer = Mixer::new(TimingMode::Ntsc);
        mixer.psg.extend([0.0, 0.0, 0.0, 0.0, 21.0, 0.0, 0.0, 0.0, 0.0]);
        // One part of the fifth is in the first mean, and the other four are in the second
        assert_eq!((mixer.psg_mean(), mixer.psg_mean()), (1.0, 4.0));
    }

    #[test]
    fn a_level_that_stays_is_filtered_out_and_a_tone_is_not() {
        for (timing, rate) in [(TimingMode::Ntsc, 53267.0), (TimingMode::Pal, 52781.0)] {
            let mut mixer = Mixer::new(timing);
            let mut loudest = |tone: f64| {
                mixer.start_frame();
                for n in 0..53267 {
                    let wave =
                        if tone == 0.0 || f64::from(n) * tone / rate % 1.0 < 0.5 { 1 } else { -1 };
                    mixer.push_ym2612((wave * 16384, wave * 16384));
                    mixer.psg.extend([0.0; 5]);
                }
                mixer.mix(None, None);
                mixer.psg.clear();
                mixer.output()[100_000..].iter().map(|s| s.unsigned_abs()).max().unwrap()
            };
            assert!(loudest(0.0) < 10);
            assert!((10_000..12_000).contains(&loudest(440.0)));
        }
    }
}
