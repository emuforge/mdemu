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
//! - Without a cartridge, the Mega CD has the program. Seen in the seven discs that get there:
//!   they put a header and then the program into the frame buffer, give it to the SH-2s, and write
//!   "_CD_" to the first communication port. The header is as a cartridge's from $3C0 on, but that
//!   where to copy to is an address, and it has 56 bytes. They then wait for an answer there.
//!   That it is "M_OK", with "S_OK" after it as with a cartridge, and that the games
//!   start then, are guesses. With them, all seven go on.
//!
//! Nothing here is from the console's ROMs. A real 32X runs only cartridges that have its maker's
//! code, and this one does not look for it.

/// The master: it copies what the header says, and starts the game.
#[rustfmt::skip]
const MASTER_CODE: [u16; 120] = [
    0x0000, 0x0010,  // 00: .long 00000010  (where it starts)
    0x0604, 0x0000,  // 04: .long 06040000  (its stack: the end of SDRAM)
    0x0000, 0x0010,  // 08: .long 00000010  (the same for a manual reset)
    0x0604, 0x0000,  // 0C: .long 06040000
    0xD828,          // 10: mov.l registers, r8
    0x6081,          // 12: mov.w @r8, r0  (bit 9 says whether the 68000 turned the adapter on)
    0x4019,          // 14: shlr8 r0
    0xC802,          // 16: tst #2, r0
    0x89FB,          // 18: bt wait_for_adapter
    0xC801,          // 1A: tst #1, r0  (what was bit 8 says that there is no cartridge)
    0x8B25,          // 1C: bf disc
    0xD52B,          // 1E: mov.l marker, r5
    0xE001,          // 20: mov #1, r0
    0x2501,          // 22: mov.w r0, @r5  (the 68000 clears this last, when it is done with the ports)
    0xD924,          // 24: mov.l header, r9
    0x6196,          // 26: mov.l @r9+, r1  (what to copy)
    0x6296,          // 28: mov.l @r9+, r2  (where to)
    0x6396,          // 2A: mov.l @r9+, r3  (how many bytes)
    0x5A90,          // 2C: mov.l @(0,r9), r10  (where the master starts)
    0x5B92,          // 2E: mov.l @(8,r9), r11  (its vectors)
    0xD422,          // 30: mov.l cartridge, r4
    0x314C,          // 32: add r4, r1
    0xD422,          // 34: mov.l sdram, r4
    0x324C,          // 36: add r4, r2
    0x4309,          // 38: shlr2 r3
    0x2338,          // 3A: tst r3, r3
    0x8904,          // 3C: bt copied
    0x6416,          // 3E: mov.l @r1+, r4
    0x2242,          // 40: mov.l r4, @r2
    0x4310,          // 42: dt r3
    0x8FFB,          // 44: bf/s copy
    0x7204,          // 46: add #4, r2
    0xD41E,          // 48: mov.l checksum, r4
    0x6041,          // 4A: mov.w @r4, r0
    0xD41E,          // 4C: mov.l result, r4
    0x2401,          // 4E: mov.w r0, @r4  (the 68000 waits until this is the header's checksum)
    0x4B2E,          // 50: ldc r11, vbr
    0xD021,          // 52: mov.l m_ok, r0
    0x1808,          // 54: mov.l r0, @(0x20,r8)  (the 68000 and the slave wait for this)
    0x6051,          // 56: mov.w @r5, r0
    0x2008,          // 58: tst r0, r0
    0x8BFC,          // 5A: bf wait_for_68000
    0xD41D,          // 5C: mov.l reset_clear, r4
    0x2401,          // 5E: mov.w r0, @r4  (the interrupt of the reset button is not for a game that starts)
    0xD41B,          // 60: mov.l cache, r4
    0xE011,          // 62: mov #0x11, r0
    0x2400,          // 64: mov.b r0, @r4  (the cache is on, and empty)
    0x4A2B,          // 66: jmp @r10
    0x0009,          // 68: nop
    0xD11D,          // 6A: mov.l cd, r1
    0x5088,          // 6C: mov.l @(0x20,r8), r0  (a disc's program writes this when all is in the frame buffer)
    0x3100,          // 6E: cmp/eq r0, r1
    0x8BFC,          // 70: bf wait_for_cd
    0xD91C,          // 72: mov.l disc_header, r9
    0x6196,          // 74: mov.l @r9+, r1  (these are as in a cartridge's header)
    0x6296,          // 76: mov.l @r9+, r2
    0x6396,          // 78: mov.l @r9+, r3
    0x5A90,          // 7A: mov.l @(0,r9), r10
    0x5B92,          // 7C: mov.l @(8,r9), r11
    0xD41A,          // 7E: mov.l disc_data, r4
    0x314C,          // 80: add r4, r1
    0xD41A,          // 82: mov.l uncached, r4  (here, where to is an address)
    0x324C,          // 84: add r4, r2
    0x4309,          // 86: shlr2 r3
    0x2338,          // 88: tst r3, r3
    0x8904,          // 8A: bt disc_copied
    0x6416,          // 8C: mov.l @r1+, r4
    0x2242,          // 8E: mov.l r4, @r2
    0x4310,          // 90: dt r3
    0x8FFB,          // 92: bf/s disc_copy
    0x7204,          // 94: add #4, r2
    0x4B2E,          // 96: ldc r11, vbr
    0xD00F,          // 98: mov.l m_ok, r0
    0x1808,          // 9A: mov.l r0, @(0x20,r8)
    0xD10F,          // 9C: mov.l s_ok, r1
    0x5089,          // 9E: mov.l @(0x24,r8), r0  (the slave has read its part of the header)
    0x3100,          // A0: cmp/eq r0, r1
    0x8BFC,          // A2: bf wait_for_slave
    0xD40B,          // A4: mov.l reset_clear, r4
    0x2401,          // A6: mov.w r0, @r4
    0xD409,          // A8: mov.l cache, r4
    0xE011,          // AA: mov #0x11, r0
    0x2400,          // AC: mov.b r0, @r4
    0x4A2B,          // AE: jmp @r10
    0x0009,          // B0: nop
    0x0009,          // B2: nop
    0x2000, 0x4000,  // B4: .long 20004000
    0x2200, 0x03D4,  // B8: .long 220003D4
    0x2200, 0x0000,  // BC: .long 22000000
    0x2600, 0x0000,  // C0: .long 26000000
    0x2200, 0x018E,  // C4: .long 2200018E
    0x2000, 0x4028,  // C8: .long 20004028
    0x2000, 0x402E,  // CC: .long 2000402E
    0xFFFF, 0xFE92,  // D0: .long FFFFFE92
    0x2000, 0x4014,  // D4: .long 20004014
    0x4D5F, 0x4F4B,  // D8: .long 4D5F4F4B  ("M_OK")
    0x535F, 0x4F4B,  // DC: .long 535F4F4B  ("S_OK")
    0x5F43, 0x445F,  // E0: .long 5F43445F  ("_CD_")
    0x2400, 0x0014,  // E4: .long 24000014
    0x2400, 0x0038,  // E8: .long 24000038
    0x2000, 0x0000,  // EC: .long 20000000
];

/// The slave: it waits for the copy, and starts the game.
#[rustfmt::skip]
const SLAVE_CODE: [u16; 70] = [
    0x0000, 0x0010,  // 00: .long 00000010  (where it starts)
    0x0603, 0xF800,  // 04: .long 0603F800  (its stack, below the master's)
    0x0000, 0x0010,  // 08: .long 00000010  (the same for a manual reset)
    0x0603, 0xF800,  // 0C: .long 0603F800
    0xD816,          // 10: mov.l registers, r8
    0x6081,          // 12: mov.w @r8, r0  (bit 9 says whether the 68000 turned the adapter on)
    0x4019,          // 14: shlr8 r0
    0xC802,          // 16: tst #2, r0
    0x89FB,          // 18: bt wait_for_adapter
    0xC801,          // 1A: tst #1, r0  (what was bit 8 says that there is no cartridge)
    0x8B14,          // 1C: bf disc
    0xD116,          // 1E: mov.l m_ok, r1
    0x5088,          // 20: mov.l @(0x20,r8), r0
    0x3100,          // 22: cmp/eq r0, r1
    0x8BFC,          // 24: bf wait_for_master
    0xD912,          // 26: mov.l header, r9
    0x5A90,          // 28: mov.l @(0,r9), r10  (where the slave starts)
    0x5B92,          // 2A: mov.l @(8,r9), r11  (its vectors)
    0x4B2E,          // 2C: ldc r11, vbr
    0xD013,          // 2E: mov.l s_ok, r0
    0x1809,          // 30: mov.l r0, @(0x24,r8)  (the 68000 waits for this)
    0xD513,          // 32: mov.l marker, r5
    0x6051,          // 34: mov.w @r5, r0  (as the master does)
    0x2008,          // 36: tst r0, r0
    0x8BFC,          // 38: bf wait_for_68000
    0xD413,          // 3A: mov.l reset_clear, r4
    0x2401,          // 3C: mov.w r0, @r4  (the interrupt of the reset button is not for a game that starts)
    0xD411,          // 3E: mov.l cache, r4
    0xE011,          // 40: mov #0x11, r0
    0x2400,          // 42: mov.b r0, @r4
    0x4A2B,          // 44: jmp @r10
    0x0009,          // 46: nop
    0xD10B,          // 48: mov.l m_ok, r1
    0x5088,          // 4A: mov.l @(0x20,r8), r0
    0x3100,          // 4C: cmp/eq r0, r1
    0x8BFC,          // 4E: bf wait_for_copy
    0xD908,          // 50: mov.l disc_header, r9
    0x5A90,          // 52: mov.l @(0,r9), r10
    0x5B92,          // 54: mov.l @(8,r9), r11
    0x4B2E,          // 56: ldc r11, vbr
    0xD008,          // 58: mov.l s_ok, r0
    0x1809,          // 5A: mov.l r0, @(0x24,r8)
    0xD40A,          // 5C: mov.l reset_clear, r4
    0x2401,          // 5E: mov.w r0, @r4
    0xD408,          // 60: mov.l cache, r4
    0xE011,          // 62: mov #0x11, r0
    0x2400,          // 64: mov.b r0, @r4
    0x4A2B,          // 66: jmp @r10
    0x0009,          // 68: nop
    0x0009,          // 6A: nop
    0x2000, 0x4000,  // 6C: .long 20004000
    0x2200, 0x03E4,  // 70: .long 220003E4
    0x2400, 0x0024,  // 74: .long 24000024
    0x4D5F, 0x4F4B,  // 78: .long 4D5F4F4B  ("M_OK")
    0x535F, 0x4F4B,  // 7C: .long 535F4F4B  ("S_OK")
    0x2000, 0x402E,  // 80: .long 2000402E
    0xFFFF, 0xFE92,  // 84: .long FFFFFE92
    0x2000, 0x4014,  // 88: .long 20004014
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
