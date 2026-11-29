//! What the 32X runs before its game: our own code, in place of the console's boot ROMs.
//!
//! It rests on what developers wrote about the 32X, and on what games have and wait for:
//!
//! - A game's header at $3D4 says what to copy from the cartridge to SDRAM, where each SH-2
//!   starts, and where its vectors are (WLA-DX's and 32XDK's documentation).
//! - Both SH-2s wait until the 68000 turns the adapter on. When the copy is done, the master writes
//!   "M_OK" to the communication ports, and the slave "S_OK" four bytes later. Games wait for
//!   them (32XDK's documentation).
//! - The 68000 then waits until the port at $A15128 has the checksum of the cartridge's header.
//!   This was seen in what Chaotix reads. It is copied from there, and the cartridge is not
//!   added up, so that one with a wrong checksum can start.
//! - When it has seen the checksum, the 68000 clears that port and the three after it, the one
//!   at $A1512E last (seen with Chaotix). Some games' SH-2s use these ports at once: Tempo's
//!   write over the checksum. So neither SH-2 starts its game before that. The master puts a
//!   marker in the last port, and both wait until it is cleared. It does that before the copy:
//!   with a checksum of 0, as in FIFA Soccer 96, the 68000 does not wait for the copy.
//! - The cache is on when a game starts. Pitfall: The Mayan Adventure needs it, and does not turn
//!   it on. In their first 900 frames, 14 of 25 games did not. $11, which also empties it, is what
//!   7 of the other 11 write.
//! - The reset button also interrupts the SH-2s. When they start again, that is cleared, as it
//!   would come while the game sets itself up. Doom and Star Wars Arcade stopped when they
//!   were reset just after they were turned on.
//! - While the adapter is on, the 68000's vectors go to a table of jumps in the cartridge, with six
//!   bytes for each. In Chaotix, the ones for the two interrupts go to the same places
//!   as the cartridge's own vectors.
//! - Eight versions of four games call $C0, in the same memory as those vectors, with 0 in D0 and
//!   $A130F1, the cartridge's register for its save memory, in A1. That register can only be
//!   reached while RV is set, which takes away the cartridge at $880000, and interrupts must not
//!   come then (32XDK's documentation, and developers' posts). So a game cannot do it from there,
//!   and [`WRITE_WITH_RV`] does it: it writes D0 to where A1 points, with RV set.
//!
//! Nothing here is from the console's ROMs. A real 32X runs only cartridges that have its maker's
//! code, and this one does not look for it.

/// The master: it copies what the header says, and starts the game.
#[rustfmt::skip]
const MASTER_CODE: [u16; 72] = [
    0x0000, 0x0010,  // 00: .long 00000010  (where it starts)
    0x0604, 0x0000,  // 04: .long 06040000  (its stack: the end of SDRAM)
    0x0000, 0x0010,  // 08: .long 00000010  (the same for a manual reset)
    0x0604, 0x0000,  // 0C: .long 06040000
    0xD815,          // 10: mov.l registers, r8
    0x6081,          // 12: mov.w @r8, r0  (bit 9 says whether the 68000 turned the adapter on)
    0x4019,          // 14: shlr8 r0
    0xC802,          // 16: tst #2, r0
    0x89FB,          // 18: bt wait_for_adapter
    0xD519,          // 1A: mov.l marker, r5
    0xE001,          // 1C: mov #1, r0
    0x2501,          // 1E: mov.w r0, @r5  (the 68000 clears this last, when it is done with the ports)
    0xD912,          // 20: mov.l header, r9
    0x6196,          // 22: mov.l @r9+, r1  (what to copy)
    0x6296,          // 24: mov.l @r9+, r2  (where to)
    0x6396,          // 26: mov.l @r9+, r3  (how many bytes)
    0x5A90,          // 28: mov.l @(0,r9), r10  (where the master starts)
    0x5B92,          // 2A: mov.l @(8,r9), r11  (its vectors)
    0xD410,          // 2C: mov.l cartridge, r4
    0x314C,          // 2E: add r4, r1
    0xD410,          // 30: mov.l sdram, r4
    0x324C,          // 32: add r4, r2
    0x4309,          // 34: shlr2 r3
    0x2338,          // 36: tst r3, r3
    0x8904,          // 38: bt copied
    0x6416,          // 3A: mov.l @r1+, r4
    0x2242,          // 3C: mov.l r4, @r2
    0x4310,          // 3E: dt r3
    0x8FFB,          // 40: bf/s copy
    0x7204,          // 42: add #4, r2
    0xD40C,          // 44: mov.l checksum, r4
    0x6041,          // 46: mov.w @r4, r0
    0xD40C,          // 48: mov.l result, r4
    0x2401,          // 4A: mov.w r0, @r4  (the 68000 waits until this is the header's checksum)
    0x4B2E,          // 4C: ldc r11, vbr
    0xD00F,          // 4E: mov.l m_ok, r0
    0x1808,          // 50: mov.l r0, @(0x20,r8)  (the 68000 and the slave wait for this)
    0x6051,          // 52: mov.w @r5, r0
    0x2008,          // 54: tst r0, r0
    0x8BFC,          // 56: bf wait_for_68000
    0xD40B,          // 58: mov.l reset_clear, r4
    0x2401,          // 5A: mov.w r0, @r4  (the interrupt of the reset button is not for a game that starts)
    0xD409,          // 5C: mov.l cache, r4
    0xE011,          // 5E: mov #0x11, r0
    0x2400,          // 60: mov.b r0, @r4  (the cache is on, and empty)
    0x4A2B,          // 62: jmp @r10
    0x0009,          // 64: nop
    0x0009,          // 66: nop
    0x2000, 0x4000,  // 68: .long 20004000
    0x2200, 0x03D4,  // 6C: .long 220003D4
    0x2200, 0x0000,  // 70: .long 22000000
    0x2600, 0x0000,  // 74: .long 26000000
    0x2200, 0x018E,  // 78: .long 2200018E
    0x2000, 0x4028,  // 7C: .long 20004028
    0x2000, 0x402E,  // 80: .long 2000402E
    0xFFFF, 0xFE92,  // 84: .long FFFFFE92
    0x2000, 0x4014,  // 88: .long 20004014
    0x4D5F, 0x4F4B,  // 8C: .long 4D5F4F4B  ("M_OK")
];

/// The slave: it waits for the copy, and starts the game.
#[rustfmt::skip]
const SLAVE_CODE: [u16; 48] = [
    0x0000, 0x0010,  // 00: .long 00000010  (where it starts)
    0x0603, 0xF800,  // 04: .long 0603F800  (its stack, below the master's)
    0x0000, 0x0010,  // 08: .long 00000010  (the same for a manual reset)
    0x0603, 0xF800,  // 0C: .long 0603F800
    0xD80C,          // 10: mov.l registers, r8
    0x6081,          // 12: mov.w @r8, r0  (bit 9 says whether the 68000 turned the adapter on)
    0x4019,          // 14: shlr8 r0
    0xC802,          // 16: tst #2, r0
    0x89FB,          // 18: bt wait_for_adapter
    0xD10C,          // 1A: mov.l m_ok, r1
    0x5088,          // 1C: mov.l @(0x20,r8), r0
    0x3100,          // 1E: cmp/eq r0, r1
    0x8BFC,          // 20: bf wait_for_master
    0xD909,          // 22: mov.l header, r9
    0x5A90,          // 24: mov.l @(0,r9), r10  (where the slave starts)
    0x5B92,          // 26: mov.l @(8,r9), r11  (its vectors)
    0x4B2E,          // 28: ldc r11, vbr
    0xD009,          // 2A: mov.l s_ok, r0
    0x1809,          // 2C: mov.l r0, @(0x24,r8)  (the 68000 waits for this)
    0xD509,          // 2E: mov.l marker, r5
    0x6051,          // 30: mov.w @r5, r0  (as the master does)
    0x2008,          // 32: tst r0, r0
    0x8BFC,          // 34: bf wait_for_68000
    0xD409,          // 36: mov.l reset_clear, r4
    0x2401,          // 38: mov.w r0, @r4  (the interrupt of the reset button is not for a game that starts)
    0xD407,          // 3A: mov.l cache, r4
    0xE011,          // 3C: mov #0x11, r0
    0x2400,          // 3E: mov.b r0, @r4
    0x4A2B,          // 40: jmp @r10
    0x0009,          // 42: nop
    0x2000, 0x4000,  // 44: .long 20004000
    0x2200, 0x03E4,  // 48: .long 220003E4
    0x4D5F, 0x4F4B,  // 4C: .long 4D5F4F4B  ("M_OK")
    0x535F, 0x4F4B,  // 50: .long 535F4F4B  ("S_OK")
    0x2000, 0x402E,  // 54: .long 2000402E
    0xFFFF, 0xFE92,  // 58: .long FFFFFE92
    0x2000, 0x4014,  // 5C: .long 20004014
];

/// What the master has at the start of its memory.
pub static MASTER: [u8; 2048] = rom(&MASTER_CODE);
/// What the slave has there.
pub static SLAVE: [u8; 1024] = rom(&SLAVE_CODE);

const fn rom<const N: usize>(code: &[u16]) -> [u8; N] {
    let mut bytes = [0; N];
    let mut i = 0;
    while i < code.len() {
        [bytes[2 * i], bytes[2 * i + 1]] = code[i].to_be_bytes();
        i += 1;
    }
    bytes
}

/// The address of the 68000's vector for the horizontal interrupt, which games write.
pub const HINT_VECTOR: u32 = 0x70;

/// The address of [`WRITE_WITH_RV`].
const WRITE_WITH_RV_ADDRESS: usize = 0xC0;

/// What games call to write D0 to where A1 points with RV set. It changes no registers.
#[rustfmt::skip]
const WRITE_WITH_RV: [u16; 14] = [
    0x40E7,                         // move.w sr, -(a7)
    0x007C, 0x0700,                 // ori.w #$0700, sr  (no interrupts)
    0x08F9, 0x0000, 0x00A1, 0x5107, // bset #0, $A15107  (RV)
    0x1280,                         // move.b d0, (a1)
    0x08B9, 0x0000, 0x00A1, 0x5107, // bclr #0, $A15107
    0x46DF,                         // move.w (a7)+, sr
    0x4E75,                         // rts
];

/// The 68000's vectors while the adapter is on, and [`WRITE_WITH_RV`], which is where vectors are
/// that the 68000 does not use. The one at [`HINT_VECTOR`] is memory.
pub static M68K_VECTORS: [u8; 256] = {
    let mut bytes = [0; 256];
    // The first one is the stack's, and is not used
    let mut vector = 1;
    while 4 * vector < WRITE_WITH_RV_ADDRESS {
        let address = (0x88_0200 + 6 * (vector as u32 - 1)).to_be_bytes();
        let mut i = 0;
        while i < 4 {
            bytes[4 * vector + i] = address[i];
            i += 1;
        }
        vector += 1;
    }
    let mut i = 0;
    while i < WRITE_WITH_RV.len() {
        let at = WRITE_WITH_RV_ADDRESS + 2 * i;
        [bytes[at], bytes[at + 1]] = WRITE_WITH_RV[i].to_be_bytes();
        i += 1;
    }
    bytes
};
