//! 32X PWM sound chip

use crate::s32x::registers::SystemRegisters;
use md_bits::GetBit;
use std::cmp;
use std::collections::VecDeque;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputDirection {
    #[default]
    Off = 0,
    Same = 1,
    Opposite = 2,
    Prohibited = 3,
}

forge_state::state_enum!(OutputDirection { Off, Same, Opposite, Prohibited });

impl OutputDirection {
    fn from_value(value: u16) -> Self {
        match value & 3 {
            0 => Self::Off,
            1 => Self::Same,
            2 => Self::Opposite,
            3 => Self::Prohibited,
            _ => unreachable!("value & 3 is always <= 3"),
        }
    }

    fn is_off(self) -> bool {
        matches!(self, Self::Off | Self::Prohibited)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct PwmControl {
    pub timer_interval: u16,
    pub dreq1_enabled: bool,
    pub l_out: OutputDirection,
    pub r_out: OutputDirection,
}

forge_state::state_struct!(PwmControl { timer_interval, dreq1_enabled, l_out, r_out });

impl PwmControl {
    fn new() -> Self {
        Self {
            timer_interval: 0,
            dreq1_enabled: false,
            l_out: OutputDirection::default(),
            r_out: OutputDirection::default(),
        }
    }

    fn effective_timer_interval(self) -> u16 {
        if self.timer_interval == 0 { 16 } else { self.timer_interval }
    }

    // 68000: $A15130
    // SH-2: $4030
    fn read(self) -> u16 {
        (self.timer_interval << 8)
            | (u16::from(self.dreq1_enabled) << 7)
            | ((self.r_out as u16) << 2)
            | (self.l_out as u16)
    }

    // 68000: $A15130
    fn m68k_write(&mut self, value: u16) {
        self.r_out = OutputDirection::from_value(value >> 2);
        self.l_out = OutputDirection::from_value(value);
        // M68K cannot change timer interval or RTP / DREQ1 enable
    }

    // SH-2: $4030
    fn sh2_write(&mut self, value: u16) {
        self.timer_interval = (value >> 8) & 0xF;
        self.dreq1_enabled = value.bit(7);
        self.r_out = OutputDirection::from_value(value >> 2);
        self.l_out = OutputDirection::from_value(value);
    }
}

const FIFO_LEN: usize = 3;

#[derive(Debug, Clone)]
pub struct PwmFifo(VecDeque<u16>);

impl forge_state::Stateful for PwmFifo {
    fn state(&mut self, io: &mut forge_state::StateIo) {
        self.0.state(io);
    }
}

impl PwmFifo {
    pub fn new() -> Self {
        Self(VecDeque::with_capacity(FIFO_LEN))
    }

    pub fn push(&mut self, sample: u16) {
        if self.0.len() == FIFO_LEN {
            self.0.pop_front();
        }
        self.0.push_back(sample);
    }

    fn pop(&mut self) -> Option<u16> {
        self.0.pop_front()
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    fn is_full(&self) -> bool {
        self.0.len() == FIFO_LEN
    }
}

#[derive(Debug, Clone)]
pub struct PwmChip {
    pub control: PwmControl,
    pub cycle_register: u16,
    l_fifo: PwmFifo,
    r_fifo: PwmFifo,
    l_output: u16,
    r_output: u16,
    cycle_counter: u64,
    timer_counter: u16,
    dreq1: bool,
    /// What it puts out, for the mixer.
    pub sound: Sound,
}

forge_state::state_struct!(PwmChip {
    control,
    cycle_register,
    l_fifo,
    r_fifo,
    l_output,
    r_output,
    cycle_counter,
    timer_counter,
    dreq1,
    sound
});

/// The mean of what the chip puts out, over the time of each of the mixer's samples.
#[derive(Debug, Clone, Default)]
pub struct Sound {
    level: [f64; 2],
    sum: [f64; 2],
    cycles: u64,
    ready: VecDeque<[f64; 2]>,
}

forge_state::state_struct!(Sound { level, sum, cycles, ready });

impl Sound {
    /// The SH-2's cycles in one of the mixer's samples: 3 for each 7 of the master clock.
    const CYCLES: u64 = crate::sound::CYCLES * 3 / 7;

    /// The level stays for as long as this.
    #[inline]
    fn pass(&mut self, cycles: u64) {
        if (1..Self::CYCLES - self.cycles).contains(&cycles) {
            for (sum, level) in self.sum.iter_mut().zip(self.level) {
                *sum += level * cycles as f64;
            }
            self.cycles += cycles;
        } else {
            self.pass_samples(cycles);
        }
    }

    fn pass_samples(&mut self, mut cycles: u64) {
        while cycles != 0 {
            let part = cycles.min(Self::CYCLES - self.cycles);
            for (sum, level) in self.sum.iter_mut().zip(self.level) {
                *sum += level * part as f64;
            }
            self.cycles += part;
            cycles -= part;
            if self.cycles == Self::CYCLES {
                self.cycles = 0;
                self.ready.push_back(self.sum.map(|sum| sum / Self::CYCLES as f64));
                self.sum = [0.0; 2];
            }
        }
    }

    /// How many samples are there.
    pub fn ready(&self) -> usize {
        self.ready.len()
    }

    /// The next sample, when it is there.
    pub fn pop(&mut self) -> Option<[f64; 2]> {
        self.ready.pop_front()
    }

    fn is_sane(&self) -> bool {
        let small = |values: &[f64; 2], most: f64| values.iter().all(|v| v.abs() <= most);
        self.cycles < Self::CYCLES
            && self.ready.len() < 1024
            && small(&self.level, 1.0)
            && small(&self.sum, Self::CYCLES as f64)
            && self.ready.iter().all(|sample| small(sample, 1.0))
    }
}

// Cycle register and pulse width are unsigned 12-bit values
const U12_MASK: u16 = (1 << 12) - 1;

impl PwmChip {
    pub fn new() -> Self {
        Self {
            control: PwmControl::new(),
            cycle_register: 0,
            l_fifo: PwmFifo::new(),
            r_fifo: PwmFifo::new(),
            l_output: 0,
            r_output: 0,
            cycle_counter: U12_MASK.into(),
            timer_counter: 16,
            dreq1: false,
            sound: Sound::default(),
        }
    }

    /// Whether a savestate gave it only values that it can have.
    pub fn is_sane(&self) -> bool {
        (1..=16).contains(&self.timer_counter)
            && self.control.timer_interval < 16
            && self.cycle_register <= U12_MASK
            && self.cycle_counter <= U12_MASK.into()
            && self.l_fifo.0.len() <= FIFO_LEN
            && self.r_fifo.0.len() <= FIFO_LEN
            && self.sound.is_sane()
    }

    #[inline]
    pub fn tick(&mut self, sh2_cycles: u64, system_registers: &mut SystemRegisters) {
        if (self.control.l_out.is_off() && self.control.r_out.is_off()) || self.cycle_register == 1
        {
            // PWM counters are stopped when both channels are off
            self.sound.level = [0.0; 2];
            self.sound.pass(sh2_cycles);
            return;
        }

        if sh2_cycles < self.cycle_counter {
            self.cycle_counter -= sh2_cycles;
            self.sound.pass(sh2_cycles);
        } else {
            self.tick_samples(sh2_cycles, system_registers);
        }
    }

    fn tick_samples(&mut self, mut sh2_cycles: u64, system_registers: &mut SystemRegisters) {
        while sh2_cycles != 0 {
            let prev_cycle_counter = self.cycle_counter;
            self.cycle_counter = self.cycle_counter.saturating_sub(sh2_cycles);
            let passed = prev_cycle_counter - self.cycle_counter;
            self.sound.pass(passed);
            sh2_cycles -= passed;

            if self.cycle_counter == 0 {
                // Cycle counter is always set to (register - 1), wrapping from 0 to 4095
                let cycle_register = self.cycle_register;
                self.cycle_counter = (cycle_register.wrapping_sub(1) & U12_MASK).into();

                self.l_output = self.l_fifo.pop().unwrap_or(self.l_output);
                self.r_output = self.r_fifo.pop().unwrap_or(self.r_output);

                let sample_l = match self.control.l_out {
                    OutputDirection::Same => pulse_width_to_f64(self.l_output, cycle_register),
                    OutputDirection::Opposite => pulse_width_to_f64(self.r_output, cycle_register),
                    _ => 0.0,
                };
                let sample_r = match self.control.r_out {
                    OutputDirection::Same => pulse_width_to_f64(self.r_output, cycle_register),
                    OutputDirection::Opposite => pulse_width_to_f64(self.l_output, cycle_register),
                    _ => 0.0,
                };
                self.sound.level = [sample_l, sample_r];

                self.timer_counter -= 1;
                if self.timer_counter == 0 {
                    self.timer_counter = self.control.effective_timer_interval();

                    system_registers.notify_pwm_timer();

                    self.dreq1 |= self.control.dreq1_enabled;
                }
            }
        }
    }

    pub fn read_register(&self, address: u32) -> u16 {
        match address & 0xF {
            0x0 => self.control.read(),
            0x2 => self.cycle_register,
            0x4 => self.read_l_fifo_status(),
            0x6 => self.read_r_fifo_status(),
            0x8 => self.read_mono_fifo_status(),
            _ => 0,
        }
    }

    fn write_register(
        &mut self,
        address: u32,
        value: u16,
        control_write_fn: impl FnOnce(&mut PwmControl, u16),
    ) {
        match address & 0xF {
            0x0 => {
                control_write_fn(&mut self.control, value);
                self.dreq1 &= self.control.dreq1_enabled;
            }
            0x2 => self.write_cycle_register(value),
            0x4 => self.write_l_fifo(value),
            0x6 => self.write_r_fifo(value),
            0x8 => self.write_mono_fifo(value),
            _ => {
                // BC Racers frequently writes to $403A for some reason
            }
        }
    }

    pub fn m68k_write_register(&mut self, address: u32, value: u16) {
        self.write_register(address, value, PwmControl::m68k_write);
    }

    pub fn sh2_write_register(&mut self, address: u32, value: u16) {
        self.write_register(address, value, PwmControl::sh2_write);
    }

    // 68000: $A15132
    // SH-2: $4032
    fn write_cycle_register(&mut self, value: u16) {
        self.cycle_register = value & U12_MASK;
    }

    // 68000: $A15134
    // SH-2: $4034
    fn read_l_fifo_status(&self) -> u16 {
        (u16::from(self.l_fifo.is_full()) << 15) | (u16::from(self.l_fifo.is_empty()) << 14)
    }

    // 68000: $A15136
    // SH-2: $4036
    fn read_r_fifo_status(&self) -> u16 {
        (u16::from(self.r_fifo.is_full()) << 15) | (u16::from(self.r_fifo.is_empty()) << 14)
    }

    // 68000: $A15138
    // SH-2: $4038
    fn read_mono_fifo_status(&self) -> u16 {
        // TODO is this right?
        let full = self.l_fifo.is_full() || self.r_fifo.is_full();
        let empty = self.l_fifo.is_empty() && self.r_fifo.is_empty();
        (u16::from(full) << 15) | (u16::from(empty) << 14)
    }

    // 68000: $A15134
    // SH-2: $4034
    fn write_l_fifo(&mut self, value: u16) {
        let sample = value & U12_MASK;
        self.l_fifo.push(sample);
    }

    // 68000: $A15136
    // SH-2: $4036
    fn write_r_fifo(&mut self, value: u16) {
        let sample = value & U12_MASK;
        self.r_fifo.push(sample);
    }

    // 68000: $A15138
    // SH-2: $4038
    fn write_mono_fifo(&mut self, value: u16) {
        let sample = value & U12_MASK;
        self.l_fifo.push(sample);
        self.r_fifo.push(sample);
    }

    pub fn dma_request_1(&self) -> bool {
        self.dreq1
    }

    pub fn acknowledge_dreq_1(&mut self) {
        self.dreq1 = false;
    }
}

fn pulse_width_to_f64(sample: u16, cycle_register: u16) -> f64 {
    if cycle_register == 1 {
        return 0.0;
    }

    // Treat the pulse width as a sample on a scale from 0 to (cycle_register - 1) and map that to [0, 1]
    let max_width = cycle_register.wrapping_sub(1) & U12_MASK;
    let clamped_width = cmp::min(sample, max_width);

    // TODO this is wrong - should treat PWM output as unsigned and maybe high-pass filter to shift the center to 0
    let divisor = 0.5 * f64::from(max_width);
    (f64::from(clamped_width) - divisor) / divisor
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sample_is_the_mean_of_what_was_put_out() {
        let mut sound = Sound { level: [1.0, -0.5], ..Sound::default() };
        sound.pass(108);
        assert_eq!(sound.pop(), None);
        sound.level = [0.0, 0.5];
        sound.pass(324 + 432);
        assert_eq!(Sound::CYCLES, 432);
        assert_eq!(sound.pop(), Some([0.25, 0.25]));
        assert_eq!(sound.pop(), Some([0.0, 0.5]));
        assert_eq!(sound.pop(), None);
    }

    #[test]
    fn time_without_a_sample_passes_as_it_does_with_one() {
        let bytes = |chip: &mut PwmChip, registers: &mut SystemRegisters| {
            let mut io = forge_state::StateIo::save();
            io.io(chip);
            io.io(registers);
            io.into_bytes()
        };
        let mut random = 0x1234_5678_u32;
        let mut next = |end: u32| {
            random ^= random << 13;
            random ^= random >> 17;
            random ^= random << 5;
            (random >> 8) % end
        };
        let mut fast = (PwmChip::new(), SystemRegisters::new(true));
        fast.1.master_interrupts.pwm_enabled = true;
        fast.0.sh2_write_register(0x4030, 0x0385);
        fast.0.sh2_write_register(0x4032, 1047);
        let mut exact = fast.clone();
        for step in 0..40_000 {
            let (cycles, value) = (next([60, 60, 2000][step % 3]), next(1100));
            let event = next(60);
            for (chip, registers) in [&mut fast, &mut exact] {
                match event {
                    0..=3 => chip.sh2_write_register(0x4034, value as u16),
                    4 => chip.sh2_write_register(0x4036, value as u16),
                    5 => chip.sh2_write_register(0x4032, 2 + value as u16),
                    6 => registers.master_interrupts.pwm_pending = false,
                    _ => {}
                }
            }
            fast.0.tick(cycles.into(), &mut fast.1);
            exact.0.tick_samples(cycles.into(), &mut exact.1);
            let (a, b) = (&mut fast, &mut exact);
            assert_eq!(bytes(&mut a.0, &mut a.1), bytes(&mut b.0, &mut b.1));
            for chip in [&mut a.0, &mut b.0] {
                while chip.sound.pop().is_some() {}
            }

            // The same for the sound alone
            let mut parts = fast.0.sound.clone();
            let mut whole = parts.clone();
            parts.pass(cycles.into());
            whole.pass_samples(cycles.into());
            assert_eq!(parts.sum.map(f64::to_bits), whole.sum.map(f64::to_bits));
            assert_eq!((parts.cycles, parts.ready), (whole.cycles, whole.ready));
        }
    }
}
