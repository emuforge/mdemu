//! The Mega CD's time next to the console's, and the steps that the sub CPU has not run yet.
//!
//! Each step of the console ends at a time of its clock. By then, everything but the sub CPU (the
//! **devices**) had all of its time, and after that the sub CPU runs its instructions up to then.
//! So what an instruction sees of the devices is how they are at the end of its step, however late
//! it runs. That is why the ends of the steps are kept.

use crate::mega_cd::{MASTER_CLOCK, SUB_CPU_DIVIDER};

/// The most steps that the sub CPU can be late.
const MOST_STEPS: usize = 256;

#[derive(Clone, Debug)]
pub struct Time {
    /// The console's clock, with which this one keeps time.
    pub console_clock: u64,
    /// How much of it there was. It only counts from when this was made.
    pub now: u64,
    /// Until when the devices had their time, as `now` was then, and all cycles of this clock by
    /// then, with what is left of the console's, times this clock.
    at: u64,
    pub cycles: u64,
    pub cycles_left: u64,
    /// The sub CPU's cycles by then.
    sub_cycles_at: u64,
    /// In a step that ends before this, the devices change nothing by themselves that can be
    /// seen without [`Bus::sync`](super::bus::Bus::sync). That can be too early, and never too late.
    due: u64,
    /// In which of its cycles the sub CPU's instruction starts.
    pub instruction: u64,
    /// When the first of the steps starts that the sub CPU has not run, and when each one ends.
    /// They are those from `first` to `count`, and the last one ends now.
    start: u64,
    ends: [u64; MOST_STEPS],
    first: usize,
    count: usize,
}

impl Time {
    pub fn new(console_clock: u64, cycles: u64, cycles_left: u64) -> Self {
        Self {
            console_clock,
            now: 0,
            at: 0,
            cycles,
            cycles_left,
            sub_cycles_at: cycles / SUB_CPU_DIVIDER,
            due: 0,
            instruction: 0,
            start: 0,
            ends: [0; MOST_STEPS],
            first: 0,
            count: 0,
        }
    }

    /// Whether the sub CPU has steps to run.
    #[inline]
    pub fn has_steps(&self) -> bool {
        self.count != 0
    }

    /// The sub CPU has to run the step that started at `start` and ends now. Says whether there is
    /// no room for another one.
    #[inline]
    pub fn add_step(&mut self, start: u64) -> bool {
        if self.count == 0 {
            self.start = start;
        }
        self.ends[self.count % MOST_STEPS] = self.now;
        self.count += 1;
        self.count == MOST_STEPS
    }

    /// When the next step that the sub CPU has not run starts and ends.
    pub fn next_step(&self) -> Option<(u64, u64)> {
        Some((self.start, *self.ends[self.first..self.count].first()?))
    }

    /// When the last step ends that ends before the devices are due. It is called when there is one.
    pub fn last_quiet_step(&self) -> u64 {
        let ends = &self.ends[self.first..self.count];
        match ends.partition_point(|&end| end < self.due) {
            0 => self.start,
            n => ends[n - 1],
        }
    }

    /// The sub CPU ran all steps that end by then.
    pub fn steps_passed(&mut self, end: u64) {
        self.start = end;
        self.first += self.ends[self.first..self.count].partition_point(|&other| other <= end);
        if self.first == self.count {
            (self.first, self.count) = (0, 0);
        }
    }

    /// When the step of the sub CPU's instruction ends, unless the devices had its time already.
    #[inline]
    pub fn end_of_instruction_step(&self) -> Option<u64> {
        if self.instruction <= self.sub_cycles_at {
            return None;
        }
        // The first one that has as many of the sub CPU's cycles
        let cycles = self.instruction * SUB_CPU_DIVIDER - self.cycles;
        let least = self.console_until(cycles);
        let ends = &self.ends[self.first..self.count];
        Some(ends.get(ends.partition_point(|&end| end < least)).map_or(self.now, |&end| end))
    }

    /// Whether the devices are due.
    #[inline]
    pub fn is_due(&self, end: u64) -> bool {
        end >= self.due
    }

    /// The devices are due in the next step.
    pub fn set_due_now(&mut self) {
        self.due = self.now;
    }

    /// The devices are due in so many cycles since their time. It is never in a step that they had
    /// the time of.
    pub fn set_due_in(&mut self, cycles: u64) {
        self.due = self.console_until(cycles).max(self.at + 1);
    }

    /// When there were so many cycles since the devices' time.
    fn console_until(&self, cycles: u64) -> u64 {
        let console = cycles * self.console_clock;
        self.at + console.saturating_sub(self.cycles_left).div_ceil(MASTER_CLOCK)
    }

    /// How many cycles there were since the devices' time by then, and what is left of the console's.
    fn since(&self, end: u64) -> (u64, u64) {
        let cycles = self.cycles_left + (end - self.at) * MASTER_CLOCK;
        (cycles / self.console_clock, cycles % self.console_clock)
    }

    /// All of the sub CPU's cycles by then.
    pub fn sub_cycles(&self, end: u64) -> u64 {
        (self.cycles + self.since(end).0) / SUB_CPU_DIVIDER
    }

    /// Gives the devices the time until then: so many cycles, and so many of the sub CPU's.
    pub fn advance(&mut self, end: u64) -> (u64, u64) {
        let (cycles, left) = self.since(end);
        (self.at, self.cycles_left) = (end, left);
        self.cycles += cycles;
        let before = self.sub_cycles_at;
        self.sub_cycles_at = self.cycles / SUB_CPU_DIVIDER;
        (cycles, self.sub_cycles_at - before)
    }
}
