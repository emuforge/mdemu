//! What the Mega CD runs before its game, and what its games call: our own code, in place of the
//! console's BIOS. It is in `boot/main.s` (for the console) and `boot/sub.s` (for the sub CPU).
//! `tools/boot.sh` assembles both to `boot/boot.bin`, and has to be run after each change.
//!
//! It rests on what 566 discs have outside their security code, and on what Space Ace (USA) does
//! when it runs with it. What it uses of the hardware is as the port of the base has it:
//!
//! - A disc's header says at $30 where the console's program is and how long, and at $40 the same
//!   for the sub CPU's. What is from $200 of the disc to the end of the first goes to $FF0000, and
//!   the second to $6000. A README of another project (bgyss/snatcher-port) names both
//!   addresses, and Space Ace runs from them. Nothing else is from there.
//! - The sub CPU's program has a table of its entries, and $18 of the program says where it is. Each
//!   word counts from the table's start, and 0 ends it. The first entry comes back, and the second is
//!   the game. The third is called for level 2. What the fourth is for is not known.
//! - Both processors have tables of jumps of six bytes, and games change where they go. The places
//!   are from what the discs write, and from how many there are of each kind. Space Ace
//!   writes the ones for the console's level 6, the sub CPU's third entry and its level 5, and these
//!   were seen to work. Its console's program also runs TRAP 0 without its own handler, so that comes
//!   back. $FFFDA8 is called at each picture, and that is a guess.
//! - The console's level 6 is on when a game starts, and sends level 2 to the sub CPU. Space Ace
//!   does not send it at first, and waits for it while it loads. The three ports' TH pins are outputs,
//!   as it reads the pad and does not set them up.
//! - Games call $5F22 with a number in D0. These are known, and others do nothing and clear carry:
//!
//!   | D0 | What it does |
//!   |---|---|
//!   | $03, $04 | The drive pauses, and goes on |
//!   | $17 | Reads on from the sector that A0 points to |
//!   | $20 | The same, for as many sectors as the next long says |
//!   | $80 | Sets carry while the drive does not have the last command |
//!   | $81 | A0 points to the drive's state: 0 is stopped, 1 plays and 5 is paused. What comes after that byte, and its other values, are not known |
//!   | $89, $96 | Stops the decoder, and forgets its sectors. How the two differ is not known |
//!   | $8A | Sets carry when no sector waits |
//!   | $8B | Starts to send one where the decoder's mode says. Its time and mode come back in D0, and DMA does not have them |
//!   | $8C | Reads it: those four bytes to A1, and 2,048 to A0, and both go on |
//!   | $8D | The game is done with that sector |
//!
//! - A call of $5F10 waits for the next level 2. **That is a guess** from where 44 discs call it, and
//!   so is what waits for a sector that there is no room for: the drive goes back to it.
//! - **Not known:** what the console's programs call from $280 on. All of that comes back at once. The
//!   Japanese security code calls $364, and Space Ace's was seen there too.
//!
//! Nothing here is from a BIOS, a disassembly of one, or its maker's manual, and nothing is from the
//! discs' security code: only its length, its calls, and where the processor is were seen. A
//! real Mega CD looks for that code, and this one does not.

/// From the console's address 0 on.
static CODE: &[u8] = include_bytes!("boot/boot.bin");

/// The word at this address, which is even.
pub fn read(address: u32) -> u16 {
    let byte = |at: usize| CODE.get(at).copied().unwrap_or(0);
    u16::from_be_bytes([byte(address as usize), byte(address as usize + 1)])
}
