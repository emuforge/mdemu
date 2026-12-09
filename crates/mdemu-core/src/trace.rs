//! For developers, and only with the `trace` feature: what a Mega CD game reads, where it waits and
//! which BIOS calls it makes (`docs/development.md`). No build that is published or timed has it.
//!
//! It has the places of instructions, the addresses that they read, and registers at BIOS calls. **It
//! has no instructions, and reads nothing from a game's memory for the log.** A register can still hold
//! some of a game's data, such as when an interrupt calls the BIOS while it unpacks something, so
//! logs are not published. A [`Value`] can give one place something else to read. That is only a
//! test, and no fix.
//!
//! Each thread has its own trace, so a thread runs one console while it traces. The core skips some
//! waiting loops, so these are counted too few times.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Range;

/// The sub CPU's BIOS is below this in its memory, and so is its part that the console sees.
pub(crate) const SUB_BIOS_END: u32 = 0x6000;
/// The console's BIOS is below this.
const BIOS_END: u32 = 0x2_0000;

/// Who reads where the BIOS is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Reader {
    /// The console, its BIOS.
    Console,
    /// The console, the sub CPU's BIOS.
    Window,
    /// The sub CPU, its own BIOS.
    Sub,
    /// The console's DMA. Nothing else is given to it.
    Dma,
}

impl Reader {
    fn cpu(self) -> Cpu {
        if self == Self::Sub { Cpu::Sub } else { Cpu::Console }
    }
}

/// One of the two processors.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Cpu {
    /// The console's.
    Console,
    /// The Mega CD's.
    Sub,
}

impl Cpu {
    /// Which bits of an address it has.
    fn mask(self) -> u32 {
        if self == Self::Sub { 0xF_FFFF } else { 0xFF_FFFF }
    }

    /// Whether what it runs there is a game's code, and not the BIOS's.
    fn is_game(self, place: u32) -> bool {
        place >= if self == Self::Sub { SUB_BIOS_END } else { BIOS_END }
    }
}

/// What one place reads instead at one address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Value {
    /// Who reads it.
    pub reader: Reader,
    /// Where the instruction is.
    pub place: u32,
    /// The address of the word, which is even.
    pub address: u32,
    /// The whole word, also when only one of its bytes is read.
    pub word: u16,
}

/// What is traced. Frames count from 0.
#[derive(Clone, Debug, Default)]
pub struct Options {
    /// What games' own code reads as data where the BIOS is.
    pub bios_reads: bool,
    /// What each place reads in these frames, in all memory.
    pub repeats: Range<u32>,
    /// BIOS calls in these frames.
    pub calls: Range<u32>,
    /// What is read instead.
    pub values: Vec<Value>,
}

/// How often something was read, and in which frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Times {
    /// How often.
    pub count: u64,
    /// The first frame.
    pub first: u32,
    /// The last frame.
    pub last: u32,
}

/// What one place read at one address.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Read<By> {
    /// Who read it.
    pub by: By,
    /// Where the instruction is.
    pub place: u32,
    /// What was read.
    pub address: u32,
    /// How often.
    pub times: Times,
}

/// A game's call of the BIOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Call {
    /// The frame.
    pub frame: u32,
    /// Who called.
    pub cpu: Cpu,
    /// Where the call is.
    pub place: u32,
    /// What it called, such as $2C4 on the console or $5F22 on the sub CPU.
    pub to: u32,
    /// D0 to D2. D0 has the number of many of the sub CPU's calls.
    pub d: [u32; 3],
    /// A0 to A2.
    pub a: [u32; 3],
}

/// What was found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// Of games' own code where the BIOS is.
    pub bios_reads: Vec<Read<Reader>>,
    /// Of all that was read, for the frames that were asked for. What was read most often is first.
    pub repeats: Vec<Read<Cpu>>,
    /// The calls, one after another.
    pub calls: Vec<Call>,
    /// How often each of [`Options::values`] was read. **A test where this is 0 shows nothing.**
    pub used: Vec<u64>,
}

#[derive(Default)]
struct Trace {
    options: Options,
    frame: u32,
    /// Where each processor's instruction is.
    places: [u32; 2],
    dma: bool,
    /// What the instruction has read: the BIOS, and everything.
    bios: [Vec<(Reader, u32)>; 2],
    all: [Vec<u32>; 2],
    bios_reads: BTreeMap<(Reader, u32, u32), Times>,
    repeats: BTreeMap<(Cpu, u32, u32), Times>,
    calls: Vec<Call>,
    used: Vec<u64>,
}

thread_local! {
    static TRACE: RefCell<Option<Trace>> = const { RefCell::new(None) };
}

fn with(work: impl FnOnce(&mut Trace)) {
    TRACE.with_borrow_mut(|trace| trace.as_mut().map(work));
}

fn add<Key: Ord>(all: &mut BTreeMap<Key, Times>, key: Key, frame: u32) {
    let times = all.entry(key).or_insert(Times { count: 0, first: frame, last: frame });
    (times.count, times.last) = (times.count + 1, frame);
}

fn sorted<By: Copy>(all: BTreeMap<(By, u32, u32), Times>) -> Vec<Read<By>> {
    let read = |((by, place, address), times)| Read { by, place, address, times };
    all.into_iter().map(read).collect()
}

/// This thread is traced from now on, from frame 0.
pub fn start(options: Options) {
    let used = vec![0; options.values.len()];
    TRACE.set(Some(Trace { options, used, ..Trace::default() }));
}

/// The frame that runs next.
pub fn set_frame(frame: u32) {
    with(|trace| trace.frame = frame);
}

/// Ends the trace, and gives what was found.
pub fn finish() -> Report {
    let trace = TRACE.take().unwrap_or_default();
    let mut repeats = sorted(trace.repeats);
    repeats.sort_by_key(|read| std::cmp::Reverse(read.times.count));
    Report { bios_reads: sorted(trace.bios_reads), repeats, calls: trace.calls, used: trace.used }
}

/// A processor's next instruction is there.
pub(crate) fn before(cpu: Cpu, place: u32) {
    with(|trace| trace.places[cpu as usize] = place & cpu.mask());
}

/// It ran, and the next one is at `to`.
pub(crate) fn after(cpu: Cpu, to: u32, d: [u32; 8], a: [u32; 7]) {
    with(|trace| trace.after(cpu, to & cpu.mask(), d, a));
}

/// Whether the console's DMA reads, and not its processor.
pub(crate) fn set_dma(dma: bool) {
    with(|trace| trace.dma = dma);
}

/// A processor reads there, also its program.
pub(crate) fn read(cpu: Cpu, address: u32) {
    with(|trace| {
        if trace.options.repeats.contains(&trace.frame) {
            trace.all[cpu as usize].push(address & cpu.mask());
        }
    });
}

/// The word at an address where the BIOS is, which can be odd, as it is read.
pub(crate) fn read_bios(reader: Reader, address: u32, word: u16) -> u16 {
    let mut given = word;
    with(|trace| given = trace.read_bios(reader, address, word));
    given
}

impl Trace {
    fn read_bios(&mut self, reader: Reader, address: u32, word: u16) -> u16 {
        let cpu = reader.cpu();
        let place = self.places[cpu as usize];
        if self.dma && cpu == Cpu::Console {
            if self.options.bios_reads {
                add(&mut self.bios_reads, (Reader::Dma, place, address), self.frame);
            }
            return word;
        }
        if !cpu.is_game(place) {
            return word;
        }
        if self.options.bios_reads {
            self.bios[cpu as usize].push((reader, address));
        }
        let wanted = (reader, place, address & !1);
        let is_it = |value: &Value| (value.reader, value.place, value.address) == wanted;
        let Some(n) = self.options.values.iter().position(is_it) else { return word };
        self.used[n] += 1;
        self.options.values[n].word
    }

    fn after(&mut self, cpu: Cpu, to: u32, d: [u32; 8], a: [u32; 7]) {
        let place = self.places[cpu as usize];
        // An instruction has at most 10 bytes
        let jumped = !(place..=place + 10).contains(&to);
        let target = to..to + 16;
        for (reader, address) in std::mem::take(&mut self.bios[cpu as usize]) {
            // Then it read where it goes on, or a vector, and the game did not ask for that
            let processor = jumped
                && reader != Reader::Window
                && (address < 0x100 || target.contains(&address));
            if !processor {
                add(&mut self.bios_reads, (reader, place, address), self.frame);
            }
        }
        for address in std::mem::take(&mut self.all[cpu as usize]) {
            // What is there is its program
            if !(place..place + 16).contains(&address) && !target.contains(&address) {
                add(&mut self.repeats, (cpu, place, address), self.frame);
            }
        }
        let is_call = match cpu {
            Cpu::Console => (0x280..0x400).contains(&to) && to.is_multiple_of(4),
            Cpu::Sub => matches!(to, 0x5F0A | 0x5F10 | 0x5F16 | 0x5F1C | 0x5F22),
        };
        if is_call && cpu.is_game(place) && self.options.calls.contains(&self.frame) {
            let (d, a) = ([d[0], d[1], d[2]], [a[0], a[1], a[2]]);
            self.calls.push(Call { frame: self.frame, cpu, place, to, d, a });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs an instruction at `place` that reads those and goes on at `to`.
    fn step(cpu: Cpu, place: u32, to: u32, reads: &[(Reader, u32)]) -> Vec<u16> {
        before(cpu, place);
        let read = |&(reader, address)| {
            read(cpu, address);
            read_bios(reader, address, 0x1234)
        };
        let words = reads.iter().map(read).collect();
        after(cpu, to, [1, 2, 3, 4, 5, 6, 7, 8], [11, 12, 13, 14, 15, 16, 17]);
        words
    }

    #[test]
    fn only_what_a_game_reads_as_data_is_found() {
        start(Options { bios_reads: true, ..Options::default() });
        set_frame(7);
        // The BIOS itself
        step(Cpu::Console, 0x400, 0x404, &[(Reader::Console, 0x18E)]);
        step(Cpu::Sub, 0x1000, 0x1004, &[(Reader::Sub, 0x1F0)]);
        // A jump to the BIOS, and an interrupt, which reads its vector
        step(Cpu::Console, 0xFF_0000, 0x2C4, &[(Reader::Console, 0x2C4)]);
        step(Cpu::Console, 0xFF_0000, 0xFF_FD06, &[(Reader::Console, 0x78)]);
        assert_eq!(finish().bios_reads, []);

        start(Options { bios_reads: true, ..Options::default() });
        set_frame(7);
        // The upper byte of a place is not connected, and a vector can be data too
        step(Cpu::Console, 0xFFFF_0000, 0xFFFF_0004, &[(Reader::Console, 0)]);
        set_frame(9);
        step(Cpu::Console, 0xFF_0000, 0xFF_0004, &[(Reader::Console, 0)]);
        // Data that a jump has read, such as an address
        step(Cpu::Sub, 0x6000, 0x8000, &[(Reader::Sub, 0x5F84)]);
        step(Cpu::Console, 0xFF_0000, 0xFF_8000, &[(Reader::Window, 0x10)]);
        set_dma(true);
        before(Cpu::Console, 0x900);
        assert_eq!(read_bios(Reader::Console, 2, 5), 5);
        set_dma(false);
        let found = finish().bios_reads;
        let once = |by, place, address| Read {
            by,
            place,
            address,
            times: Times { count: 1, first: 9, last: 9 },
        };
        let twice = Times { count: 2, first: 7, last: 9 };
        let null = Read { by: Reader::Console, place: 0xFF_0000, address: 0, times: twice };
        assert_eq!(
            found,
            [
                null,
                once(Reader::Window, 0xFF_0000, 0x10),
                once(Reader::Sub, 0x6000, 0x5F84),
                once(Reader::Dma, 0x900, 2),
            ]
        );
    }

    #[test]
    fn a_value_is_only_for_its_place_address_and_reader() {
        let value = |place| Value { reader: Reader::Sub, place, address: 0x5E80, word: 0x0101 };
        start(Options { values: vec![value(0x6010), value(0x7000)], ..Options::default() });
        let reads = [(Reader::Sub, 0x5E80), (Reader::Sub, 0x5E81), (Reader::Sub, 0x5E82)];
        assert_eq!(step(Cpu::Sub, 0x6010, 0x6014, &reads), [0x0101, 0x0101, 0x1234]);
        assert_eq!(step(Cpu::Sub, 0x6020, 0x6024, &reads), [0x1234; 3]);
        assert_eq!(step(Cpu::Console, 0xFF_6010, 0xFF_6014, &[(Reader::Window, 0x5E80)]), [0x1234]);
        // The second one was never used, and that has to be seen
        assert_eq!(finish().used, [2, 0]);
        // Without a trace, nothing changes
        assert_eq!(step(Cpu::Sub, 0x6010, 0x6014, &reads), [0x1234; 3]);
    }

    #[test]
    fn what_is_read_again_and_again_is_first_and_a_program_is_not_there() {
        start(Options { repeats: 5..7, ..Options::default() });
        let flag = [(Reader::Console, 0xFF_0000), (Reader::Console, 0xA1_200F)];
        for frame in 4..8 {
            set_frame(frame);
            step(Cpu::Console, 0xFF_0000, 0xFF_0006, &flag);
            step(Cpu::Console, 0xFF_0000, 0xFF_0006, &flag);
            step(Cpu::Console, 0xFF_0100, 0xFF_0000, &[(Reader::Console, 0xFF_0002)]);
            step(Cpu::Sub, 0x6000, 0x6004, &[(Reader::Sub, 0x9000)]);
        }
        let found: Vec<_> = finish().repeats;
        let times = |count| Times { count, first: 5, last: 6 };
        let flag = Read { by: Cpu::Console, place: 0xFF_0000, address: 0xA1_200F, times: times(4) };
        let sub = Read { by: Cpu::Sub, place: 0x6000, address: 0x9000, times: times(2) };
        assert_eq!(found, [flag, sub]);
    }

    #[test]
    fn only_games_calls_are_found_and_have_their_registers() {
        start(Options { calls: 0..2, ..Options::default() });
        step(Cpu::Console, 0xFF_0000, 0x378, &[]);
        step(Cpu::Console, 0x900, 0x2C4, &[]);
        step(Cpu::Console, 0xFF_0000, 0x37A, &[]);
        step(Cpu::Sub, 0x6000, 0x5F1C, &[]);
        step(Cpu::Sub, 0x6000, 0x5F22, &[]);
        set_frame(2);
        step(Cpu::Console, 0xFF_0000, 0x378, &[]);
        let call =
            |cpu, place, to| Call { frame: 0, cpu, place, to, d: [1, 2, 3], a: [11, 12, 13] };
        let expected = [
            call(Cpu::Console, 0xFF_0000, 0x378),
            call(Cpu::Sub, 0x6000, 0x5F1C),
            call(Cpu::Sub, 0x6000, 0x5F22),
        ];
        assert_eq!(finish().calls, expected);
    }
}
