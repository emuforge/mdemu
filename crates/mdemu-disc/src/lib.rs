//! Discs for mdemu: what reads them for the core, and what tells one from another. mdemu's app
//! and its lab both have these.
#![forbid(unsafe_code)]

use forge_disc::TrackKind;
use mdemu_core::{DiscTrack, SECTOR};

/// A disc for the core, which reads no files. It is one that forge's reader opened.
pub struct Disc(pub forge_disc::Disc);

impl mdemu_core::Disc for Disc {
    fn tracks(&self) -> Vec<DiscTrack> {
        let track = |track: &forge_disc::Track| DiscTrack {
            number: track.number,
            audio: track.kind == TrackKind::Audio,
            pause: track.pause,
            start: track.start,
            end: track.end,
        };
        self.0.tracks().iter().map(track).collect()
    }

    fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
        let read = self.0.read(sector, bytes);
        if let Err(e) = &read {
            log::warn!(target: "disc", "cannot read sector {sector}: {e}");
        }
        read.is_ok()
    }
}

/// What tells a disc from others, from any kind of image: where its tracks are, and the data of its
/// first 16 sectors, which have its header and its first programs.
#[must_use]
pub fn disc_data(disc: &mut dyn mdemu_core::Disc) -> Vec<u8> {
    let mut data = Vec::new();
    for track in disc.tracks() {
        data.extend([track.number, track.audio.into()]);
        for place in [track.pause, track.start, track.end] {
            data.extend(place.to_be_bytes());
        }
    }
    let mut sector = [0; SECTOR];
    for at in 0..16 {
        if disc.read(at, &mut sector) {
            data.extend(&sector[16..][..2048]);
        }
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_disc_is_told_from_others_by_its_tracks_and_its_first_sectors() {
        struct Made(u32, u8);
        impl mdemu_core::Disc for Made {
            fn tracks(&self) -> Vec<DiscTrack> {
                vec![DiscTrack { number: 1, audio: false, pause: 0, start: 0, end: self.0 }]
            }
            fn read(&mut self, sector: u32, bytes: &mut [u8; SECTOR]) -> bool {
                bytes.fill(if sector == 15 { self.1 } else { 0 });
                true
            }
        }
        let data = |end, last| disc_data(&mut Made(end, last));
        assert_eq!(data(100, 1), data(100, 1));
        assert_ne!(data(100, 1), data(101, 1));
        assert_ne!(data(100, 1), data(100, 2));
    }
}
