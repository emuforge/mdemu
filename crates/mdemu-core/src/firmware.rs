//! For developers, and only with the `firmware` feature: the console's own program, from a dump of a
//! developer's own console, in place of ours, and what is needed to watch it where it meets the game
//! (the harness's `guides/firmware.md`; `docs/development.md`, "Watching the original"). It holds no
//! bytes and no knowledge of the original. Without the feature, these are empty and do nothing, and
//! no build that is published or timed has it.

/// What the console reads where its boot code is: ours, or with the feature a dump.
#[derive(Clone, Debug, Default)]
pub struct Slot {
    /// The dump, when there is one.
    #[cfg(feature = "firmware")]
    pub dump: Option<std::sync::Arc<[u8]>>,
}

impl Slot {
    /// The dump's word at this even address, when there is a dump.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn word(&self, address: u32) -> Option<u16> {
        #[cfg(feature = "firmware")]
        if let Some(dump) = &self.dump {
            let byte = |at: usize| dump.get(at).copied().unwrap_or(0xFF);
            let at = address as usize;
            return Some(u16::from_be_bytes([byte(at), byte(at + 1)]));
        }
        let _ = address;
        None
    }
}

/// The addresses of the console's program that are read as data, and not fetched as code, while
/// they are noted: by the console (its ROM) and by the sub CPU (what it runs in PRG RAM, which the
/// original copies there from its ROM).
#[derive(Clone, Debug, Default)]
pub struct Reads {
    /// The console's reads of its ROM, by its processor or by DMA.
    #[cfg(feature = "firmware")]
    pub rom: Option<Vec<u32>>,
    /// The sub CPU's reads of PRG RAM below the game's part.
    #[cfg(feature = "firmware")]
    pub sub: Option<Vec<u32>>,
}

impl Reads {
    /// The console read `bytes` bytes of its ROM at `address`.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn rom(&mut self, address: u32, bytes: u32) {
        #[cfg(feature = "firmware")]
        if let Some(noted) = &mut self.rom {
            noted.extend((0..bytes).map(|i| (address & 0x1FFFF) + i));
        }
        let _ = (address, bytes);
    }

    /// The sub CPU read `bytes` bytes of PRG RAM at `address`.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn sub(&mut self, address: u32, bytes: u32) {
        #[cfg(feature = "firmware")]
        if let Some(noted) = &mut self.sub
            && address < crate::firmware::SUB_PROGRAM_END
        {
            noted.extend((0..bytes).map(|i| address + i));
        }
        let _ = (address, bytes);
    }
}

/// Below this, PRG RAM has the program of the console's that runs on the sub CPU, and its
/// variables. A game's program starts here.
pub const SUB_PROGRAM_END: u32 = 0x6000;

/// How many port or memory events a single watched sub CPU call keeps.
#[cfg(feature = "firmware")]
pub const SUB_WATCH_MAX_OPS: usize = 64;

/// Which sub CPU BIOS calls [`SubWatch`] records.
#[cfg(feature = "firmware")]
#[derive(Clone, Copy, Debug, Default)]
pub struct SubWatchFilter {
    /// Only calls entering this address (e.g. `$5F22` or `$5F16`), when set.
    pub entry: Option<u32>,
    /// Only calls whose low byte of `D0` matches this value, when set.
    pub cmd: Option<u8>,
    /// Maximum number of calls to record.
    pub limit: usize,
}

/// One watched sub CPU call into the BIOS area (`< $6000`), observed strictly at its boundary.
///
/// No instructions inside `< $6000` are logged, and any output value that could have come from a
/// byte read below `$6000` is hidden via `hidden` / `bulk`.
#[cfg(feature = "firmware")]
#[derive(Clone, Debug)]
pub struct SubCallLog {
    /// Frame when the call was entered.
    pub frame: u32,
    /// Target address in `< $6000` (e.g. `$5F22`, `$5F16`).
    pub entry: u32,
    /// Caller PC in game code (`>= $6000`).
    pub from: u32,
    /// Sub CPU cycles elapsed while inside the call.
    pub cycles: u64,
    /// Whether the call returned to game code at the expected stack pointer.
    pub returned: bool,
    /// Registers on entry.
    pub in_d: [u32; 8],
    /// Address registers on entry.
    pub in_a: [u32; 7],
    /// Status register on entry.
    pub in_sr: u16,
    /// Registers on return.
    pub out_d: [u32; 8],
    /// Address registers on return.
    pub out_a: [u32; 7],
    /// Status register on return.
    pub out_sr: u16,
    /// Up to 16 bytes of game memory at `in_a[0]` on entry (empty if `< $6000`).
    pub in_a0: Vec<u8>,
    /// Up to 16 bytes of game memory at `in_a[1]` on entry (empty if `< $6000`).
    pub in_a1: Vec<u8>,
    /// Hardware register reads (`$FF8000..$FF80FF`) during the call: `(address, value, word)`.
    pub port_reads: Vec<(u32, u16, bool)>,
    /// Hardware register writes (`$FF8000..$FF80FF`) during the call: `(address, value, word)`.
    pub port_writes: Vec<(u32, u16, bool)>,
    /// Writes to game memory (`>= $6000`: PRG RAM, Word RAM, Backup RAM): `(address, value, word)`.
    pub game_writes: Vec<(u32, u16, bool)>,
    /// Distinct byte values read as data from `< $6000` during the call (used only to hide values).
    pub hidden: std::collections::BTreeSet<u8>,
    /// Total bytes read as data from `< $6000` during the call.
    pub sub_reads: usize,
}

#[cfg(feature = "firmware")]
#[derive(Clone, Debug)]
struct ActiveSubCall {
    log: SubCallLog,
    back_sp: u32,
    start_cycles: u64,
}

/// Watches sub CPU calls into `< $6000` at their boundary without logging BIOS instructions or bytes.
#[derive(Clone, Debug, Default)]
pub struct SubWatch {
    #[cfg(feature = "firmware")]
    active: bool,
    #[cfg(feature = "firmware")]
    frame: u32,
    #[cfg(feature = "firmware")]
    filter: SubWatchFilter,
    #[cfg(feature = "firmware")]
    current: Option<ActiveSubCall>,
    #[cfg(feature = "firmware")]
    events: Vec<SubCallLog>,
}

impl SubWatch {
    /// Whether boundary watching is enabled on the sub CPU.
    #[inline(always)]
    #[must_use]
    pub const fn is_active(&self) -> bool {
        #[cfg(feature = "firmware")]
        {
            self.active
        }
        #[cfg(not(feature = "firmware"))]
        {
            false
        }
    }

    /// Starts watching sub CPU calls matching `filter`.
    #[cfg(feature = "firmware")]
    pub fn start(&mut self, filter: SubWatchFilter) {
        self.active = true;
        self.frame = 0;
        self.filter = filter;
        self.current = None;
        self.events.clear();
    }

    /// Sets the current frame number for recorded calls.
    #[cfg(feature = "firmware")]
    pub fn set_frame(&mut self, frame: u32) {
        self.frame = frame;
    }

    /// Stops watching and returns all recorded calls.
    #[cfg(feature = "firmware")]
    pub fn take(&mut self) -> Vec<SubCallLog> {
        self.active = false;
        self.current = None;
        std::mem::take(&mut self.events)
    }

    /// Notes a sub CPU data read (not an instruction fetch) while a call is active.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn note_read(&mut self, address: u32, value: u16, word: bool) {
        #[cfg(feature = "firmware")]
        if let Some(active) = &mut self.current {
            let addr = address & 0xFF_FFFF;
            if addr < SUB_PROGRAM_END {
                if word {
                    let [hi, lo] = value.to_be_bytes();
                    active.log.hidden.insert(hi);
                    active.log.hidden.insert(lo);
                    active.log.sub_reads += 2;
                } else {
                    active.log.hidden.insert(value as u8);
                    active.log.sub_reads += 1;
                }
            } else if (0xFF_8000..0xFF_8100).contains(&addr)
                && active.log.port_reads.len() < SUB_WATCH_MAX_OPS
            {
                active.log.port_reads.push((addr, value, word));
            }
        }
        let _ = (address, value, word);
    }

    /// Notes a sub CPU write while a call is active.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn note_write(&mut self, address: u32, value: u16, word: bool) {
        #[cfg(feature = "firmware")]
        if let Some(active) = &mut self.current {
            let addr = address & 0xFF_FFFF;
            if (0xFF_8000..0xFF_8100).contains(&addr) {
                if active.log.port_writes.len() < SUB_WATCH_MAX_OPS {
                    active.log.port_writes.push((addr, value, word));
                }
            } else if ((SUB_PROGRAM_END..0x0E_0000).contains(&addr)
                || (0xFE_0000..0xFE_4000).contains(&addr))
                && !(active.back_sp.saturating_sub(256)..active.back_sp).contains(&addr)
                && active.log.game_writes.len() < SUB_WATCH_MAX_OPS
            {
                active.log.game_writes.push((addr, value, word));
            }
        }
        let _ = (address, value, word);
    }

    /// Called after each sub CPU instruction when watching is active.
    #[cfg(feature = "firmware")]
    #[allow(clippy::too_many_arguments)]
    pub fn after_step(
        &mut self,
        from: u32,
        to: u32,
        opcode: u16,
        was_interrupt: bool,
        sp: u32,
        cycles: u64,
        d: [u32; 8],
        a: [u32; 7],
        sr: u16,
        read_game_bytes: impl Fn(u32) -> Vec<u8>,
    ) {
        let from = from & 0xF_FFFF;
        let to = to & 0xF_FFFF;
        let sp = sp & 0xF_FFFF;

        if let Some(active) = &mut self.current {
            let elapsed = cycles.saturating_sub(active.start_cycles);
            let returned = to >= SUB_PROGRAM_END && sp >= active.back_sp;
            if returned || elapsed > 2_000_000 {
                let mut finished = self.current.take().unwrap();
                finished.log.cycles = elapsed;
                finished.log.returned = returned;
                finished.log.out_d = d;
                finished.log.out_a = a;
                finished.log.out_sr = sr;
                self.events.push(finished.log);
            }
            return;
        }

        if was_interrupt
            || from < SUB_PROGRAM_END
            || to >= SUB_PROGRAM_END
            || self.events.len() >= self.filter.limit
        {
            return;
        }
        // Ignore RTS/RTE/RTR returning into BIOS
        if matches!(opcode, 0x4E73 | 0x4E75 | 0x4E77) {
            return;
        }
        if self.filter.entry.is_some_and(|want| want != to) {
            return;
        }
        if self.filter.cmd.is_some_and(|want| want != (d[0] & 0xFF) as u8) {
            return;
        }
        let back_sp = if opcode & 0xFFC0 == 0x4E80 || opcode & 0xFF00 == 0x6100 {
            sp.wrapping_add(4) & 0xF_FFFF
        } else if opcode & 0xFFC0 == 0x4EC0
            || opcode & 0xF000 == 0x6000
            || opcode & 0xF0F8 == 0x50C8
        {
            sp
        } else {
            sp.wrapping_add(6) & 0xF_FFFF
        };
        let in_a0 = read_game_bytes(a[0]);
        let in_a1 = read_game_bytes(a[1]);
        self.current = Some(ActiveSubCall {
            log: SubCallLog {
                frame: self.frame,
                entry: to,
                from,
                cycles: 0,
                returned: false,
                in_d: d,
                in_a: a,
                in_sr: sr,
                out_d: [0; 8],
                out_a: [0; 7],
                out_sr: 0,
                in_a0,
                in_a1,
                port_reads: Vec::new(),
                port_writes: Vec::new(),
                game_writes: Vec::new(),
                hidden: std::collections::BTreeSet::new(),
                sub_reads: 0,
            },
            back_sp,
            start_cycles: cycles,
        });
    }
}

/// What the console's processor wrote to the ports of the Mega CD, the controllers and the VDP
/// ($A10000-$A1FFFF and $C00000-$DFFFFF), in order, since it was last cleared: the first
/// [`Writes::MOST`], and how many there were.
#[derive(Clone, Debug, Default)]
pub struct Writes {
    /// Each: the address, the value, and whether it was a word.
    #[cfg(feature = "firmware")]
    pub log: Vec<(u32, u16, bool)>,
    /// How many there were.
    #[cfg(feature = "firmware")]
    pub count: u32,
    /// Whether the places of memory that it writes are noted.
    #[cfg(feature = "firmware")]
    pub on: bool,
    /// Each place of memory that it wrote while that was on: which memory, as [`Written`] has
    /// them, and where in it, as it is kept.
    #[cfg(feature = "firmware")]
    pub memory: Vec<(Written, u32)>,
}

/// A memory that the console's processor writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Written {
    /// Its own RAM, from $FF0000.
    Ram,
    /// Word RAM, as it is kept.
    WordRam,
    /// PRG RAM.
    PrgRam,
}

impl Writes {
    /// How many are kept.
    pub const MOST: usize = 256;

    /// The processor wrote `bytes` bytes to this memory at this place.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn note_memory(&mut self, memory: Written, at: u32, bytes: u32) {
        #[cfg(feature = "firmware")]
        if self.on {
            self.memory.extend((0..bytes).map(|i| (memory, at + i)));
        }
        let _ = (memory, at, bytes);
    }

    /// The processor wrote this.
    #[inline(always)]
    #[allow(clippy::unused_self)]
    pub fn note(&mut self, address: u32, value: u16, word: bool) {
        #[cfg(feature = "firmware")]
        {
            let address = address & 0xFF_FFFF;
            if address >= 0xE0_0000 {
                self.note_memory(Written::Ram, address & 0xFFFF, if word { 2 } else { 1 });
            } else if self.on
                && ((0xA1_0000..0xA2_0000).contains(&address)
                    || (0xC0_0000..0xE0_0000).contains(&address))
            {
                self.count += 1;
                if self.log.len() < Self::MOST {
                    self.log.push((address, value, word));
                }
            }
        }
        let _ = (address, value, word);
    }
}
