//! Many samples of one channel at once, with the same result as one at a time.
//!
//! Between two changes of an envelope or of the LFO, an operator only has a phase that grows by
//! the same each time, a level that stays, and its last two outputs. So those changes are found
//! ahead, and the samples between them need nothing else. A channel that uses SSG-EG can change
//! its envelopes and phases at any sample, and goes one at a time.

use crate::ym2612::{
    FmChannel, Moment, OPERATOR_OUTPUT_MAX, OPERATOR_OUTPUT_MIN, QUANTIZATION_MASK, Tables,
};

/// An operator with this level or more puts out 0, whatever its phase is. Its amplitude is a
/// number of 13 bits, and the level moves that down by 13 bits or more.
const SILENT: u32 = 13 << 8;

/// Each sample needs outputs that are at most this many samples old, apart from the first
/// operator's feedback: 4 needs 3, which can need the sample before of 2, and that needs 1. The
/// state has the outputs of the last two samples.
const WARM_UP: usize = 3;

/// Whether an operator can be heard itself, and does not only change others.
const fn is_carrier(algorithm: u8, operator: usize) -> bool {
    match algorithm {
        0..=3 => operator == 3,
        4 => operator == 1 || operator == 3,
        5 | 6 => operator != 0,
        _ => true,
    }
}

/// What the four operators need for a sample.
struct Voice {
    phase: [u32; 4],
    increment: [u32; 4],
    /// The attenuation by the envelope and the LFO, 4.8 bits.
    level: [u32; 4],
    output: [i32; 4],
    last_output: [i32; 4],
    feedback_shift: u32,
    /// 0 without feedback, and otherwise all bits.
    feedback_mask: i32,
}

/// An operator's output. The same as in `FmOperator::sample_clock`: a shift of 13 bits or more
/// gives 0, and it is never more than 24, as the sine's attenuation is below 0x900 and the level
/// below 0x1000.
#[inline(always)]
fn wave(tables: &Tables, phase: u32, modulation: i32, level: u32) -> i32 {
    let phase = (phase >> 10).wrapping_add_signed(modulation);
    let attenuation = u32::from(tables.log_sine[(phase & 0x1FF) as usize]) + level;
    let amplitude = (u32::from(tables.pow2[(attenuation & 0xFF) as usize]) << 2)
        .wrapping_shr(attenuation >> 8) as i32;
    let sign = -((phase >> 9 & 1) as i32);
    (amplitude ^ sign) - sign
}

impl Voice {
    #[inline(always)]
    fn feedback(&self, output: i32, last_output: i32) -> i32 {
        ((output + last_output) >> self.feedback_shift) & self.feedback_mask
    }

    /// Makes samples while all levels and increments stay the same. `FmChannel::generate_sample`
    /// says what each algorithm does.
    #[inline(never)]
    fn run<const ALGORITHM: u8>(&mut self, tables: &Tables, samples: &mut [i16]) {
        let mask = i32::from(QUANTIZATION_MASK);
        let (low, high) =
            (i32::from(OPERATOR_OUTPUT_MIN) & mask, i32::from(OPERATOR_OUTPUT_MAX) & mask);
        let [mut p1, mut p2, mut p3, mut p4] = self.phase;
        let [i1, i2, i3, i4] = self.increment;
        let [l1, l2, l3, l4] = self.level;
        let [mut o1, mut o2, mut o3, mut o4] = self.output;
        let mut last = self.last_output;
        for sample in samples {
            p1 = p1.wrapping_add(i1);
            p2 = p2.wrapping_add(i2);
            p3 = p3.wrapping_add(i3);
            p4 = p4.wrapping_add(i4);
            let m1 = wave(tables, p1, self.feedback(o1, last[0]), l1);
            let m2 = match ALGORITHM {
                0 | 3 | 4 | 5 | 6 => m1 >> 1,
                _ => 0,
            };
            let m3 = match ALGORITHM {
                0 | 2 => o2 >> 1,
                1 => (o1 + o2) >> 1,
                5 => o1 >> 1,
                _ => 0,
            };
            let n2 = wave(tables, p2, m2, l2);
            let n3 = wave(tables, p3, m3, l3);
            let m4 = match ALGORITHM {
                0 | 1 | 4 => n3 >> 1,
                2 => (m1 + n3) >> 1,
                3 => (o2 + n3) >> 1,
                5 => m1 >> 1,
                _ => 0,
            };
            let n4 = wave(tables, p4, m4, l4);
            last = [o1, o2, o3, o4];
            (o1, o2, o3, o4) = (m1, n2, n3, n4);
            let sum = match ALGORITHM {
                0..=3 => o4 & mask,
                4 => ((o2 & mask) + (o4 & mask)).clamp(low, high),
                5 | 6 => ((o2 & mask) + (o3 & mask) + (o4 & mask)).clamp(low, high),
                _ => ((o1 & mask) + (o2 & mask) + (o3 & mask) + (o4 & mask)).clamp(low, high),
            };
            *sample = sum as i16;
        }
        self.phase = [p1, p2, p3, p4];
        self.output = [o1, o2, o3, o4];
        self.last_output = last;
    }

    /// The same when nobody hears the samples. Only what can be seen later is made. All others
    /// but the first operator's feedback are 0 or depend on the last few samples alone.
    fn run_unheard<const ALGORITHM: u8>(&mut self, tables: &Tables, samples: &mut [i16]) {
        let skipped = samples.len().saturating_sub(WARM_UP);
        if skipped < 2 {
            return self.run::<ALGORITHM>(tables, samples);
        }
        let mut first = self.phase[0];
        if self.level[0] >= SILENT {
            (self.output[0], self.last_output[0]) = (0, 0);
        } else if self.feedback_mask != 0 {
            let (mut output, mut last) = (self.output[0], self.last_output[0]);
            for _ in 0..skipped {
                first = first.wrapping_add(self.increment[0]);
                let modulation = self.feedback(output, last);
                last = output;
                output = wave(tables, first, modulation, self.level[0]);
            }
            (self.output[0], self.last_output[0]) = (output, last);
        }
        for (phase, increment) in self.phase.iter_mut().zip(self.increment) {
            *phase = phase.wrapping_add(increment.wrapping_mul(skipped as u32));
        }
        samples[..skipped].fill(0);
        self.run::<ALGORITHM>(tables, &mut samples[skipped..]);
    }
}

impl FmChannel {
    /// Makes a sample for each of these moments. Those that are not heard can be wrong, apart from
    /// what they change in the channel.
    pub(super) fn run(&mut self, moments: &[Moment], heard: bool, samples: &mut [i16]) {
        if moments.is_empty() {
            return;
        }
        if self.operators.iter().any(|operator| operator.envelope.ssg_enabled) {
            for (moment, sample) in moments.iter().zip(samples) {
                self.clock(moment.lfo, QUANTIZATION_MASK);
                *sample = self.current_output;
            }
            return;
        }
        match self.algorithm {
            0 => self.run_with::<0>(moments, heard, samples),
            1 => self.run_with::<1>(moments, heard, samples),
            2 => self.run_with::<2>(moments, heard, samples),
            3 => self.run_with::<3>(moments, heard, samples),
            4 => self.run_with::<4>(moments, heard, samples),
            5 => self.run_with::<5>(moments, heard, samples),
            6 => self.run_with::<6>(moments, heard, samples),
            7 => self.run_with::<7>(moments, heard, samples),
            _ => panic!("invalid algorithm: {}", self.algorithm),
        }
    }

    fn run_with<const ALGORITHM: u8>(
        &mut self,
        moments: &[Moment],
        heard: bool,
        samples: &mut [i16],
    ) {
        let tables = Tables::get();
        let end = moments.len();
        let uses_lfo = self.fm_sensitivity != 0
            || (self.am_sensitivity != 0 && self.operators.iter().any(|op| op.am_enabled));
        let mut voice = Voice {
            phase: [0, 1, 2, 3].map(|i| self.operators[i].phase.counter),
            increment: [0; 4],
            level: [0; 4],
            output: [0, 1, 2, 3].map(|i| self.operators[i].current_output.into()),
            last_output: [0, 1, 2, 3].map(|i| self.operators[i].last_output.into()),
            feedback_shift: 10 - u32::from(self.feedback_level),
            feedback_mask: if self.feedback_level == 0 { 0 } else { -1 },
        };
        // The first sample that each envelope does not have yet, and the first that can change it
        let mut clocked = [0; 4];
        let mut change = [0, 1, 2, 3].map(|i| self.operators[i].envelope.quiet_samples());
        // Where the LFO's value changes
        let mut lfo_change = 0;
        let mut at = 0;
        while at < end {
            let mut next = end;
            let lfo_changed = at == lfo_change;
            let lfo_counter = moments[at].lfo;
            if lfo_changed {
                lfo_change = if uses_lfo {
                    let same = moments[at..].iter().take_while(|m| m.lfo == lfo_counter).count();
                    at + same
                } else {
                    end
                };
            }
            next = next.min(lfo_change);
            for (i, operator) in self.operators.iter_mut().enumerate() {
                let envelope = &mut operator.envelope;
                let clock = at == change[i];
                if clock {
                    envelope.pass_quiet_samples(at - clocked[i]);
                    envelope.clock(&mut operator.phase);
                    clocked[i] = at + 1;
                    change[i] = at + 1 + envelope.quiet_samples();
                }
                if clock || lfo_changed {
                    let am = if operator.am_enabled { self.am_sensitivity } else { 0 };
                    voice.level[i] = u32::from(envelope.attenuation_with_lfo(lfo_counter, am)) << 2;
                }
                if lfo_changed {
                    voice.increment[i] =
                        operator.phase.compute_phase_increment(lfo_counter, self.fm_sensitivity);
                }
                next = next.min(change[i]);
            }
            let samples = &mut samples[at..next];
            let silent = (0..4).all(|i| !is_carrier(ALGORITHM, i) || voice.level[i] >= SILENT);
            if silent || !heard {
                voice.run_unheard::<ALGORITHM>(tables, samples);
            } else {
                voice.run::<ALGORITHM>(tables, samples);
            }
            at = next;
        }
        for (i, operator) in self.operators.iter_mut().enumerate() {
            operator.envelope.pass_quiet_samples(end - clocked[i]);
            operator.phase.set_counter(voice.phase[i]);
            operator.current_output = voice.output[i] as i16;
            operator.last_output = voice.last_output[i] as i16;
            operator.lfo_counter = moments[end - 1].lfo;
            operator.am_sensitivity = self.am_sensitivity;
        }
        self.current_output = samples[end - 1];
    }
}
