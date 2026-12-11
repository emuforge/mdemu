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

/// What the same filter remembers of the left and right side.
struct BothSides {
    input: [f64; 2],
    output: [f64; 2],
}

impl BothSides {
    #[inline]
    fn next(&mut self, numbers: &Numbers, input: [f64; 2]) -> [f64; 2] {
        self.output = [0, 1].map(|side| {
            let output = numbers.now * input[side] + numbers.before * self.input[side]
                - numbers.output * self.output[side];
            // Nothing that can be heard, and much slower to work with
            if output.abs() < 1e-30 { 0.0 } else { output }
        });
        self.input = input;
        self.output
    }

    fn side(&self, side: usize) -> Filter {
        Filter { input: self.input[side], output: self.output[side] }
    }
}

#[derive(Clone, Debug)]
pub struct Mixer {
    numbers: [Numbers; 2],
    /// Samples that still wait for the other chip.
    psg: Vec<f64>,
    ym2612: Vec<(i32, i32)>,
    /// How many parts of the first of the PSG's samples are left.
    psg_parts: u8,
    filters: [[Filter; 2]; 2],
    /// Left and right in turn, since the frame began.
    output: Vec<i16>,
    /// Optional FM volume scale (default `1.0` = 100%, skipped from savestates).
    fm_scale: f64,
    /// Optional PSG volume scale (default `1.0` = 100%, skipped from savestates).
    psg_scale: f64,
}

forge_state::state_struct!(
    Mixer { psg, ym2612, psg_parts, filters, output }
    skip { numbers, fm_scale, psg_scale }
);

impl Mixer {
    pub fn new(timing: TimingMode) -> Self {
        let numbers = match timing {
            TimingMode::Ntsc => NTSC,
            TimingMode::Pal => PAL,
        };
        Self {
            numbers,
            psg: Vec::with_capacity(4608),
            ym2612: Vec::with_capacity(1152),
            psg_parts: PSG_PARTS,
            filters: Default::default(),
            output: Vec::with_capacity(2400),
            fm_scale: 1.0,
            psg_scale: 1.0,
        }
    }

    /// Sets FM and PSG mix percentages (100 = stock hardware balance).
    pub fn set_channel_volumes(&mut self, fm_percent: u16, psg_percent: u16) {
        self.fm_scale = f64::from(fm_percent) / 100.0;
        self.psg_scale = f64::from(psg_percent) / 100.0;
    }

    pub fn start_frame(&mut self) {
        self.output.clear();
    }

    pub fn output(&self) -> &[i16] {
        &self.output
    }

    pub fn push_psg(&mut self, samples: impl IntoIterator<Item = f64>) {
        self.psg.extend(samples);
    }

    pub fn push_ym2612(&mut self, samples: impl IntoIterator<Item = (i32, i32)>) {
        self.ym2612.extend(samples);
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
        // As many as all have. None is taken before all are there, or one would go ahead of the
        // others
        let psg_parts = (self.psg.len() * usize::from(PSG_PARTS))
            .saturating_sub(usize::from(PSG_PARTS - self.psg_parts));
        let count = [
            Some(self.ym2612.len()),
            Some(psg_parts / usize::from(YM2612_PARTS)),
            pwm.as_ref().map(|pwm| pwm.ready()),
            disc.as_ref().map(|disc| disc.ready()),
        ];
        let count = count.into_iter().flatten().min().unwrap_or(0);

        let mut psg = PsgMeans { samples: &self.psg, at: 0, parts: self.psg_parts };
        // Both sides at once, each with its own numbers
        let [mut high, mut low] = self.filters_by_kind();
        let custom_vol = self.fm_scale != 1.0 || self.psg_scale != 1.0;
        for &(left, right) in &self.ym2612[..count] {
            let pwm = pwm.as_mut().and_then(|pwm| pwm.pop()).unwrap_or_default();
            let disc = disc.as_mut().and_then(|disc| disc.pop()).unwrap_or_default();
            let psg = psg.next() * PSG_VOLUME;
            let ym2612 = [f64::from(left), f64::from(right)];
            let mixed = if custom_vol {
                let psg_scaled = psg * self.psg_scale;
                [0, 1].map(|side| {
                    (ym2612[side] / YM2612_MAX) * self.fm_scale
                        + psg_scaled
                        + pwm[side] * PWM_VOLUME
                })
            } else {
                [0, 1].map(|side| ym2612[side] / YM2612_MAX + psg + pwm[side] * PWM_VOLUME)
            };
            let filtered = low.next(&self.numbers[1], high.next(&self.numbers[0], mixed));
            // The Mega CD's sound does not go through the console's filters
            self.output.extend([0, 1].map(|side| to_i16(filtered[side] + disc[side])));
        }
        let PsgMeans { at, parts, .. } = psg;
        self.psg_parts = parts;
        self.psg.drain(..at);
        self.ym2612.drain(..count);
        for (side, filters) in self.filters.iter_mut().enumerate() {
            *filters = [high.side(side), low.side(side)];
        }
    }

    /// The high passes of both sides, and their low passes.
    fn filters_by_kind(&self) -> [BothSides; 2] {
        [0, 1].map(|kind| BothSides {
            input: [0, 1].map(|side| self.filters[side][kind].input),
            output: [0, 1].map(|side| self.filters[side][kind].output),
        })
    }
}

/// From -1 to 1 to 16 bits. Halves are rounded away from zero, as `f64::round` does it. That is a
/// call where the CPU may not have an instruction for it. Adding the number just below a half
/// and leaving out the fraction gives the same for these values: a test compares them.
#[inline]
fn to_i16(value: f64) -> i16 {
    const BELOW_HALF: f64 = 0.5_f64.next_down();
    let value = value.clamp(-1.0, 1.0) * 32767.0;
    (value + BELOW_HALF.copysign(value)) as i16
}

/// The PSG's samples, as means for the YM2612's rate.
struct PsgMeans<'a> {
    samples: &'a [f64],
    at: usize,
    /// How many parts of the first sample are left.
    parts: u8,
}

impl PsgMeans<'_> {
    /// The PSG's mean over the time of one of the YM2612's samples. It always has parts of five
    /// of the PSG's: 1 to 5 of the first, all of three others, and the rest of the 21 of the
    /// last.
    #[inline]
    fn next(&mut self) -> f64 {
        const WHOLE: f64 = PSG_PARTS as f64;
        let Some(&[a, b, c, d, e]) = self.samples.get(self.at..self.at + 5) else { return 0.0 };
        let first = f64::from(self.parts);
        // Their order counts
        let sum = a * first + b * WHOLE + c * WHOLE + d * WHOLE + e * (WHOLE + 1.0 - first);
        if self.parts == 1 {
            self.at += 5;
            self.parts = PSG_PARTS;
        } else {
            self.at += 4;
            self.parts -= 1;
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
            mixer.push_ym2612([(0, 0)]);
        }
        for n in 0..21 {
            mixer.push_psg([f64::from(n)]);
            mixer.mix(None, None);
            // The samples end after 4.2, 8.4, 12.6, 16.8 and 21 of the PSG's
            assert_eq!(mixer.output().len() / 2, (n as usize + 1) * 5 / 21, "after {}", n + 1);
        }
        assert!(mixer.psg.is_empty() && mixer.psg_parts == PSG_PARTS);
    }

    #[test]
    fn a_psg_sample_counts_for_as_long_as_it_lasts() {
        let samples = [0.0, 0.0, 0.0, 0.0, 21.0, 0.0, 0.0, 0.0, 0.0];
        let mut means = PsgMeans { samples: &samples, at: 0, parts: PSG_PARTS };
        // One part of the fifth is in the first mean, and the other four are in the second
        assert_eq!((means.next(), means.next()), (1.0, 4.0));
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
                    mixer.push_ym2612([(wave * 16384, wave * 16384)]);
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

    #[test]
    fn rounding_is_the_same_as_the_standard_one() {
        let check = |value: f64| {
            let exact = (value.clamp(-1.0, 1.0) * 32767.0).round() as i16;
            assert_eq!(to_i16(value), exact, "{value:?}");
        };
        let mut seed = 1_u64;
        for half in 0..=2 * 32768 {
            // Around each number and each half, and one anywhere
            let mut value = f64::from(half) / 2.0 / 32767.0;
            (0..4).for_each(|_| value = value.next_down());
            for _ in 0..9 {
                check(value);
                check(-value);
                value = value.next_up();
            }
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            check((seed as i64) as f64 / i64::MAX as f64 * 1.1);
        }
        [0.0, -0.0, 1.0, -1.0, 1e-300, f64::MIN_POSITIVE, 1e300].into_iter().for_each(check);
        [0.5_f64, 0.5_f64.next_down(), 1.5, 32766.5].into_iter().for_each(|exact| {
            for value in [exact, -exact] {
                assert_eq!((value + 0.5_f64.next_down().copysign(value)).trunc(), value.round());
            }
        });
    }

    /// One side's filter, a sample at a time.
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

    /// Makes a sample at a time, from the first samples of both chips.
    fn mix_exactly(mixer: &mut Mixer) {
        while !mixer.ym2612.is_empty() {
            let ready = mixer.psg.len() * usize::from(PSG_PARTS)
                - usize::from(if mixer.psg.is_empty() { 0 } else { PSG_PARTS - mixer.psg_parts });
            if ready < usize::from(YM2612_PARTS) {
                return;
            }
            let (mut left, mut sum) = (YM2612_PARTS, 0.0);
            while left > 0 {
                let parts = left.min(mixer.psg_parts);
                sum += mixer.psg[0] * f64::from(parts);
                left -= parts;
                mixer.psg_parts -= parts;
                if mixer.psg_parts == 0 {
                    mixer.psg_parts = PSG_PARTS;
                    mixer.psg.remove(0);
                }
            }
            let psg = sum / f64::from(YM2612_PARTS) * PSG_VOLUME;
            let (left, right) = mixer.ym2612.remove(0);
            for (side, sample) in [left, right].into_iter().enumerate() {
                let [high, low] = &mut mixer.filters[side];
                let mixed = f64::from(sample) / YM2612_MAX + psg;
                let filtered = low.next(&mixer.numbers[1], high.next(&mixer.numbers[0], mixed));
                mixer.output.push((filtered.clamp(-1.0, 1.0) * 32767.0).round() as i16);
            }
        }
    }

    #[test]
    fn many_samples_at_once_are_mixed_as_one_at_a_time() {
        let mut seed = 1_u64;
        let mut random = |below: u32| {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            ((seed >> 33) as u32) % below
        };
        for timing in [TimingMode::Ntsc, TimingMode::Pal] {
            let (mut exact, mut fast) = (Mixer::new(timing), Mixer::new(timing));
            for round in 0..3_000 {
                // Loud, quiet and silent at times, and either chip can be ahead
                let size = [98_304, 1_000, 1, 0][round / 100 % 4];
                let psg: Vec<f64> = (0..random(90))
                    .map(|_| if size == 0 { 0.0 } else { f64::from(random(1 << 20)) / 1048576.0 })
                    .collect();
                let mut side = || random(size + 1) as i32 - (size / 2) as i32;
                let ym2612: Vec<_> = (0..round % 21).map(|_| (side(), side())).collect();
                for mixer in [&mut exact, &mut fast] {
                    mixer.push_psg(psg.iter().copied());
                    mixer.push_ym2612(ym2612.iter().copied());
                }
                mix_exactly(&mut exact);
                fast.mix(None, None);
                if round % 50 == 0 {
                    assert!(exact.output.len() > 500 || round == 0);
                    assert_eq!(format!("{exact:?}"), format!("{fast:?}"));
                    exact.start_frame();
                    fast.start_frame();
                    // What is left over grows otherwise
                    let left = exact.psg.len().min(5);
                    exact.psg.truncate(left);
                    fast.psg.truncate(left);
                }
            }
        }
    }
}
