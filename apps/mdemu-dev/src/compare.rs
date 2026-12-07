//! `compare`, only in a build with the `firmware` feature: the Mega CD's BIOS, from a dump of the
//! developer's own console, against ours, call by call, watched only where it meets the game
//! (forge's `forge-firmware`, the harness's `guides/firmware.md`; `docs/development.md`, "Watching
//! the original"). This is what forge-firmware needs to know of the Mega CD.
//!
//! What is watched is the console's processor and its calls into the boot ROM, from $000000 to
//! $01FFFF and its mirrors, and into the table of 30 jumps of six bytes at $FFFD00 that the BIOS
//! writes at power on, through which interrupts and some calls go. Each jump is the BIOS's own code
//! while it goes into the ROM, and the game's when the game changed it: so a call is seen where it
//! goes into the table, an interrupt is a call when its jump goes into the ROM, and ours has its own
//! jumps there in place of the original's. The table is compared as which jumps go into the ROM,
//! and where the others go. The sub CPU runs the original's program in both copies: what the
//! original copies to PRG RAM below $6000 is never compared, and the sub CPU's reads of it only hide
//! values ([`forge_firmware::Watched::take_other_reads`]).

use std::borrow::Cow;
use std::sync::Arc;

use forge_firmware::{Call, Known, Memory, Register, Watched, Write};
use mdemu_core::firmware::Written;
use mdemu_core::{CpuState, MegaDrive, Pad, Region};

/// The dumps that this is known to work with. The names are those of the list of BIOS files of
/// libretro's Genesis Plus GX page, whose MD5s these files have too.
pub const KNOWN: [Known; 3] = [
    Known { sha1: "5adb6c3af218c60868e6b723ec47e36bbdf5e6f0", name: "Sega CD US BIOS" },
    Known { sha1: "f891e0ea651e2232af0c5c4cb46a0cae2ee8f356", name: "Mega CD EU BIOS" },
    Known { sha1: "4846f448160059a7da0215a5df12ca160f26dd69", name: "Mega CD JP BIOS" },
];

/// Which region a known dump is for.
pub fn region_of(name: &str) -> Option<Region> {
    match name {
        "Sega CD US BIOS" => Some(Region::Americas),
        "Mega CD EU BIOS" => Some(Region::Europe),
        "Mega CD JP BIOS" => Some(Region::Japan),
        _ => None,
    }
}

/// The size of a dump.
pub const SIZE: usize = 0x2_0000;

/// A flag on an address of PRG RAM, for [`Watched::firmware_byte`].
const SUB: u32 = 0x8000_0000;

/// The table of jumps, and its length.
const JUMPS: u32 = 0xFF_FD00;
const JUMPS_END: u32 = JUMPS + 30 * 6;

/// Where the sub CPU's part ends in PRG RAM ([`mdemu_core::firmware::SUB_PROGRAM_END`]).
const SUB_END: usize = mdemu_core::firmware::SUB_PROGRAM_END as usize;

/// Player 1's buttons as a number, and back.
pub fn encode(pad: Pad) -> u32 {
    [
        pad.up, pad.down, pad.left, pad.right, pad.a, pad.b, pad.c, pad.x, pad.y, pad.z, pad.start,
        pad.mode,
    ]
    .iter()
    .enumerate()
    .fold(0, |bits, (i, &on)| bits | u32::from(on) << i)
}

fn decode(bits: u32) -> Pad {
    let on = |i: u32| bits >> i & 1 != 0;
    Pad {
        up: on(0),
        down: on(1),
        left: on(2),
        right: on(3),
        a: on(4),
        b: on(5),
        c: on(6),
        x: on(7),
        y: on(8),
        z: on(9),
        start: on(10),
        mode: on(11),
    }
}

/// The console, running the original.
#[derive(Clone)]
pub struct MegaCd {
    console: MegaDrive,
    /// The last step was the start of an interrupt.
    interrupt: bool,
    /// The first word of the last instruction.
    opcode: u16,
    /// The sub CPU's reads of its part of PRG RAM, with [`SUB`].
    other: Vec<u32>,
    /// Where each of our jumps goes, as our BIOS writes them.
    ours: [u32; 30],
}

impl MegaCd {
    /// The console, with the dump in place of our BIOS from power on.
    /// `ours` is the same console after it ran a few frames with our BIOS, which wrote its jumps.
    ///
    /// # Errors
    /// When ours has no table of jumps.
    pub fn new(mut console: MegaDrive, dump: Arc<[u8]>, ours: &MegaDrive) -> Result<Self, String> {
        let mut jumps = [0; 30];
        for (n, target) in jumps.iter_mut().enumerate() {
            *target = jump(ours.ram(), n).ok_or("our BIOS has not written its jumps")?;
        }
        console.set_firmware(Some(dump));
        console.power_on_again();
        Ok(Self { console, interrupt: false, opcode: 0, other: Vec::new(), ours: jumps })
    }
}

/// Whether our BIOS wrote its table of jumps.
pub fn has_jumps(console: &MegaDrive) -> bool {
    (0..30).all(|n| jump(console.ram(), n).is_some())
}

/// Where the jump `n` of the table goes, when it is one.
fn jump(ram: &[u16], n: usize) -> Option<u32> {
    let at = (JUMPS as usize & 0xFFFF) / 2 + 3 * n;
    let words = ram.get(at..at + 3)?;
    (words[0] == 0x4EF9).then(|| u32::from(words[1]) << 16 | u32::from(words[2]))
}

/// Whether an address is in the table of jumps.
fn in_jumps(address: u32) -> bool {
    (JUMPS..JUMPS_END).contains(&(address & 0xFF_FFFF))
}

/// Whether the console's processor is in the boot ROM.
fn rom(address: u32) -> bool {
    address & 0xFF_FFFF < 0x40_0000 && address & 0x22_0000 == 0
}

/// `mine` with the byte at `at` (even: the high one) from `theirs`.
fn take_byte(mine: u16, theirs: u16, at: usize) -> u16 {
    let mask = if at & 1 == 0 { 0xFF00 } else { 0x00FF };
    mine & !mask | theirs & mask
}

fn bytes(words: &[u16]) -> Vec<u8> {
    words.iter().flat_map(|word| word.to_be_bytes()).collect()
}

impl Watched for MegaCd {
    fn begin_frame(&mut self, input: u32) -> u64 {
        self.console.set_watched_pads([decode(input), Pad::default()]);
        self.console.mclk_cycles() + self.console.frame_mclk_cycles()
    }

    fn end_frame(&mut self) {
        self.console.catch_up();
    }

    fn step(&mut self) -> bool {
        let inside = self.in_firmware(self.console.cpu_pc());
        let stepped = self.console.step_watched();
        (self.interrupt, self.opcode) = (stepped.interrupt, stepped.opcode);
        // What the sub CPU did is seen where a call starts and ends
        if self.in_firmware(self.console.cpu_pc()) != inside {
            self.console.catch_up();
        }
        stepped.interrupt
    }

    fn cycles(&self) -> u64 {
        self.console.mclk_cycles()
    }

    fn frame_cycles(&self) -> u64 {
        self.console.frame_mclk_cycles()
    }

    fn pc(&self) -> u32 {
        self.console.cpu_pc() & 0xFF_FFFF
    }

    fn sp(&self) -> u32 {
        self.console.cpu_sp() & 0xFF_FFFF
    }

    fn in_firmware(&self, address: u32) -> bool {
        if in_jumps(address) {
            let n = ((address & 0xFF_FFFF) - JUMPS) / 6;
            return jump(self.console.ram(), n as usize).is_some_and(rom);
        }
        rom(address)
    }

    fn entered(&self, from: u32) -> Option<Call> {
        let pc = self.pc();
        if !self.in_firmware(pc) || self.in_firmware(from) {
            return None;
        }
        let sp = self.sp();
        if self.interrupt {
            // An interrupt that goes to a jump of the BIOS's: the status register and the return
            // address are on the stack. One that goes straight into the ROM is not followed, as
            // ours has its own places there.
            return in_jumps(pc).then_some(Call {
                entry: pc,
                from: from & 0xFF_FFFF,
                back: sp.wrapping_add(6),
            });
        }
        let op = self.opcode;
        let back = match op {
            // RTS, RTE and RTR go back into it
            0x4E73 | 0x4E75 | 0x4E77 => return None,
            // JSR and BSR leave their return address
            _ if op & 0xFFC0 == 0x4E80 || op & 0xFF00 == 0x6100 => sp.wrapping_add(4),
            // JMP, BRA, Bcc and DBcc leave nothing
            _ if op & 0xFFC0 == 0x4EC0 || op & 0xF000 == 0x6000 || op & 0xF0F8 == 0x50C8 => sp,
            // TRAP and the other exceptions leave the status register and the return address
            _ => sp.wrapping_add(6),
        };
        Some(Call { entry: pc, from: from & 0xFF_FFFF, back })
    }

    fn registers(&self) -> Vec<Register> {
        let state = self.console.cpu_state();
        let long = |name, value: u32| Register {
            name,
            value: value.into(),
            bytes: 4,
            compared: 0xFFFF_FFFF,
        };
        const D: [&str; 8] = ["D0", "D1", "D2", "D3", "D4", "D5", "D6", "D7"];
        const A: [&str; 7] = ["A0", "A1", "A2", "A3", "A4", "A5", "A6"];
        let mut out: Vec<Register> = D.iter().zip(state.data).map(|(n, v)| long(n, v)).collect();
        out.extend(A.iter().zip(state.address).map(|(n, v)| long(n, v)));
        // Trace, supervisor, the interrupt mask and the condition codes
        out.push(Register { name: "SR", value: state.sr.into(), bytes: 2, compared: 0xA71F });
        // Shown with what a call is given, and compared as where it goes back to
        out.push(Register { name: "SP", value: self.sp().into(), bytes: 4, compared: 0 });
        out
    }

    fn take_registers(&mut self, from: &Self) {
        let state: CpuState = from.console.cpu_state();
        self.console.set_cpu_state(&state);
    }

    fn memories(&self) -> Vec<Memory<'_>> {
        let (vram, cram, vsram, vdp) = self.console.video_memories();
        // The table of jumps: 0 for each one that goes into the ROM, where ours has other places
        let mut ram = bytes(self.console.ram());
        let mut jumps = Vec::with_capacity(30 * 6);
        for n in 0..30 {
            let at = (JUMPS as usize & 0xFFFF) + 6 * n;
            let slot = &mut ram[at..at + 6];
            if jump(self.console.ram(), n).is_some_and(rom) {
                slot[2..].fill(0);
            }
            jumps.extend_from_slice(slot);
            slot.fill(0);
        }
        let shared = self.console.shared_words();
        let prg = self.console.prg_ram().unwrap_or_default();
        let memory = |name, base, data: Vec<u8>, followed| Memory {
            name,
            base,
            bytes: Cow::Owned(data),
            stack: false,
            followed,
        };
        vec![
            Memory { stack: true, ..memory("ram", 0xFF_0000, ram, true) },
            memory("jumps", JUMPS, jumps, false),
            memory("vram", 0, vram.to_vec(), false),
            memory("cram", 0, bytes(cram), false),
            memory("vsram", 0, bytes(vsram), false),
            memory("vdp", 0, vdp, false),
            memory("shared", 0xA1_200E, shared.to_vec(), true),
            memory("word", 0, self.console.word_ram().to_vec(), true),
            memory("prg", SUB_END as u32, bytes(prg.get(SUB_END / 2..).unwrap_or_default()), true),
        ]
    }

    /// Only what the console's processor wrote in `from`'s call is taken: the sub CPU runs the
    /// original's program on both sides, and what it does at other times, as ours took longer, is
    /// no difference of ours.
    fn take_memory(&mut self, name: &str, from: &Self) {
        let wanted = match name {
            "ram" => Written::Ram,
            "word" => Written::WordRam,
            "prg" => Written::PrgRam,
            "shared" => {
                // The console's flag and its eight words, and not the sub CPU's
                let (mut mine, theirs) = (self.console.shared_words(), from.console.shared_words());
                mine[0] = theirs[0];
                mine[2..18].copy_from_slice(&theirs[2..18]);
                self.console.set_shared_words(&mine);
                return;
            }
            _ => return,
        };
        for &(memory, at) in from.console.memory_writes() {
            if memory != wanted {
                continue;
            }
            let at = at as usize;
            match memory {
                Written::Ram => {
                    let word = from.console.ram()[(at / 2) & 0x7FFF];
                    let mine = &mut self.console.ram_mut()[(at / 2) & 0x7FFF];
                    *mine = take_byte(*mine, word, at);
                }
                Written::WordRam => {
                    if let Some(&byte) = from.console.word_ram().get(at)
                        && let Some(mine) = self.console.word_ram_mut().get_mut(at)
                    {
                        *mine = byte;
                    }
                }
                Written::PrgRam => {
                    let theirs = from.console.prg_ram().unwrap_or_default();
                    if at >= SUB_END
                        && let Some(&word) = theirs.get(at / 2)
                        && let Some(mine) = self.console.prg_ram_mut().get_mut(at / 2)
                    {
                        *mine = take_byte(*mine, word, at);
                    }
                }
            }
        }
    }

    fn note_reads(&mut self) {
        self.console.note_firmware_reads();
    }

    fn take_reads(&mut self) -> Vec<u32> {
        let (rom, sub) = self.console.take_firmware_reads();
        self.other = sub.into_iter().map(|address| address | SUB).collect();
        rom
    }

    fn take_other_reads(&mut self) -> Vec<u32> {
        std::mem::take(&mut self.other)
    }

    fn note_writes(&mut self) {
        self.console.note_writes();
    }

    fn take_writes(&mut self) -> (Vec<Write>, usize) {
        let (log, count) = self.console.take_port_writes();
        let writes = log
            .into_iter()
            .map(|(address, value, word)| Write {
                address,
                value: value.into(),
                bytes: if word { 2 } else { 1 },
            })
            .collect();
        (writes, count as usize)
    }

    fn firmware_byte(&self, address: u32) -> u8 {
        self.console.firmware_byte(address & !SUB, address & SUB != 0)
    }

    fn use_ours(&mut self) {
        self.console.set_firmware(None);
        // Each jump that goes into the original's ROM goes to ours
        for n in 0..30 {
            if jump(self.console.ram(), n).is_some_and(rom) {
                let at = (JUMPS as usize & 0xFFFF) / 2 + 3 * n;
                let target = self.ours[n];
                self.console.ram_mut()[at + 1..at + 3]
                    .copy_from_slice(&[(target >> 16) as u16, target as u16]);
            }
        }
        // A call that went into a jump of the original's has its first step there still
        if in_jumps(self.pc()) {
            let pc = self.pc();
            self.console.set_cpu_pc(pc);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn firmware_buttons_go_through_as_they_are() {
        let pad = Pad { up: true, c: true, start: true, mode: true, ..Pad::default() };
        assert_eq!(decode(encode(pad)), pad);
        assert_eq!(encode(Pad::default()), 0);
    }

    #[test]
    fn firmware_rom_and_jumps_are_where_the_bios_is() {
        assert!(rom(0x0002A0) && rom(0x01_FFFE) && rom(0x10_0364));
        assert!(!rom(0x02_0000) && !rom(0x20_0000) && !rom(0xFF_0000) && !rom(0x40_0000));
        assert!(in_jumps(0xFF_FD00) && in_jumps(0xFF_FDAE) && in_jumps(0xFFFF_FDB3));
        assert!(!in_jumps(0xFF_FDB4) && !in_jumps(0xFF_FCFF));
    }

    #[test]
    fn firmware_takes_one_byte_of_a_word() {
        assert_eq!(take_byte(0x1234, 0xABCD, 0), 0xAB34);
        assert_eq!(take_byte(0x1234, 0xABCD, 1), 0x12CD);
    }
}
