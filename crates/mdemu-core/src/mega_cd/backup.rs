//! The memory that keeps saves: what is in the console, and the cartridge with more of it.
//!
//! Both are formatted when there is no save. Some games (Popful Mail) fail badly without that, and
//! a player would have to do it in the BIOS's menu.

use crate::mega_cd::memory::{BACKUP_RAM_LEN, RAM_CARTRIDGE_LEN};

/// Both, one after the other: what is in the console first.
pub const LEN: usize = BACKUP_RAM_LEN + RAM_CARTRIDGE_LEN;

/// The last 64 bytes of formatted memory. `blocks` is how many blocks of 64 bytes are free, and
/// is there four times.
fn footer(blocks: u16) -> [u8; 64] {
    let mut bytes = [0; 64];
    bytes[..11].fill(b'_');
    bytes[15] = 0x40;
    for count in bytes[16..24].as_chunks_mut::<2>().0 {
        *count = blocks.to_be_bytes();
    }
    bytes[32..46].copy_from_slice(b"SEGA_CD_ROM\x00\x01\x00");
    bytes[48..].copy_from_slice(b"RAM_CARTRIDGE___");
    bytes
}

/// Both memories, formatted and with nothing in them.
pub fn formatted() -> Box<[u8; LEN]> {
    let mut memory: Box<[u8; LEN]> = crate::boxed();
    memory[BACKUP_RAM_LEN - 64..BACKUP_RAM_LEN].copy_from_slice(&footer(0x7D));
    memory[LEN - 64..].copy_from_slice(&footer(0x7FD));
    memory
}
