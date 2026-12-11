//! Cycle counting and wait state tracking for the Genesis hardware

use std::mem;

pub const M68K_DIVIDER: u64 = 7;
pub const Z80_DIVIDER: u64 = 15;

// Executing for too many cycles at a time breaks assumptions in the VDP code, checked via an
// assert in Vdp::tick()
pub const MAX_WAIT_CPU_CYCLES: u32 = 1225 / M68K_DIVIDER as u32;
pub const YM2612_DIVIDER: u64 = 7 * 6;
pub const PSG_DIVIDER: u64 = 15;

pub const REFRESH_INTERVAL: u32 = 128;

#[derive(Debug, Clone, Copy)]
pub struct CycleCounters {
    pub m68k_wait_cpu_cycles: u32,
    pub m68k_wait_counter: u8,
    pub m68k_mclk_cycles: u64,
    pub z80_mclk_cycles: u64,
    pub ym2612_mclk_cycles: u64,
    pub last_ym2612_drain_mclk: u64,
    pub psg_mclk_cycles: u64,
    pub m68k_refresh_counter: u32,
    pub vdp_owns_bus: bool,
    pub z80_halt: bool,
    /// The Z80 waits ([`crate::waits::Z80Waits`]), and `z80_mclk_cycles` can be behind.
    pub z80_parked: bool,
    /// While it is parked, nothing that its loop reads changes by itself before this time.
    pub z80_parked_until: u64,
    /// Optional 68000 overclock percentage (`100` = stock hardware, skipped from savestates).
    overclock_percent: u32,
    /// Fractional remainder for non-100% overclock master-clock scaling.
    overclock_rem: u64,
}

forge_state::state_struct!(CycleCounters {
    m68k_wait_cpu_cycles,
    m68k_wait_counter,
    m68k_mclk_cycles,
    z80_mclk_cycles,
    ym2612_mclk_cycles,
    last_ym2612_drain_mclk,
    psg_mclk_cycles,
    m68k_refresh_counter,
    vdp_owns_bus,
    z80_halt
} skip { z80_parked, z80_parked_until, overclock_percent, overclock_rem });

impl CycleCounters {
    #[inline]
    pub fn new() -> Self {
        Self {
            m68k_wait_cpu_cycles: 0,
            m68k_wait_counter: 0,
            m68k_mclk_cycles: 0,
            z80_mclk_cycles: 0,
            ym2612_mclk_cycles: 0,
            last_ym2612_drain_mclk: 0,
            psg_mclk_cycles: 0,
            m68k_refresh_counter: 0,
            vdp_owns_bus: false,
            z80_halt: false,
            z80_parked: false,
            z80_parked_until: 0,
            overclock_percent: 100,
            overclock_rem: 0,
        }
    }

    /// Sets the 68000 CPU overclock percentage (`100` = stock hardware).
    pub fn set_overclock_percent(&mut self, percent: u32) {
        self.overclock_percent = percent.max(100);
        self.overclock_rem = 0;
    }

    #[inline]
    pub fn take_m68k_wait_cpu_cycles(&mut self) -> u32 {
        if self.m68k_wait_cpu_cycles > MAX_WAIT_CPU_CYCLES {
            self.m68k_wait_cpu_cycles -= MAX_WAIT_CPU_CYCLES;
            return MAX_WAIT_CPU_CYCLES;
        }

        mem::take(&mut self.m68k_wait_cpu_cycles)
    }

    #[inline]
    pub fn record_68k_instruction(
        &mut self,
        m68k_pc: u32,
        m68k_cycles: u32,
        m68k_wait: bool,
        vdp_owns_bus: bool,
        in_vblank: bool,
    ) -> u64 {
        const REGION_WAIT_CYCLES: [u32; 8] = [
            2, // $000000-$1FFFFF
            2, // $200000-$3FFFFF
            2, // $400000-$5FFFFF
            2, // $600000-$7FFFFF
            0, // $800000-$9FFFFF
            0, // $A00000-$BFFFFF
            0, // $C00000-$DFFFFF
            3, // $E00000-$FFFFFF
        ];

        // Track memory refresh delay, which stalls the 68000 for roughly 2 out of every 130 CPU cycles
        // when executing from ROM (at least on the standalone Genesis)
        // Clue and Super Airwolf depend on this or they will have graphical glitches, Clue in the
        // main menu and Super Airwolf in the intro
        //
        // TODO this implementation is only approximate, e.g. ROM and RAM refreshes are not aligned
        // and it's possible for the CPU to trigger both independently. A more accurate implementation
        // requires more accurate 68000 timing, in particular tracking the exact cycles on which
        // memory accesses occur
        if vdp_owns_bus {
            // Not sure this is accurate, but it's required for stable images in Direct Color DMA demos
            self.m68k_refresh_counter = 0;
        } else {
            self.m68k_refresh_counter += m68k_cycles;
            if self.m68k_refresh_counter >= REFRESH_INTERVAL {
                if !m68k_wait {
                    let wait_cycles = REGION_WAIT_CYCLES[((m68k_pc >> 21) & 7) as usize];
                    self.m68k_wait_cpu_cycles += wait_cycles;
                }
                self.m68k_refresh_counter %= REFRESH_INTERVAL;
            }
        }

        let mclk_cycles = if self.overclock_percent <= 100 || m68k_wait || in_vblank {
            u64::from(m68k_cycles) * M68K_DIVIDER
        } else {
            let num = u64::from(m68k_cycles) * M68K_DIVIDER * 100 + self.overclock_rem;
            let denom = u64::from(self.overclock_percent);
            let q = num / denom;
            if q == 0 {
                self.overclock_rem = 0;
                1
            } else {
                self.overclock_rem = num % denom;
                q
            }
        };
        self.increment_mclk_counters(mclk_cycles, vdp_owns_bus);

        mclk_cycles
    }

    #[inline]
    pub fn increment_mclk_counters(&mut self, mclk_cycles: u64, vdp_owns_bus: bool) {
        self.vdp_owns_bus = vdp_owns_bus;
        self.z80_halt &= vdp_owns_bus;

        self.m68k_mclk_cycles += mclk_cycles;
        if self.z80_halt {
            self.z80_mclk_cycles += mclk_cycles;
        }
    }

    #[inline]
    pub fn record_z80_68k_bus_access(&mut self) {
        // Each time the Z80 accesses the 68K bus, the Z80 is stalled for on average 3 Z80 cycles
        // and the 68K is stalled for on average slightly less than 9.7 68K cycles (based on test ROM)
        self.z80_mclk_cycles += 3 * Z80_DIVIDER;

        // The Z80 should halt if it accesses the 68K bus during a VDP DMA or while the 68K is
        // stalled on a VDP FIFO write
        self.z80_halt |= self.vdp_owns_bus;

        if !self.vdp_owns_bus {
            // Not sure if it's accurate for this to be conditional, but adding this delay after
            // a VDP DMA breaks some effects in Overdrive
            self.m68k_wait_cpu_cycles += 9 + u32::from(self.m68k_wait_counter < 7);
            self.m68k_wait_counter += 1;
            if self.m68k_wait_counter == 10 {
                self.m68k_wait_counter = 0;
            }
        }
    }

    #[inline]
    pub fn record_68k_z80_bus_access(&mut self) {
        // Each time the 68K accesses the Z80 bus, the 68K is stalled for 1 CPU cycle
        // Pac-Man 2: The New Adventures depends on this for its audio code to work correctly
        self.m68k_wait_cpu_cycles += 1;
    }

    #[inline]
    pub fn should_tick_z80(&self) -> bool {
        self.z80_mclk_cycles + Z80_DIVIDER <= self.m68k_mclk_cycles
    }

    #[inline]
    pub fn z80_cycle(&mut self) {
        self.z80_mclk_cycles += Z80_DIVIDER;
    }

    /// How many cycles the Z80 is behind.
    #[inline]
    pub fn z80_cycles_due(&self) -> u32 {
        (self.m68k_mclk_cycles.saturating_sub(self.z80_mclk_cycles) / Z80_DIVIDER) as u32
    }

    /// Whether what a parked Z80 waits for can change before the end of a step that takes so long.
    #[inline]
    pub fn ends_z80_wait(&self, mclk_cycles: u64) -> bool {
        self.z80_parked && self.m68k_mclk_cycles + mclk_cycles >= self.z80_parked_until
    }

    /// While the Z80 is parked, brings its time up to now.
    #[inline]
    pub fn pass_parked_z80(&mut self) {
        if self.z80_parked {
            self.pass_z80_cycles(self.z80_cycles_due());
        }
    }

    /// Before which of the Z80's times the YM2612 does not take so many more ticks.
    #[inline]
    pub fn ym2612_ticks_end(&self, ticks: u32) -> u64 {
        self.ym2612_mclk_cycles + u64::from(ticks) * YM2612_DIVIDER
    }

    /// The Z80 passed these cycles.
    #[inline]
    pub fn pass_z80_cycles(&mut self, cycles: u32) {
        self.z80_mclk_cycles += u64::from(cycles) * Z80_DIVIDER;
    }

    #[inline]
    pub fn has_ym2612_ticks(&mut self) -> bool {
        self.ym2612_mclk_cycles + YM2612_DIVIDER <= self.z80_mclk_cycles
    }

    #[inline]
    pub fn take_ym2612_ticks(&mut self) -> u32 {
        let ticks = (self.z80_mclk_cycles - self.ym2612_mclk_cycles) / YM2612_DIVIDER;
        self.ym2612_mclk_cycles += ticks * YM2612_DIVIDER;
        ticks as u32
    }

    /// How many of the PSG's cycles have passed until this time since this was last asked.
    #[inline]
    pub fn take_psg_cycles(&mut self, until: u64) -> u32 {
        // It can be ahead in a savestate
        let cycles = until.saturating_sub(self.psg_mclk_cycles) / PSG_DIVIDER;
        self.psg_mclk_cycles += cycles * PSG_DIVIDER;
        cycles as u32
    }

    /// The YM2612's samples were taken, at the end of a frame. The base never notes when, and so
    /// takes them after each instruction. That makes the same ones, as each access catches up with
    /// the YM2612 first.
    #[inline]
    pub fn ym2612_drained(&mut self) {
        self.last_ym2612_drain_mclk = self.z80_mclk_cycles;
    }
}

impl CycleCounters {
    /// Whether the parts are as far apart as they can be in a machine that runs. Catching up from
    /// further away would never end.
    pub fn is_sane(&self) -> bool {
        const FAR: u64 = 1 << 16;
        let main = self.m68k_mclk_cycles;
        main < 1 << 62
            && self.m68k_wait_cpu_cycles < 1 << 16
            && self.m68k_wait_counter < 10
            && self.m68k_refresh_counter < REFRESH_INTERVAL
            && [self.z80_mclk_cycles, self.psg_mclk_cycles].iter().all(|c| c.abs_diff(main) < FAR)
            && [self.ym2612_mclk_cycles, self.last_ym2612_drain_mclk]
                .iter()
                .all(|&c| c <= self.z80_mclk_cycles && self.z80_mclk_cycles - c < FAR)
    }
}
