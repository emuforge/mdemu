//! Discs. The core reads no files: who uses it gives it a [`Disc`], which has the sectors.

use crate::console::{LoadError, Region};

/// The bytes of a raw sector.
pub const SECTOR: usize = 2352;

/// The sectors of the disc's first two seconds, which a [`Disc`] does not have. The drive counts
/// them, so its time of a sector is this much more than the sector's number.
pub const LEAD_IN: u32 = 2 * 75;

/// How long the drive goes on after the last track, with silence. It is the base's, and was not
/// compared with a console's.
const LAST_PAUSE: u32 = 2 * 75;

/// The console that a disc is for, by the security code that its first sector starts with. A
/// console only runs discs that have its region's. `None` is for a disc with other code.
///
/// Only hashes of the code's first bytes are here, as many as the shortest one has (Japan's). They
/// put 390 discs into three groups, and those fit the regions of all but two of them by their
/// names. A disc's header is wrong for some: Snatcher's American one says Japan.
pub fn security_region(sector: &[u8; SECTOR]) -> Option<Region> {
    region_of(security_hash(sector))
}

fn security_hash(sector: &[u8; SECTOR]) -> u64 {
    hash(&sector[16 + 0x200..][..0x156])
}

/// FNV-1a.
fn hash(bytes: &[u8]) -> u64 {
    let add = |hash: u64, &byte| (hash ^ u64::from(byte)).wrapping_mul(0x100_0000_01B3);
    bytes.iter().fold(0xCBF2_9CE4_8422_2325, add)
}

fn region_of(hash: u64) -> Option<Region> {
    match hash {
        0x3D0A_264B_093A_56EF => Some(Region::Americas),
        0xF08C_3096_D34A_9273 => Some(Region::Japan),
        0xA872_F7A0_14C7_8B59 => Some(Region::Europe),
        _ => None,
    }
}

/// No disc has more: the drive has two digits for the minutes.
pub const MAX_TIME: u32 = 100 * 60 * 75 - 1;

/// A track of a disc. Sectors are counted from the first after the disc's first two seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiscTrack {
    /// From 1, with none left out.
    pub number: u8,
    /// Whether it is sound and not data.
    pub audio: bool,
    /// The first sector of the pause before it, or of the track when it has none.
    pub pause: u32,
    /// Its first sector.
    pub start: u32,
    /// The first sector after it.
    pub end: u32,
}

/// What has a disc's sectors, whichever kind of file they are in.
pub trait Disc: Send {
    /// Its tracks, in order.
    fn tracks(&self) -> Vec<DiscTrack>;

    /// Reads a raw sector: all 2,352 bytes, with the lowest byte of sound first. It is always the
    /// same one for a number. When it cannot be read, this is false, and the sector is empty.
    fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool;
}

/// A disc in the drive, whose times have the first two seconds too.
#[derive(Clone)]
pub struct Inserted {
    /// Copies of a console share it: a sector is always the same.
    disc: std::sync::Arc<std::sync::Mutex<Box<dyn Disc>>>,
    tracks: Vec<DiscTrack>,
}

impl std::fmt::Debug for Inserted {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inserted").field("tracks", &self.tracks).finish_non_exhaustive()
    }
}

impl Inserted {
    pub fn new(disc: Box<dyn Disc>) -> Result<Self, LoadError> {
        let tracks = disc.tracks();
        let mut next = 0;
        for (i, track) in tracks.iter().enumerate() {
            let fits = usize::from(track.number) == i + 1
                && track.pause == next
                && track.pause <= track.start
                && track.start < track.end;
            if !fits || i >= 99 {
                return Err(LoadError::NotADisc);
            }
            next = track.end;
        }
        if next == 0 || next >= MAX_TIME - LEAD_IN - LAST_PAUSE {
            return Err(LoadError::NotADisc);
        }
        Ok(Self { disc: std::sync::Arc::new(std::sync::Mutex::new(disc)), tracks })
    }

    /// How many tracks there are, which is also the number of the last one.
    pub fn last_number(&self) -> u8 {
        self.tracks.len() as u8
    }

    /// When the disc ends.
    pub fn end(&self) -> u32 {
        self.tracks.last().map_or(0, |track| track.end) + LEAD_IN + LAST_PAUSE
    }

    /// The track with a number, or else the last one, and when it starts.
    pub fn track(&self, number: u8) -> (DiscTrack, u32) {
        let last = self.tracks.len() - 1;
        let track = self.tracks[usize::from(number).wrapping_sub(1).min(last)];
        (track, track.start + LEAD_IN)
    }

    /// The track at a time. The first one has the first two seconds, and the last one has what is
    /// after it.
    pub fn track_at(&self, time: u32) -> Option<DiscTrack> {
        if time > self.end() {
            return None;
        }
        let after = self.tracks.partition_point(|track| track.pause + LEAD_IN <= time);
        Some(self.tracks[after.saturating_sub(1)])
    }

    /// Reads the sector at a time, which [`Inserted::track_at`] has a track for.
    pub fn read(&mut self, time: u32, bytes: &mut [u8; SECTOR]) {
        let last = self.tracks.last().map_or(0, |track| track.end);
        let sector = time.checked_sub(LEAD_IN).filter(|&sector| sector < last);
        if let Some(sector) = sector {
            if !self.disc.lock().is_ok_and(|mut disc| disc.read(sector, bytes)) {
                bytes.fill(0);
            }
            return;
        }
        bytes.fill(0);
        if self.track_at(time).is_some_and(|track| !track.audio) {
            // A sector of data still has its header
            bytes[1..11].fill(0xFF);
            let digits = |n: u32| ((n / 10) << 4 | (n % 10)) as u8;
            let (minutes, seconds, sectors) = split(time);
            bytes[12..16].copy_from_slice(&[digits(minutes), digits(seconds), digits(sectors), 1]);
        }
    }
}

/// A time's minutes, seconds and sectors.
pub fn split(time: u32) -> (u32, u32, u32) {
    (time / 75 / 60, time / 75 % 60, time % 75)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_security_code_says_the_region_and_other_code_says_nothing() {
        let regions = [0x3D0A_264B_093A_56EF, 0xF08C_3096_D34A_9273, 0xA872_F7A0_14C7_8B59];
        let expected = [Region::Americas, Region::Japan, Region::Europe];
        assert_eq!(regions.map(region_of), expected.map(Some));
        assert_eq!(region_of(0x3D0A_264B_093A_56EE), None);
        // The hash's own test values
        assert_eq!([hash(b""), hash(b"a")], [0xCBF2_9CE4_8422_2325, 0xAF63_DC4C_8601_EC8C]);

        // Only the bytes of the shortest code count
        let before = security_hash(&[7; SECTOR]);
        for (at, counts) in [(0x1FF, false), (0x200, true), (0x355, true), (0x356, false)] {
            let mut sector = [7; SECTOR];
            sector[16 + at] = 0;
            assert_eq!(security_hash(&sector) != before, counts, "{at:X}");
            assert_eq!(security_region(&sector), None);
        }
    }
}
