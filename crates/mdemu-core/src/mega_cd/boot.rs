//! What the Mega CD runs before its game: our own code, in place of the console's BIOS.
//!
//! There is none yet but a stop, so no game starts.

/// What the console has at its first address: its stack, where it starts, and a jump to itself.
pub static MAIN: [u16; 5] = [0x00FF, 0xFD00, 0x0000, 0x0008, 0x60FE];
