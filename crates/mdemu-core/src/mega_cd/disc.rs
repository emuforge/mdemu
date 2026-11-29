//! Discs. The core reads no files: who uses it gives it a [`Disc`], which has the sectors.

use crate::console::LoadError;

/// The bytes of a raw sector.
pub const SECTOR: usize = 2352;

/// The sectors of the disc's first two seconds, which a [`Disc`] does not have. The drive counts
/// them, so its time of a sector is this much more than the sector's number.
pub const LEAD_IN: u32 = 2 * 75;

/// How long the drive goes on after the last track, with silence. It is the base's, and was not
/// compared with a console's.
const LAST_PAUSE: u32 = 2 * 75;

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
pub struct Inserted {
    disc: Box<dyn Disc>,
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
        Ok(Self { disc, tracks })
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
            if !self.disc.read(sector, bytes) {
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
