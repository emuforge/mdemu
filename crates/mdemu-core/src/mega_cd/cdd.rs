//! The drive, which documentation calls the CDD. A time is a whole number of sectors from the
//! start of the disc, with its first two seconds.

use crate::mega_cd::cdc::{Rchip, RchipDmaArgs};
use crate::mega_cd::disc::{Inserted, MAX_TIME, SECTOR, split};
use forge_state::{StateIo, Stateful};
use std::cmp;

const INITIAL_STATUS: [u8; 10] = [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x0F];

// A console's own BIOS freezes if this delay is too short or too long
// Time Gal freezes at boot if this delay is too short
const PLAY_DELAY_CLOCKS: u8 = 6;

// 2x signed 16-bit PCM samples, one per stereo channel
const BYTES_PER_AUDIO_SAMPLE: u16 = 4;

const MAX_FADER_VOLUME: u16 = 1 << 10;

// Fast-forward / rewind should skip at roughly 100x playback speed
const SCAN_SECTORS: u32 = 100;

const DIVIDER_75HZ: u16 = 44100 / 75;

/// How many 75Hz clocks it takes to seek from one end of a disc to the other, and how many
/// sectors that is: supposedly 1.5 seconds, for a disc of an hour.
const SEEK_CLOCKS: u32 = 113;
const SEEK_SECTORS: u32 = (60 * 60 + 3) * 75 + 74;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Stopped = 0x00,
    Playing = 0x01,
    Seeking = 0x02,
    Scanning = 0x03,
    Paused = 0x04,
    TrayOpen = 0x05,
    InvalidCommand = 0x07,
    ReadingToc = 0x09,
    TrackSkipping = 0x0A,
    NoDisc = 0x0B,
    DiscEnd = 0x0C,
    DiscStart = 0x0D,
    TrayMoving = 0x0E,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum ReportType {
    #[default]
    AbsoluteTime,
    RelativeTime,
    CurrentTrack,
    DiscLength,
    StartAndEndTracks,
    TrackNStartTime(u8),
}

impl ReportType {
    fn to_byte(self) -> u8 {
        match self {
            Self::AbsoluteTime => 0x00,
            Self::RelativeTime => 0x01,
            Self::CurrentTrack => 0x02,
            Self::DiscLength => 0x03,
            Self::StartAndEndTracks => 0x04,
            Self::TrackNStartTime(..) => 0x05,
        }
    }

    fn new(byte: u8, track: u8) -> Self {
        match byte {
            0x01 => Self::RelativeTime,
            0x02 => Self::CurrentTrack,
            0x03 => Self::DiscLength,
            0x04 => Self::StartAndEndTracks,
            0x05 => Self::TrackNStartTime(track),
            _ => Self::AbsoluteTime,
        }
    }

    fn from_command(command: [u8; 10]) -> Self {
        // Report type is always stored in Command 3 for Read TOC commands, and a track number
        // (BCD) is at Command 4-5
        Self::new(command[3], digits(command[4], command[5]).try_into().unwrap_or(u8::MAX))
    }
}

impl Stateful for ReportType {
    fn state(&mut self, io: &mut StateIo) {
        let mut byte = self.to_byte();
        let mut track = if let Self::TrackNStartTime(track) = *self { track } else { 0 };
        byte.state(io);
        track.state(io);
        if io.loading() {
            *self = Self::new(byte, track);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    #[default]
    MotorStopped,
    NoDisc,
    PreparingToPlay {
        time: u32,
        clocks: u8,
    },
    Playing(u32),
    Paused(u32),
    /// `play` says whether it plays when it is there, or else pauses.
    Seeking {
        time: u32,
        to: u32,
        play: bool,
        clocks: u8,
    },
    TrackSkipping {
        time: u32,
        to: u32,
        clocks: u8,
    },
    FastForwarding(u32),
    Rewinding(u32),
    DiscStart,
    DiscEnd(u32),
    TrayOpening,
    TrayOpen,
    TrayClosing,
    InvalidCommand(u32),
    ReadingToc,
}

impl State {
    fn time(self) -> u32 {
        match self {
            Self::MotorStopped
            | Self::NoDisc
            | Self::DiscStart
            | Self::ReadingToc
            | Self::TrayOpening
            | Self::TrayOpen
            | Self::TrayClosing => 0,
            Self::PreparingToPlay { time, .. }
            | Self::Playing(time)
            | Self::Paused(time)
            | Self::FastForwarding(time)
            | Self::Rewinding(time)
            | Self::DiscEnd(time)
            | Self::InvalidCommand(time)
            | Self::Seeking { time, .. }
            | Self::TrackSkipping { time, .. } => time,
        }
    }

    /// Its number, its time, where it goes, how many clocks that takes, and whether it plays then.
    fn parts(self) -> (u8, u32, u32, u8, bool) {
        let time = self.time();
        match self {
            Self::MotorStopped => (0, time, 0, 0, false),
            Self::NoDisc => (1, time, 0, 0, false),
            Self::PreparingToPlay { clocks, .. } => (2, time, 0, clocks, false),
            Self::Playing(_) => (3, time, 0, 0, false),
            Self::Paused(_) => (4, time, 0, 0, false),
            Self::Seeking { to, play, clocks, .. } => (5, time, to, clocks, play),
            Self::TrackSkipping { to, clocks, .. } => (6, time, to, clocks, false),
            Self::FastForwarding(_) => (7, time, 0, 0, false),
            Self::Rewinding(_) => (8, time, 0, 0, false),
            Self::DiscStart => (9, time, 0, 0, false),
            Self::DiscEnd(_) => (10, time, 0, 0, false),
            Self::TrayOpening => (11, time, 0, 0, false),
            Self::TrayOpen => (12, time, 0, 0, false),
            Self::TrayClosing => (13, time, 0, 0, false),
            Self::InvalidCommand(_) => (14, time, 0, 0, false),
            Self::ReadingToc => (15, time, 0, 0, false),
        }
    }

    fn from_parts((number, time, to, clocks, play): (u8, u32, u32, u8, bool)) -> Option<Self> {
        Some(match number {
            0 => Self::MotorStopped,
            1 => Self::NoDisc,
            2 => Self::PreparingToPlay { time, clocks },
            3 => Self::Playing(time),
            4 => Self::Paused(time),
            5 => Self::Seeking { time, to, play, clocks },
            6 => Self::TrackSkipping { time, to, clocks },
            7 => Self::FastForwarding(time),
            8 => Self::Rewinding(time),
            9 => Self::DiscStart,
            10 => Self::DiscEnd(time),
            11 => Self::TrayOpening,
            12 => Self::TrayOpen,
            13 => Self::TrayClosing,
            14 => Self::InvalidCommand(time),
            15 => Self::ReadingToc,
            _ => return None,
        })
    }
}

impl Stateful for State {
    fn state(&mut self, io: &mut StateIo) {
        let (mut number, mut time, mut to, mut clocks, mut play) = self.parts();
        number.state(io);
        time.state(io);
        to.state(io);
        clocks.state(io);
        play.state(io);
        if io.loading() {
            match Self::from_parts((number, time, to, clocks, play)) {
                Some(state) => *self = state,
                None => io.fail("the drive does something that it cannot do"),
            }
        }
    }
}

#[derive(Clone, Debug)]
pub struct CdDrive {
    disc: Option<Inserted>,
    sector: Box<[u8; SECTOR]>,
    state: State,
    report_type: ReportType,
    // If a command is sent while the drive is playing, it needs to read at least 1 more sector
    // before it responds to the new command. Radical Rex depends on this or it will crash shortly
    // into the intro
    next_clock_play: Option<u32>,
    interrupt_pending: bool,
    status: [u8; 10],
    audio_sample_idx: u16,
    loaded_audio_sector: bool,
    fader_volume: u16,
    current_volume: u16,
    divider_75hz: u16,
    /// Optional fast-seek mode (caps seek latency to minimum safe 7 clocks, skipped from savestates).
    fast_seek: bool,
}

forge_state::state_struct!(CdDrive {
    sector, state, report_type, next_clock_play, interrupt_pending, status, audio_sample_idx,
    loaded_audio_sector, fader_volume, current_volume, divider_75hz,
} skip { disc, fast_seek });

impl CdDrive {
    pub fn new(disc: Option<Inserted>) -> Self {
        Self {
            disc,
            sector: Box::new([0; SECTOR]),
            state: State::default(),
            report_type: ReportType::default(),
            next_clock_play: None,
            interrupt_pending: false,
            status: INITIAL_STATUS,
            audio_sample_idx: 0,
            loaded_audio_sector: false,
            fader_volume: 0,
            current_volume: 0,
            divider_75hz: DIVIDER_75HZ,
            fast_seek: false,
        }
    }

    /// Enables or disables fast CD seek timing.
    pub fn set_fast_seek(&mut self, fast: bool) {
        self.fast_seek = fast;
    }

    /// Whether a savestate gave it only values that it can have.
    pub fn is_sane(&self) -> bool {
        let (_, time, to, clocks, _) = self.state.parts();
        let counts = matches!(
            self.state,
            State::PreparingToPlay { .. } | State::Seeking { .. } | State::TrackSkipping { .. }
        );
        time <= MAX_TIME
            && to <= MAX_TIME
            && (!counts || clocks != 0)
            && self.next_clock_play.is_none_or(|time| time <= MAX_TIME)
            && usize::from(self.audio_sample_idx) < SECTOR
            && self.audio_sample_idx.is_multiple_of(BYTES_PER_AUDIO_SAMPLE)
            && self.fader_volume <= MAX_FADER_VOLUME
            && self.current_volume <= MAX_FADER_VOLUME
            && (1..=DIVIDER_75HZ).contains(&self.divider_75hz)
    }

    pub fn send_command(&mut self, command: [u8; 10]) {
        let playing = if let State::Playing(time) = self.state { Some(time) } else { None };
        let time = self.state.time();

        match command[0] {
            0x01 => {
                // Stop motor
                self.state = State::MotorStopped;
                self.report_type = ReportType::AbsoluteTime;
            }
            0x02 => self.execute_read_toc(command),
            0x03 => self.execute_seek(command, true),
            0x04 => self.execute_seek(command, false),
            // Pause
            0x06 if self.disc.is_some() => self.state = State::Paused(time),
            0x06 => self.state = State::NoDisc,
            // Play. While it looks for a place, it plays when it is there (as in ares)
            0x07 => match &mut self.state {
                State::Seeking { play, .. } => *play = true,
                State::Paused(time) | State::FastForwarding(time) | State::Rewinding(time) => {
                    self.state = State::PreparingToPlay { time: *time, clocks: PLAY_DELAY_CLOCKS };
                }
                _ => {}
            },
            0x08 if self.disc.is_some() => self.state = State::FastForwarding(time),
            0x09 if self.disc.is_some() => self.state = State::Rewinding(time),
            0x0A => self.execute_track_skip(command),
            0x0C => {
                // Close tray
                if matches!(self.state, State::TrayOpening | State::TrayOpen) {
                    self.state = State::TrayClosing;
                }
            }
            // Open tray
            0x0D => self.state = State::TrayOpening,
            // Nothing but the status, or not emulated: $0B, which no BIOS seems to use
            _ => {}
        }

        // Executing any command other than No-op or Read TOC cancels the TOCN report; default to absolute time
        if command[0] != 0x00
            && command[0] != 0x02
            && matches!(self.report_type, ReportType::TrackNStartTime(..))
        {
            self.report_type = ReportType::AbsoluteTime;
        }

        self.update_status();

        if playing.is_some() && !matches!(self.state, State::Playing(..)) {
            // If the drive was playing and a command just changed the state, have it read one more
            // sector on the next clock before it handles the new state (e.g. seeking).
            // Per tests by krikzz, the CDD status changes immediately in response to a command
            // despite this behavior, so changing the state immediately is correct
            self.next_clock_play = playing;
        }
    }

    fn update_status(&mut self) {
        self.status.fill(0);

        // Status 0 is always drive status
        self.status[0] = self.current_status() as u8;

        match self.state {
            // If drive is stopped, leave status as all 0s
            State::MotorStopped => {}
            // If seeking/skipping, return "not ready" status; not doing this causes Lunar to randomly freeze
            State::Seeking { .. }
            | State::TrackSkipping { .. }
            | State::TrayOpening
            | State::TrayOpen
            | State::TrayClosing
            | State::NoDisc => self.status[1] = 0x0F,
            _ => {
                // Status 1 is always report type, and what is in Status 2-8 depends on it
                self.status[1] = self.report_type.to_byte();
                self.update_report();
            }
        }

        // Checksum is the first 9 nibbles summed and then inverted
        let sum = self.status[..9].iter().fold(0_u8, |sum, &nibble| sum.wrapping_add(nibble));
        self.status[9] = !sum & 0x0F;
    }

    fn update_report(&mut self) {
        let Some(disc) = &self.disc else { return };
        let time = self.state.time();
        let flags = if self.reading(false, true) { 0x04 } else { 0x00 };
        let status = &mut self.status;

        match self.report_type {
            ReportType::AbsoluteTime => write_time(time, status),
            ReportType::RelativeTime => {
                let start = disc.track_at(time).map_or(0, |track| disc.track(track.number).1);
                write_time(time.saturating_sub(start), status);
            }
            ReportType::CurrentTrack => {
                let number = disc.track_at(time).map_or(0, |track| track.number);
                (status[2], status[3]) = (number / 10, number % 10);
            }
            ReportType::DiscLength => write_time(disc.end(), status),
            ReportType::StartAndEndTracks => {
                // Both in BCD. The first track is always 1
                let last = disc.last_number();
                (status[3], status[4], status[5]) = (1, last / 10, last % 10);
            }
            ReportType::TrackNStartTime(number) => {
                let (track, start) = disc.track(number);
                write_time(start, status);
                // If this is a data track, OR Status 6 with $08
                status[6] |= if track.audio { 0x00 } else { 0x08 };
                // The lower digit of track number is in Status 8
                status[8] = number % 10;
                return;
            }
        }
        // $04 if playing a data track, $00 otherwise
        status[8] = flags;
    }

    /// Whether it plays a track of this kind, or, with `soon`, is about to.
    fn reading(&self, audio: bool, soon: bool) -> bool {
        let time = match self.state {
            State::Playing(time) => time,
            State::PreparingToPlay { time, .. } if soon => time,
            _ => return false,
        };
        let track = self.disc.as_ref().and_then(|disc| disc.track_at(time));
        track.is_some_and(|track| track.audio == audio)
    }

    fn current_status(&self) -> Status {
        match self.state {
            State::MotorStopped => Status::Stopped,
            State::NoDisc => Status::NoDisc,
            State::Paused(..) => Status::Paused,
            State::PreparingToPlay { .. } | State::Playing(..) => Status::Playing,
            State::Seeking { .. } => Status::Seeking,
            State::TrackSkipping { .. } => Status::TrackSkipping,
            State::FastForwarding(..) | State::Rewinding(..) => Status::Scanning,
            State::DiscStart => Status::DiscStart,
            State::DiscEnd(..) => Status::DiscEnd,
            State::TrayOpening | State::TrayClosing => Status::TrayMoving,
            State::TrayOpen => Status::TrayOpen,
            State::InvalidCommand(..) => Status::InvalidCommand,
            State::ReadingToc => Status::ReadingToc,
        }
    }

    fn execute_read_toc(&mut self, command: [u8; 10]) {
        self.report_type = ReportType::from_command(command);

        match (self.state, &self.disc, self.report_type) {
            (State::MotorStopped, None, _) => self.state = State::NoDisc,
            (State::MotorStopped, Some(_), _) => self.state = State::Paused(0),
            // TOCN reports require reading the TOC; move back to start of disc
            (_, Some(_), ReportType::TrackNStartTime(..)) => self.state = State::ReadingToc,
            _ => {}
        }
    }

    fn execute_seek(&mut self, command: [u8; 10], play: bool) {
        if self.disc.is_none() {
            self.state = State::NoDisc;
            return;
        }

        let time = self.state.time();
        let Some(to) = read_time(command) else {
            self.state = State::InvalidCommand(time);
            return;
        };

        self.state = if to == time {
            there(to, play)
        } else {
            // Enforce a minimum seek time of 7 cycles at 75 Hz
            // At least one game depends on this, the Japanese version of Cobra Command / Thunder Storm FX
            let clocks = if self.fast_seek { 7 } else { cmp::max(7, seek_clocks(time, to)) };
            State::Seeking { time, to, play, clocks }
        };
    }

    fn execute_track_skip(&mut self, command: [u8; 10]) {
        let Some(disc) = &self.disc else {
            self.state = State::NoDisc;
            return;
        };

        // Number of "tracks" to skip is in Command 4-7, as a 16-bit value stored across 4 nibbles
        let tracks =
            command[4..8].iter().fold(0, |tracks, &nibble| tracks << 4 | u32::from(nibble & 0x0F));

        // Treat a "track" as 15 blocks. This isn't completely accurate but it doesn't need to be.
        let time = self.state.time();
        // Command 3 holds direction; treat 0 as positive, non-0 as negative
        let to = if command[3] == 0 {
            cmp::min(time + 15 * tracks, disc.end())
        } else {
            time.saturating_sub(15 * tracks)
        };
        self.state = State::TrackSkipping { time, to, clocks: seek_clocks(time, to) };
    }

    pub fn status(&self) -> [u8; 10] {
        self.status
    }

    /// Whether games see that it plays music: it did read music, and the next sector is music too.
    pub fn playing_audio(&self) -> bool {
        self.loaded_audio_sector && self.reading(true, false)
    }

    /// How many samples there are until its clock of 75 Hz.
    pub fn samples_until_75hz(&self) -> u64 {
        self.divider_75hz.into()
    }

    pub fn set_fader_volume(&mut self, fader_volume: u16) {
        self.fader_volume = cmp::min(MAX_FADER_VOLUME, fader_volume);
    }

    /// Goes on for one of the disc's samples, and gives it.
    pub fn clock_44100hz(
        &mut self,
        rchip: &mut Rchip,
        rchip_dma_args: RchipDmaArgs<'_>,
    ) -> [f64; 2] {
        match self.current_volume.cmp(&self.fader_volume) {
            cmp::Ordering::Less => self.current_volume += 1,
            cmp::Ordering::Greater => self.current_volume -= 1,
            cmp::Ordering::Equal => {}
        }

        let sample = self.sample_audio();

        self.divider_75hz -= 1;
        if self.divider_75hz == 0 {
            self.divider_75hz = DIVIDER_75HZ;
            self.clock_75hz(rchip);
            rchip.clock_75hz();
        } else {
            rchip.clock_44100hz(rchip_dma_args);
        }

        sample
    }

    fn sample_audio(&mut self) -> [f64; 2] {
        // What it read is played while it goes on to the next sector, which can be data. ares plays
        // all of a track's last sector too. The base does not
        if !self.loaded_audio_sector || !matches!(self.state, State::Playing(_)) {
            self.audio_sample_idx = 0;
            return [0.0; 2];
        }

        let at = usize::from(self.audio_sample_idx);
        let volume = fader_multiplier(self.current_volume);
        let sample = |at: usize| {
            let sample = i16::from_le_bytes([self.sector[at], self.sector[at + 1]]);
            volume * f64::from(sample) / -f64::from(i16::MIN)
        };
        let samples = [sample(at), sample(at + 2)];
        self.audio_sample_idx = (self.audio_sample_idx + BYTES_PER_AUDIO_SAMPLE) % SECTOR as u16;
        samples
    }

    fn clock_75hz(&mut self, rchip: &mut Rchip) {
        // A sector of sound is as long as this clock, so it starts with one
        self.audio_sample_idx = 0;

        // CDD interrupt fires once every 1/75 of a second
        self.interrupt_pending = true;

        if let Some(time) = self.next_clock_play.take() {
            // If the state was just changed from playing, read one more sector before handling the
            // new state
            self.handle_playing(time, false, rchip);
            return;
        }

        match self.state {
            State::Seeking { to, play, clocks: 1, .. } => self.state = there(to, play),
            State::Seeking { time, to, play, clocks } => {
                let clocks = clocks - 1;
                self.state = State::Seeking { time: seek_time(time, to, clocks), to, play, clocks };
            }
            State::TrackSkipping { to, clocks: 1, .. } => self.state = State::Paused(to),
            State::TrackSkipping { time, to, clocks } => {
                let clocks = clocks - 1;
                self.state = State::TrackSkipping { time: seek_time(time, to, clocks), to, clocks };
            }
            State::FastForwarding(time) => {
                let end = self.disc.as_ref().map_or(MAX_TIME, Inserted::end);
                let time = time + SCAN_SECTORS;
                self.state =
                    if time >= end { State::DiscEnd(end) } else { State::FastForwarding(time) };
            }
            State::Rewinding(time) => {
                self.state = match time.saturating_sub(SCAN_SECTORS) {
                    0 => State::DiscStart,
                    time => State::Rewinding(time),
                };
            }
            State::PreparingToPlay { time, clocks: 1 } => {
                self.state = State::Playing(time);

                // Ensure that leftover data in the buffer doesn't get played until the buffer is refilled
                self.loaded_audio_sector = false;
            }
            State::PreparingToPlay { time, clocks } => {
                self.state = State::PreparingToPlay { time, clocks: clocks - 1 };
            }
            State::Playing(time) => self.handle_playing(time, true, rchip),
            // Always transition to Reading TOC one clock after the motor is stopped; this fixes
            // a console's own European BIOS freezing after leaving the options menu
            State::MotorStopped if self.disc.is_some() => self.state = State::ReadingToc,
            State::MotorStopped => self.state = State::NoDisc,
            State::TrayOpening => self.state = State::TrayOpen,
            State::TrayClosing => {
                self.state = State::MotorStopped;
                self.report_type = ReportType::AbsoluteTime;
            }
            _ => {}
        }
    }

    fn handle_playing(&mut self, time: u32, change_state: bool, rchip: &mut Rchip) {
        let next = match &mut self.disc {
            None => State::NoDisc,
            Some(disc) => match disc.track_at(time) {
                None => State::DiscEnd(disc.end()),
                Some(track) => {
                    disc.read(time, &mut self.sector);
                    self.loaded_audio_sector = track.audio;
                    rchip.decode_block(&self.sector);
                    State::Playing(time + 1)
                }
            },
        };
        if change_state {
            self.state = next;
        }
    }

    pub fn interrupt_pending(&self) -> bool {
        self.interrupt_pending
    }

    pub fn acknowledge_interrupt(&mut self) {
        self.interrupt_pending = false;
    }

    pub fn reset(&mut self) {
        self.state = State::default();
        self.report_type = ReportType::default();
        self.status = INITIAL_STATUS;
        self.interrupt_pending = false;
    }
}

/// What it does when it has come to where it was sent.
fn there(time: u32, play: bool) -> State {
    if play {
        State::PreparingToPlay { time, clocks: PLAY_DELAY_CLOCKS }
    } else {
        State::Paused(time)
    }
}

fn fader_multiplier(volume: u16) -> f64 {
    // The fader appears to use a linear scale, not logarithmic.
    //
    // Based on LC7883 documentation:
    //   For every volume >3, multiplier is (Bits 9-2)/256
    //   For volumes 1-3, multiplier is (Bit 1)/512 + (Bit 0)/1024. This matches the dB values in LC7883 docs
    //   For volume 0, multiplier is 0 (i.e. attenuation -inf)
    if volume < 4 { f64::from(volume) / 1024.0 } else { f64::from(volume >> 2) / 256.0 }
}

/// A number of two digits. A game can send any bytes as digits.
fn digits(high: u8, low: u8) -> u32 {
    10 * u32::from(high) + u32::from(low)
}

/// A time that the drive can be sent to: minutes in Command 2-3, seconds in 4-5 and sectors in 6-7.
fn read_time(command: [u8; 10]) -> Option<u32> {
    let [minutes, seconds, sectors] = [2, 4, 6].map(|i| digits(command[i], command[i + 1]));
    (minutes < 100 && seconds < 60 && sectors < 75)
        .then_some((minutes * 60 + seconds) * 75 + sectors)
}

/// As [`read_time`] has it, in the status.
fn write_time(time: u32, status: &mut [u8; 10]) {
    let (minutes, seconds, sectors) = split(time);
    for (i, value) in [(2, minutes), (4, seconds), (6, sectors)] {
        status[i] = (value / 10) as u8;
        status[i + 1] = (value % 10) as u8;
    }
}

// TODO this is not accurate, seek times do not scale linearly with sector difference
fn seek_clocks(time: u32, to: u32) -> u8 {
    // Require seek to always take at least 1 cycle
    let clocks = (SEEK_CLOCKS * time.abs_diff(to) + SEEK_SECTORS / 2) / SEEK_SECTORS;
    clocks.clamp(1, u8::MAX.into()) as u8
}

/// Where it is when there are still this many clocks to go.
fn seek_time(time: u32, to: u32, clocks: u8) -> u32 {
    let left = (u32::from(clocks) * SEEK_SECTORS + SEEK_CLOCKS / 2) / SEEK_CLOCKS;
    if time < to { to.saturating_sub(left) } else { cmp::min(to + left, MAX_TIME) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mega_cd::disc::{Disc, DiscTrack};

    /// Data and music in turn. All bytes of a sector are the same, and none is 0.
    struct Mixed;

    impl Disc for Mixed {
        fn tracks(&self) -> Vec<DiscTrack> {
            let track =
                |number, audio, start, end| DiscTrack { number, audio, pause: start, start, end };
            vec![
                track(1, false, 0, 300),
                track(2, true, 300, 600),
                track(3, false, 600, 900),
                track(4, true, 900, 1200),
            ]
        }

        fn read(&mut self, _: u32, bytes: &mut [u8; SECTOR]) -> bool {
            bytes.fill(0x40);
            true
        }
    }

    /// Final Fight CD goes to a track, where the drive pauses, and has it go on before it is there.
    /// Its intro follows the music's time.
    #[test]
    fn a_drive_that_goes_on_while_it_seeks_plays_when_it_is_there() {
        const GO_ON: [u8; 10] = [7, 0, 0, 0, 0, 0, 0, 0, 0, 8];
        let run = |go_on_at: Option<u32>| {
            let mut drive = CdDrive::new(Some(Inserted::new(Box::new(Mixed)).unwrap()));
            let mut rchip = Rchip::new();
            drive.state = State::Seeking { time: 0, to: 200, play: false, clocks: 10 };
            let mut arrived = None;
            for clock in 0..40 {
                if go_on_at == Some(clock) {
                    drive.send_command(GO_ON);
                }
                drive.clock_75hz(&mut rchip);
                if arrived.is_none() && !matches!(drive.state, State::Seeking { .. }) {
                    arrived = Some(clock);
                }
            }
            (arrived, drive.state)
        };
        let (paused_at, paused) = run(None);
        assert!(matches!(paused, State::Paused(200)), "{paused:?}");
        for during in [0, 4, 8] {
            // It takes as long to get there, and plays then
            let (arrived, state) = run(Some(during));
            assert_eq!(arrived, paused_at);
            assert!(matches!(state, State::Playing(time) if time > 200), "{state:?}");
        }
        // Also once it has been paused there
        let (_, state) = run(Some(20));
        assert!(matches!(state, State::Playing(time) if time > 200), "{state:?}");
    }

    #[test]
    fn all_of_the_last_sector_of_music_is_played_before_data() {
        let disc = || Inserted::new(Box::new(Mixed)).unwrap();
        let is_audio = |time| disc().track_at(time).map(|track| track.audio);
        let last: Vec<u32> = (1..disc().end())
            .filter(|&time| is_audio(time) == Some(true) && is_audio(time + 1) == Some(false))
            .collect();
        assert_eq!(last.len(), 1);
        for last in last {
            let mut drive = CdDrive::new(Some(disc()));
            let mut rchip = Rchip::new();
            (drive.fader_volume, drive.current_volume) = (MAX_FADER_VOLUME, MAX_FADER_VOLUME);
            drive.state = State::Playing(last - 1);
            // The last two sectors of music, and then what comes after them
            for music in [true, true, false, false] {
                drive.clock_75hz(&mut rchip);
                for _ in 0..DIVIDER_75HZ {
                    assert_eq!(drive.sample_audio() != [0.0; 2], music, "{last}");
                }
            }
        }
    }
}
