//! Finds loops in which the 68000 or the Z80 only waits, so that they do not have to be run.
//!
//! When the 68000 goes back in its program, and all of it is as it was the last time, and nothing
//! else happened since ([`Bus::stirred`](crate::bus::Bus::stirred)), it does the same again for as long as that stays so.
//! The next time around is run and kept, step by step. From then on, the console takes each
//! step's cycles and what is left on its bus from there, and does all else as ever: refresh, stalls, the
//! Z80 and what the others do. When something happens, the 68000 is put where it would be, as it was at
//! that step.
//!
//! Nothing sees a Z80 that waits, so it is parked: it does nothing until something happens that it
//! could see. Then it is put where it would be by then, which only depends on how long it was parked.

use crate::timing::Z80_DIVIDER;
use md_m68000::M68000;
use md_z80::Z80;

/// The most steps that a loop can have.
const MOST_STEPS: usize = 12;

/// A step of the loop.
#[derive(Clone, Debug)]
pub struct Step {
    /// The 68000 before it.
    pub cpu: M68000,
    /// How many cycles it takes.
    pub cycles: u32,
    /// What it leaves on the bus, if it reads anything.
    pub open_bus: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Found {
    Nothing,
    /// The last time around was the same, and this one is kept.
    Keeping,
    /// All of the steps are there.
    Loop,
}

/// What was found of the program so far. None of it is saved.
#[derive(Clone, Debug)]
pub struct Waits {
    /// The 68000 when it last went back, if `has_last`.
    last: M68000,
    has_last: bool,
    found: Found,
    steps: Vec<Step>,
}

impl Waits {
    pub fn new() -> Self {
        let steps = Vec::with_capacity(MOST_STEPS);
        Self { last: M68000::new(false), has_last: false, found: Found::Nothing, steps }
    }

    /// Forgets all, as something else than running the console can have changed it.
    pub fn forget(&mut self) {
        (self.found, self.has_last) = (Found::Nothing, false);
    }

    /// Before a step.
    #[inline]
    pub fn before(&mut self, cpu: &M68000) {
        if self.found != Found::Keeping {
            return;
        }
        if self.steps.len() == MOST_STEPS {
            self.found = Found::Nothing;
            return;
        }
        self.steps.push(Step { cpu: cpu.clone(), cycles: 0, open_bus: None });
    }

    /// After a step that began at `pc`. `stirred` is taken each time that the 68000 goes back.
    #[inline]
    pub fn after(&mut self, pc: u32, cpu: &M68000, cycles: u32, open_bus: u16, stirred: &mut bool) {
        if self.found == Found::Keeping
            && let Some(step) = self.steps.last_mut()
        {
            step.cycles = cycles;
            step.open_bus = step.cpu.is_running().then_some(open_bus);
        }
        if cpu.pc() > pc {
            return;
        }
        if std::mem::take(stirred) {
            // Many loops write each time, and this is all that they cost
            (self.found, self.has_last) = (Found::Nothing, false);
        } else if !self.has_last || *cpu != self.last {
            self.last.clone_from(cpu);
            (self.found, self.has_last) = (Found::Nothing, true);
        } else if self.found == Found::Keeping {
            self.found = Found::Loop;
        } else {
            self.steps.clear();
            self.found = Found::Keeping;
        }
    }

    /// The steps of the loop that the 68000 is at the start of, if it is in one. They are given back
    /// with [`Waits::end`].
    #[inline]
    pub fn take(&mut self) -> Option<Vec<Step>> {
        if self.found != Found::Loop {
            return None;
        }
        self.found = Found::Nothing;
        Some(std::mem::take(&mut self.steps))
    }

    pub fn end(&mut self, steps: Vec<Step>) {
        self.steps = steps;
    }
}

/// A step of the Z80's loop: the processor before it, and how many cycles it takes.
#[derive(Clone, Debug)]
struct Z80Step {
    cpu: Z80,
    cycles: u64,
}

/// What was found of the Z80's program so far. None of it is saved.
#[derive(Clone, Debug)]
pub struct Z80Waits {
    /// The processor when it last went back, if `has_last`.
    last: Z80,
    has_last: bool,
    found: Found,
    steps: Vec<Z80Step>,
    /// When the loop began, in master clock cycles.
    began: u64,
    /// How many cycles it takes, and how far R moves in it.
    cycles: u64,
    r: u64,
}

impl Z80Waits {
    pub fn new() -> Self {
        let steps = Vec::with_capacity(MOST_STEPS);
        Self {
            last: Z80::new(),
            has_last: false,
            found: Found::Nothing,
            steps,
            began: 0,
            cycles: 0,
            r: 0,
        }
    }

    /// Forgets all. The Z80 is not parked.
    pub fn forget(&mut self) {
        (self.found, self.has_last) = (Found::Nothing, false);
    }

    /// Before a step.
    #[inline]
    pub fn before(&mut self, cpu: &Z80) {
        if self.found != Found::Keeping {
            return;
        }
        if self.steps.len() == MOST_STEPS {
            self.found = Found::Nothing;
            return;
        }
        self.steps.push(Z80Step { cpu: cpu.clone(), cycles: 0 });
    }

    /// After the first cycle of a step, which was at `at`, and began at `pc`. When the Z80 can be
    /// parked, says whether its loop reads the YM2612. `stirred` and `ym2612`, which says whether it
    /// was read, are taken each time that the Z80 goes back.
    #[inline]
    pub fn after(
        &mut self,
        pc: u16,
        at: u64,
        cpu: &mut Z80,
        stirred: &mut bool,
        ym2612: &mut bool,
    ) -> Option<bool> {
        let cycles = u64::from(cpu.t_cycles_left()) + 1;
        if self.found == Found::Keeping
            && let Some(step) = self.steps.last_mut()
        {
            step.cycles = cycles;
        }
        if cpu.pc() > pc {
            return None;
        }
        let ym2612 = std::mem::take(ym2612);
        if std::mem::take(stirred) | cpu.take_used_r() {
            (self.found, self.has_last) = (Found::Nothing, false);
        } else if !self.has_last || !cpu.goes_on_as(&self.last) {
            self.last.clone_from(cpu);
            (self.found, self.has_last) = (Found::Nothing, true);
        } else if self.found == Found::Keeping {
            self.found = Found::Loop;
            self.cycles = self.steps.iter().map(|step| step.cycles).sum();
            self.began = at + cycles * Z80_DIVIDER - self.cycles * Z80_DIVIDER;
            let r = |cpu: &Z80| cpu.registers().r;
            self.r = u64::from(r(cpu).wrapping_sub(r(&self.steps[0].cpu)) & 0x7F);
            return Some(ym2612);
        } else {
            self.steps.clear();
            self.found = Found::Keeping;
        }
        None
    }

    /// The Z80 as it is at this time, and the time of its next cycle. It is not parked any more.
    pub fn leave(&mut self, now: u64) -> (Z80, u64) {
        self.found = Found::Nothing;
        let passed = (now - self.began) / Z80_DIVIDER;
        (self.cpu_after(passed), self.began + passed * Z80_DIVIDER)
    }

    /// The Z80 so many cycles after the loop began. An instruction runs in its first cycle.
    fn cpu_after(&self, passed: u64) -> Z80 {
        let (times, left) = (passed / self.cycles, passed % self.cycles);
        let first = &self.steps[0].cpu;
        let mut end = 0;
        for (n, step) in self.steps.iter().enumerate() {
            if left <= end {
                // Only at the start
                break;
            }
            end += step.cycles;
            if left > end {
                continue;
            }
            let to_go = (end - left) as u32;
            return match self.steps.get(n + 1) {
                Some(next) => next.cpu.moved_on(to_go, times * self.r),
                None => first.moved_on(to_go, (times + 1) * self.r),
            };
        }
        first.moved_on(0, times * self.r)
    }
}
