//! Brings the Mega CD's two kinds of sound to the mixer's rate: the disc's 44,100 samples a second,
//! and the PCM chip's 32,552.
//!
//! All three rates come from the console's master clock as whole fractions, and only whole numbers
//! keep the place between two samples. So nothing drifts, and it is the same on every machine.

use crate::video::TimingMode;
use std::collections::VecDeque;

/// How loud the disc is next to the YM2612: -7 dB, as in the base.
const CD_VOLUME: f64 = 0.44668359215096315;
/// How loud the PCM chip is: -6 dB, as in the base.
const PCM_VOLUME: f64 = 0.5011872336272722;

/// The PCM chip has a sample for each of this many cycles of the Mega CD's clock.
const PCM_CYCLES: u64 = 4 * 384;

/// A low pass of the second order at 7,973 Hz for the PCM chip, as in the base. Its numbers are
/// written here, as `tan` can differ between machines.
const LOW_PASS: [f64; 5] = [
    0.28362508499709993,
    0.5672501699941999,
    0.28362508499709993,
    -0.037318740837169614,
    0.17181908082556918,
];

/// Makes samples between others, on a curve through the four around them.
#[derive(Debug, Clone)]
struct Resampler {
    /// How far one of the mixer's samples goes, when one of these is `whole` long.
    step: u64,
    whole: u64,
    place: u64,
    last: [[f64; 2]; 4],
    ready: VecDeque<[f64; 2]>,
}

forge_state::state_struct!(Resampler { place, last, ready } skip { step, whole });

impl Resampler {
    /// Of sound that has `samples` in each `seconds`.
    fn new(samples: u64, seconds: u64, master_clock: u64) -> Self {
        Self {
            step: samples * crate::sound::CYCLES,
            whole: seconds * master_clock,
            place: 0,
            last: [[0.0; 2]; 4],
            ready: VecDeque::with_capacity(16),
        }
    }

    fn push(&mut self, sample: [f64; 2]) {
        self.last = [self.last[1], self.last[2], self.last[3], sample];
        while self.place < self.whole {
            let x = self.place as f64 / self.whole as f64;
            let side = |side: usize| {
                let [a, b, c, d] = self.last.map(|sample| sample[side]);
                let slope = 0.5 * (c - a);
                let square = a - 2.5 * b + 2.0 * c - 0.5 * d;
                let cube = 1.5 * (b - c) + 0.5 * (d - a);
                ((cube * x + square) * x + slope) * x + b
            };
            self.ready.push_back([side(0), side(1)]);
            self.place += self.step;
        }
        self.place -= self.whole;
    }

    fn is_sane(&self) -> bool {
        let small = |sample: &[f64; 2]| sample.iter().all(|value| value.abs() <= 16.0);
        self.place < self.step
            && self.ready.len() < 4096
            && self.last.iter().all(small)
            && self.ready.iter().all(small)
    }
}

/// What the filter remembers of one side.
#[derive(Debug, Clone, Default)]
struct Filter {
    input: [f64; 2],
    output: [f64; 2],
}

forge_state::state_struct!(Filter { input, output });

impl Filter {
    fn next(&mut self, input: f64) -> f64 {
        let [b0, b1, b2, a1, a2] = LOW_PASS;
        let output = b0 * input + b1 * self.input[0] + b2 * self.input[1]
            - a1 * self.output[0]
            - a2 * self.output[1];
        // Nothing that can be heard, and much slower to work with
        let output = if output.abs() < 1e-30 { 0.0 } else { output };
        self.input = [input, self.input[0]];
        self.output = [output, self.output[0]];
        output
    }
}

/// The disc's sound and the PCM chip's together.
#[derive(Debug, Clone)]
pub struct Sound {
    cd: Resampler,
    pcm: Resampler,
    filters: [Filter; 2],
}

forge_state::state_struct!(Sound { cd, pcm, filters });

impl Sound {
    pub fn new(timing: TimingMode) -> Self {
        let clock = timing.master_clock();
        Self {
            cd: Resampler::new(44_100, 1, clock),
            pcm: Resampler::new(super::MASTER_CLOCK, PCM_CYCLES, clock),
            filters: Default::default(),
        }
    }

    pub fn push_cd(&mut self, sample: [f64; 2]) {
        self.cd.push(sample);
    }

    pub fn push_pcm(&mut self, [left, right]: [f64; 2]) {
        let [a, b] = &mut self.filters;
        self.pcm.push([a.next(left), b.next(right)]);
    }

    /// Whether both are far enough for a sample.
    pub fn is_ready(&self) -> bool {
        !self.cd.ready.is_empty() && !self.pcm.ready.is_empty()
    }

    /// The next sample at the mixer's rate, when both are far enough.
    pub fn pop(&mut self) -> Option<[f64; 2]> {
        if !self.is_ready() {
            return None;
        }
        let (cd, pcm) = (self.cd.ready.pop_front()?, self.pcm.ready.pop_front()?);
        Some([0, 1].map(|side| cd[side] * CD_VOLUME + pcm[side] * PCM_VOLUME))
    }

    pub fn is_sane(&self) -> bool {
        let small = |values: &[f64; 2]| values.iter().all(|value| value.abs() <= 16.0);
        self.cd.is_sane()
            && self.pcm.is_sane()
            && self.filters.iter().all(|filter| small(&filter.input) && small(&filter.output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_second_has_as_many_samples_as_the_mixer() {
        for timing in [TimingMode::Ntsc, TimingMode::Pal] {
            let mut sound = Sound::new(timing);
            let seconds = 48;
            for _ in 0..44_100 * seconds {
                sound.push_cd([0.0; 2]);
            }
            // 32,552 and a twelfth a second
            for _ in 0..super::super::MASTER_CLOCK * seconds / PCM_CYCLES {
                sound.push_pcm([0.0; 2]);
            }
            let expected = timing.master_clock() * seconds / crate::sound::CYCLES;
            assert!(sound.cd.ready.len().abs_diff(expected as usize) <= 1);
            assert!(sound.pcm.ready.len().abs_diff(expected as usize) <= 1);
        }
    }

    #[test]
    fn a_straight_line_stays_one() {
        let mut resampler = Resampler::new(44_100, 1, TimingMode::Ntsc.master_clock());
        for n in 0..1000 {
            resampler.push([f64::from(n), -f64::from(n)]);
        }
        let values: Vec<_> = resampler.ready.iter().skip(10).collect();
        let step = resampler.step as f64 / resampler.whole as f64;
        for pair in values.windows(2) {
            assert!((pair[1][0] - pair[0][0] - step).abs() < 1e-9);
            assert!((pair[1][1] - pair[0][1] + step).abs() < 1e-9);
        }
    }
}
