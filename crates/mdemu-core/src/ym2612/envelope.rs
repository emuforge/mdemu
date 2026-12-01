//! YM2612 envelope generator

use crate::ym2612::{lfo, phase::PhaseGenerator};
use md_bits::GetBit;
use std::cmp;

// Envelope updates every third cycle at 53267 Hz
const ENVELOPE_DIVIDER: u8 = 3;

// The envelope cycle counter has 12 bits
const CYCLE_COUNT_MAX: usize = 0xFFF;

const SSG_ATTENUATION_THRESHOLD: u16 = 0x200;

// Attenuation is 10 bits
pub(super) const ATTENUATION_MASK: u16 = 0x03FF;
pub(super) const MAX_ATTENUATION: u16 = ATTENUATION_MASK;

// From http://gendev.spritesmind.net/forum/viewtopic.php?f=24&t=386&start=105
#[rustfmt::skip]
const ATTENUATION_INCREMENTS: &[[u8; 8]; 64] = &[
    [0,0,0,0,0,0,0,0], [0,0,0,0,0,0,0,0], [0,1,0,1,0,1,0,1], [0,1,0,1,0,1,0,1],  // 0-3
    [0,1,0,1,0,1,0,1], [0,1,0,1,0,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,0,1,1,1],  // 4-7
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 8-11
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 12-15
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 16-19
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 20-23
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 24-27
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 28-31
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 32-35
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 36-39
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 40-43
    [0,1,0,1,0,1,0,1], [0,1,0,1,1,1,0,1], [0,1,1,1,0,1,1,1], [0,1,1,1,1,1,1,1],  // 44-47
    [1,1,1,1,1,1,1,1], [1,1,1,2,1,1,1,2], [1,2,1,2,1,2,1,2], [1,2,2,2,1,2,2,2],  // 48-51
    [2,2,2,2,2,2,2,2], [2,2,2,4,2,2,2,4], [2,4,2,4,2,4,2,4], [2,4,4,4,2,4,4,4],  // 52-55
    [4,4,4,4,4,4,4,4], [4,4,4,8,4,4,4,8], [4,8,4,8,4,8,4,8], [4,8,8,8,4,8,8,8],  // 56-59
    [8,8,8,8,8,8,8,8], [8,8,8,8,8,8,8,8], [8,8,8,8,8,8,8,8], [8,8,8,8,8,8,8,8],  // 60-63
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnvelopePhase {
    Attack,
    Decay,
    Sustain,
    Release,
}

forge_state::state_enum!(EnvelopePhase { Attack, Decay, Sustain, Release });

#[derive(Debug, Clone)]
pub(super) struct EnvelopeGenerator {
    // Register values
    pub(super) attack_rate: u8,
    pub(super) decay_rate: u8,
    pub(super) sustain_rate: u8,
    pub(super) release_rate: u8,
    pub(super) total_level: u8,
    pub(super) sustain_level: u8,
    pub(super) key_scale: u8,
    // Internal state
    phase: EnvelopePhase,
    attenuation: u16,
    pub(super) key_scale_rate: u8,
    cycle_count: u16,
    divider: u8,
    pub(super) ssg_enabled: bool,
    pub(super) ssg_attack: bool,
    pub(super) ssg_alternate: bool,
    pub(super) ssg_hold: bool,
    ssg_invert_output: bool,
}

forge_state::state_struct!(EnvelopeGenerator {
    attack_rate,
    decay_rate,
    sustain_rate,
    release_rate,
    total_level,
    sustain_level,
    key_scale,
    phase,
    attenuation,
    key_scale_rate,
    cycle_count,
    divider,
    ssg_enabled,
    ssg_attack,
    ssg_alternate,
    ssg_hold,
    ssg_invert_output
});

impl EnvelopeGenerator {
    pub(super) fn new() -> Self {
        Self {
            attack_rate: 0,
            decay_rate: 0,
            sustain_rate: 0,
            release_rate: 0,
            total_level: 0,
            sustain_level: 0,
            key_scale: 0,
            phase: EnvelopePhase::Release,
            attenuation: MAX_ATTENUATION,
            key_scale_rate: 0,
            cycle_count: 1,
            divider: ENVELOPE_DIVIDER,
            ssg_enabled: false,
            ssg_attack: false,
            ssg_alternate: false,
            ssg_hold: false,
            ssg_invert_output: false,
        }
    }

    pub(super) fn is_sane(&self) -> bool {
        [self.attack_rate, self.decay_rate, self.sustain_rate, self.key_scale_rate]
            .iter()
            .all(|&rate| rate < 32)
            && self.release_rate < 16
            && self.sustain_level < 16
            && self.total_level < 128
            && self.key_scale < 4
            && self.attenuation <= MAX_ATTENUATION
            && self.cycle_count < 0x1000
            && (1..=ENVELOPE_DIVIDER).contains(&self.divider)
    }

    #[inline]
    pub(super) fn clock(&mut self, phase_generator: &mut PhaseGenerator) {
        // SSG updates on every clock if enabled
        if self.ssg_enabled {
            self.ssg_clock(phase_generator);
        }

        self.divider -= 1;
        if self.divider == 0 {
            self.divider = ENVELOPE_DIVIDER;
            self.envelope_clock();
        }
    }

    #[inline]
    fn envelope_clock(&mut self) {
        // It's been verified that actual hardware's envelope cycle counter is 12-bit and skips 0 on overflow
        self.cycle_count += 1;
        self.cycle_count = (self.cycle_count & 0xFFF) + (self.cycle_count >> 12);

        let sustain_level = self.sustain_attenuation();

        // Progress past attack phase if attenuation is at 0
        if self.phase == EnvelopePhase::Attack && self.attenuation == 0 {
            self.phase = EnvelopePhase::Decay;
        }

        // Progress past decay phase if attenuation is at or past sustain level
        if self.phase == EnvelopePhase::Decay && self.attenuation >= sustain_level {
            self.phase = EnvelopePhase::Sustain;
        }

        let rate = self.rate();
        let update_frequency_shift = 11_u8.saturating_sub(rate >> 2);
        if self.cycle_count & ((1 << update_frequency_shift) - 1) == 0 {
            let increment_idx = (self.cycle_count >> update_frequency_shift) & 7;
            let increment: u16 =
                ATTENUATION_INCREMENTS[rate as usize][increment_idx as usize].into();

            match self.phase {
                EnvelopePhase::Attack => {
                    // Rates of 62 and 63 do nothing during attack phase; during key on they skip
                    // this phase entirely
                    if rate <= 61 {
                        // Formula from http://gendev.spritesmind.net/forum/viewtopic.php?f=24&t=386&start=405
                        self.attenuation = self
                            .attenuation
                            .wrapping_add((!self.attenuation).wrapping_mul(increment) >> 4)
                            & ATTENUATION_MASK;
                    }
                }
                EnvelopePhase::Decay | EnvelopePhase::Sustain | EnvelopePhase::Release => {
                    if self.ssg_enabled {
                        // Attenuation increments 4x as fast in SSG-EG mode, but only if current
                        // attenuation is below 0x200
                        if self.attenuation < SSG_ATTENUATION_THRESHOLD {
                            self.attenuation =
                                cmp::min(MAX_ATTENUATION, self.attenuation + 4 * increment);
                        }
                    } else {
                        self.attenuation = cmp::min(MAX_ATTENUATION, self.attenuation + increment);
                    }
                }
            }
        }
    }

    fn sustain_attenuation(&self) -> u16 {
        // Sustain level applies in increments of 32, with max level special cased to be
        // the max multiple of 32
        match self.sustain_level {
            15 => (MAX_ATTENUATION >> 5) << 5,
            sl => u16::from(sl) << 5,
        }
    }

    fn rate(&self) -> u8 {
        let r = match self.phase {
            EnvelopePhase::Attack => self.attack_rate,
            EnvelopePhase::Decay => self.decay_rate,
            EnvelopePhase::Sustain => self.sustain_rate,
            EnvelopePhase::Release => (self.release_rate << 1) | 1,
        };

        if r == 0 { 0 } else { cmp::min(63, 2 * r + self.key_scale_rate) }
    }

    /// For how many samples nothing but the two counters changes, without SSG-EG and without
    /// writes. It can be less than that, and never more.
    pub(super) fn quiet_samples(&self) -> usize {
        // The sample with the next update is the one where the divider gets to 0
        self.quiet_updates() * usize::from(ENVELOPE_DIVIDER) + usize::from(self.divider) - 1
    }

    /// The same for how many updates, which come with every third sample.
    fn quiet_updates(&self) -> usize {
        const FOREVER: usize = 1 << 24;

        // An update can go on to the next phase, whatever its rate is
        match self.phase {
            EnvelopePhase::Attack if self.attenuation == 0 => return 0,
            EnvelopePhase::Decay if self.attenuation >= self.sustain_attenuation() => return 0,
            EnvelopePhase::Attack => {}
            _ if self.attenuation == MAX_ATTENUATION => return FOREVER,
            _ => {}
        }
        let rate = self.rate();
        if rate < 2 || (self.phase == EnvelopePhase::Attack && rate > 61) {
            return FOREVER;
        }
        // Only an update changes it whose count is a multiple of this. 1 follows after the largest
        // count, which is one less than a multiple.
        let multiple = 1 << 11_u8.saturating_sub(rate >> 2);
        let count = usize::from(self.cycle_count);
        let next = (count | (multiple - 1)) + 1;
        if next <= CYCLE_COUNT_MAX { next - count - 1 } else { CYCLE_COUNT_MAX - count }
    }

    /// Passes as many samples as `quiet_samples` said, or fewer.
    pub(super) fn pass_quiet_samples(&mut self, samples: usize) {
        let first = usize::from(self.divider);
        if samples < first {
            self.divider -= samples as u8;
            return;
        }
        let divider = usize::from(ENVELOPE_DIVIDER);
        let updates = 1 + (samples - first) / divider;
        self.divider = (divider - (samples - first) % divider) as u8;
        // It goes from 1 to the largest, and then from 1 again
        let count = usize::from(self.cycle_count) + updates - 1;
        self.cycle_count = (count % CYCLE_COUNT_MAX) as u16 + 1;
    }

    /// With the total level, and with the LFO's part for this sensitivity.
    pub(super) fn attenuation_with_lfo(&self, lfo_counter: u8, am_sensitivity: u8) -> u16 {
        let am_attenuation = lfo::amplitude_modulation(lfo_counter, am_sensitivity);
        cmp::min(MAX_ATTENUATION, self.current_attenuation() + am_attenuation)
    }

    #[inline]
    fn ssg_clock(&mut self, phase_generator: &mut PhaseGenerator) {
        // SSG-EG implementation pretty much entirely based on this:
        // https://gendev.spritesmind.net/forum/viewtopic.php?t=386&start=405

        // SSG-EG updates only apply when attenuation is greater than or equal to 0x200
        if self.attenuation < SSG_ATTENUATION_THRESHOLD {
            return;
        }

        // Alternate flag causes the output to invert after each attack-decay-sustain pass
        if self.ssg_alternate {
            if self.ssg_hold {
                // If holding, the output is always inverted once the hold begins
                self.ssg_invert_output = true;
            } else {
                // If not holding, flip the invert output flag
                self.ssg_invert_output = !self.ssg_invert_output;
            }
        }

        if !self.ssg_alternate && !self.ssg_hold {
            // When not alternating and not holding, the phase counter is held at 0 until
            // attenuation drops below 0x200
            phase_generator.reset();
        }

        if matches!(self.phase, EnvelopePhase::Decay | EnvelopePhase::Sustain) && !self.ssg_hold {
            // If in decay or sustain phase and not holding, start a new attack-decay-sustain pass
            if 2 * self.attack_rate + self.key_scale_rate >= 62 {
                // Skip attack phase
                self.attenuation = 0;
                self.phase = EnvelopePhase::Decay;
            } else {
                self.phase = EnvelopePhase::Attack;
            }
        } else if self.phase == EnvelopePhase::Release
            || (self.phase != EnvelopePhase::Attack && self.ssg_invert_output == self.ssg_attack)
        {
            // If in release phase _or_ in decay/sustain phase with invert output flag matching attack flag,
            // force attenuation to max
            self.attenuation = MAX_ATTENUATION;
        }
    }

    pub(super) fn is_key_on(&self) -> bool {
        self.phase != EnvelopePhase::Release
    }

    pub(super) fn key_on(&mut self) {
        if self.is_key_on() {
            // Key is already down
            return;
        }

        let rate = 2 * self.attack_rate + self.key_scale_rate;

        // Rates of 62 and 63 skip attack phase
        if rate >= 62 {
            self.phase = EnvelopePhase::Decay;
            self.attenuation = 0;
        } else {
            self.phase = EnvelopePhase::Attack;
        }

        self.ssg_invert_output = false;
    }

    pub(super) fn key_off(&mut self) {
        if self.ssg_enabled
            && self.phase != EnvelopePhase::Release
            && self.ssg_invert_output != self.ssg_attack
        {
            // If SSG-EG is on and output is inverted, keying off applies the inversion to stored
            // attenuation
            self.attenuation =
                SSG_ATTENUATION_THRESHOLD.wrapping_sub(self.attenuation) & ATTENUATION_MASK;
        }

        self.phase = EnvelopePhase::Release;
    }

    pub(super) fn update_key_scale_rate(&mut self, f_number: u16, block: u8) {
        let key_code = super::compute_key_code(f_number, block);
        self.key_scale_rate = key_code >> (3 - self.key_scale);
    }

    pub(super) fn current_attenuation(&self) -> u16 {
        let attenuation = if self.ssg_enabled
            && self.phase != EnvelopePhase::Release
            && self.ssg_invert_output != self.ssg_attack
        {
            // Apply SSG output inversion, which centers around 0x200
            SSG_ATTENUATION_THRESHOLD.wrapping_sub(self.attenuation) & ATTENUATION_MASK
        } else {
            self.attenuation
        };

        let total_level = u16::from(self.total_level) << 3;
        cmp::min(MAX_ATTENUATION, attenuation + total_level)
    }

    pub(super) fn write_ssg_register(&mut self, value: u8) {
        self.ssg_enabled = value.bit(3);
        self.ssg_attack = value.bit(2);
        self.ssg_alternate = value.bit(1);
        self.ssg_hold = value.bit(0);
    }
}

impl Default for EnvelopeGenerator {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_but_the_counters_changes_in_quiet_samples() {
        let mut seed = 1_u64;
        let mut random = |below: u16| {
            seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
            ((seed >> 33) as u32 % u32::from(below)) as u16
        };
        let mut quiet = [0; 2];
        for n in 0..20_000 {
            let attenuation = match random(4) {
                0 => [0, 0x3FF][usize::from(random(2))],
                1 => random(32) << 5,
                _ => random(0x400),
            };
            let mut exact = EnvelopeGenerator {
                attack_rate: random(32) as u8,
                decay_rate: random(32) as u8,
                sustain_rate: random(32) as u8,
                release_rate: random(16) as u8,
                sustain_level: random(16) as u8,
                key_scale_rate: random(32) as u8,
                phase: [
                    EnvelopePhase::Attack,
                    EnvelopePhase::Decay,
                    EnvelopePhase::Sustain,
                    EnvelopePhase::Release,
                ][usize::from(random(4))],
                attenuation,
                cycle_count: if n % 2 == 0 { random(0x1000) } else { 0xFFF - random(16) },
                divider: 1 + random(3) as u8,
                ..EnvelopeGenerator::new()
            };
            let start = exact.clone();
            let samples = start.quiet_samples().min(13_000);
            quiet[usize::from(samples > 100)] += 1;
            let some = usize::from(random(u16::MAX)) % (samples + 1);
            for passed in 0..=samples {
                if [0, 1, 2, 3, some, samples].contains(&passed) {
                    let mut at_once = start.clone();
                    at_once.pass_quiet_samples(passed);
                    assert_eq!(format!("{at_once:?}"), format!("{exact:?}"), "{passed}: {start:?}");
                }
                exact.clock(&mut PhaseGenerator::new());
            }
        }
        assert!(quiet.iter().all(|&count| count > 1_000), "{quiet:?}");
    }
}
