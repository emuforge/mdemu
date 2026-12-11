//! Pure-Rust MD+ / MSU-MD CD-quality audio track player for `mdemu`.
//!
//! Parses companion `.cue`, `.wav` (16-bit stereo PCM), and `.pcm` (raw 44.1 kHz
//! stereo or MSU-1 loop-header) files, handles MD+ / MSU-MD 16-bit register commands,
//! and mixes resampled stereo audio into the Mega Drive's audio output.
//!
//! Zero external dependencies, `#![forbid(unsafe_code)]`, `wasm32-unknown-unknown`
//! compatible, and a strict zero-cost no-op when disabled or when no companion
//! tracks are present.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::sync::Arc;

/// Default CD audio sample rate in Hz.
pub const CD_SAMPLE_RATE: u32 = 44_100;

/// Overlay unlock magic written to `$0003F7FA` to open the MD+ command port.
pub const OVERLAY_UNLOCK_MAGIC: u16 = 0xCD54;

/// A single resolved audio track entry from a `.cue` sheet or numbered companion files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackSource {
    /// Companion filename to read via the host companion provider.
    pub file: String,
    /// Optional starting sample frame offset within the file (from CUE `INDEX 01`).
    pub start_frame: usize,
}

/// Decoded stereo 16-bit PCM track held in memory for playback.
#[derive(Debug, Clone)]
struct LoadedTrack {
    /// Interleaved `[left, right]` 16-bit PCM samples.
    samples: Vec<i16>,
    /// Sample rate in Hz (usually 44,100).
    sample_rate: u32,
    /// Sample frame index to jump back to when looping.
    loop_frame: usize,
}

impl LoadedTrack {
    fn frame_count(&self) -> usize {
        self.samples.len() / 2
    }
}

/// Playback state of [`MdPlusPlayer`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayState {
    /// No track is playing (zero-cost idle).
    #[default]
    Stopped,
    /// Playing the active track.
    Playing,
    /// Paused with position preserved for resume.
    Paused,
}

/// MD+ / MSU-MD companion track catalog and streaming stereo mixer.
///
/// When disabled or when no companion tracks were discovered, [`Self::mix_into`]
/// returns immediately without doing any work or allocating memory.
#[derive(Debug, Clone, Default)]
pub struct MdPlusPlayer {
    enabled: bool,
    catalog: BTreeMap<u8, TrackSource>,
    loaded: BTreeMap<u8, Arc<LoadedTrack>>,
    current_track: Option<u8>,
    state: PlayState,
    looping: bool,
    /// Fractional sample-frame position in 16.16 fixed point (or `f64` for exact rate ratios).
    pos_frame: f64,
    /// Current playback volume (`0..=255`, default `255` = 100%).
    volume: u8,
    /// Remaining fade-out samples before transitioning to [`PlayState::Paused`].
    fade_remaining: u32,
    /// Total fade-out samples for linear ramp computation.
    fade_total: u32,
}

impl MdPlusPlayer {
    /// Creates an empty, disabled [`MdPlusPlayer`].
    #[must_use]
    pub fn new() -> Self {
        Self { volume: 255, ..Self::default() }
    }

    /// Discovers companion audio tracks from `file_names` and loads any `.cue`
    /// sheet via `read_file`.
    ///
    /// Does not read audio payloads yet; individual tracks are decoded lazily
    /// when a play command requests them, or eagerly via [`Self::preload_track`].
    #[must_use]
    pub fn discover<F>(file_names: &[String], read_file: F) -> Self
    where
        F: Fn(&str) -> Option<Arc<[u8]>>,
    {
        let mut catalog = BTreeMap::new();

        // Prefer a .cue sheet if one is present alongside the ROM.
        for name in file_names {
            if has_ext_ignore_case(name, "cue")
                && let Some(bytes) = read_file(name)
                && let Ok(text) = std::str::from_utf8(&bytes)
            {
                let parsed = parse_cue_tracks(text);
                if !parsed.is_empty() {
                    catalog = parsed;
                    break;
                }
            }
        }

        // Fall back to numbered .wav or .pcm companion files (e.g. `game-1.pcm`, `track02.wav`).
        if catalog.is_empty() {
            for name in file_names {
                if (has_ext_ignore_case(name, "wav") || has_ext_ignore_case(name, "pcm"))
                    && let Some(track_num) = parse_trailing_track_number(name)
                {
                    catalog
                        .entry(track_num)
                        .or_insert_with(|| TrackSource { file: name.clone(), start_frame: 0 });
                }
            }
        }

        Self { catalog, volume: 255, ..Self::default() }
    }

    /// Enables or disables MD+ audio mixing.
    #[inline]
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    /// Returns whether MD+ audio is enabled.
    #[inline]
    #[must_use]
    pub const fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// Returns `true` if at least one companion audio track was discovered.
    #[inline]
    #[must_use]
    pub fn has_tracks(&self) -> bool {
        !self.catalog.is_empty()
    }

    /// Returns the number of discovered tracks in the catalog.
    #[inline]
    #[must_use]
    pub fn track_count(&self) -> usize {
        self.catalog.len()
    }

    /// Returns the current [`PlayState`].
    #[inline]
    #[must_use]
    pub const fn state(&self) -> PlayState {
        self.state
    }

    /// Returns the currently selected track number, if any.
    #[inline]
    #[must_use]
    pub const fn current_track(&self) -> Option<u8> {
        self.current_track
    }

    /// Returns the current volume (`0..=255`).
    #[inline]
    #[must_use]
    pub const fn volume(&self) -> u8 {
        self.volume
    }

    /// Returns `true` if audio mixing is active and would modify output samples.
    #[inline]
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.enabled && self.state == PlayState::Playing && self.current_track.is_some()
    }

    /// Stops playback and resets volume to 100%, keeping discovered tracks intact.
    pub fn reset(&mut self) {
        self.current_track = None;
        self.state = PlayState::Stopped;
        self.looping = false;
        self.pos_frame = 0.0;
        self.volume = 255;
        self.fade_remaining = 0;
        self.fade_total = 0;
    }

    /// Preloads a track from raw companion bytes into the track cache.
    pub fn preload_track(&mut self, track: u8, bytes: &[u8], file_name: &str) -> bool {
        let start_frame = self.catalog.get(&track).map_or(0, |src| src.start_frame);
        let Some(decoded) = decode_track_audio(bytes, file_name, start_frame) else {
            return false;
        };
        self.catalog
            .entry(track)
            .or_insert_with(|| TrackSource { file: file_name.to_owned(), start_frame });
        self.loaded.insert(track, Arc::new(decoded));
        true
    }

    /// Processes a 16-bit MD+ / MSU-MD command word written to `$0003F7FE`.
    ///
    /// Commands:
    /// - `0x11xx`: Play track `xx` once.
    /// - `0x12xx` / `0x1Axx`: Play track `xx` looping.
    /// - `0x13xx`: Pause playback (`xx` = fade-out duration in ~60 Hz frames; `0` = immediate).
    /// - `0x14xx`: Resume paused track.
    /// - `0x15xx`: Set volume (`0..=255`).
    pub fn handle_command<F>(&mut self, command: u16, read_file: F)
    where
        F: Fn(&str) -> Option<Arc<[u8]>>,
    {
        let opcode = (command >> 8) as u8;
        let arg = (command & 0x00FF) as u8;

        match opcode {
            0x11 => self.play_track(arg, false, read_file),
            0x12 | 0x1A => self.play_track(arg, true, read_file),
            0x13 => {
                if self.state == PlayState::Playing {
                    if arg == 0 {
                        self.state = PlayState::Paused;
                        self.fade_remaining = 0;
                        self.fade_total = 0;
                    } else {
                        // Approximate 1/60s frames at CD sample rate (~735 samples/frame).
                        let total = u32::from(arg) * (CD_SAMPLE_RATE / 60);
                        self.fade_total = total;
                        self.fade_remaining = total;
                    }
                }
            }
            0x14 => {
                if self.state == PlayState::Paused && self.current_track.is_some() {
                    self.state = PlayState::Playing;
                    self.fade_remaining = 0;
                    self.fade_total = 0;
                }
            }
            0x15 => {
                self.volume = arg;
            }
            _ => {}
        }
    }

    /// Starts playing `track` (1-based), decoding its companion file lazily if needed.
    fn play_track<F>(&mut self, track: u8, looping: bool, read_file: F)
    where
        F: Fn(&str) -> Option<Arc<[u8]>>,
    {
        if track == 0 {
            self.state = PlayState::Stopped;
            self.current_track = None;
            return;
        }
        if !self.loaded.contains_key(&track)
            && let Some(src) = self.catalog.get(&track)
            && let Some(bytes) = read_file(&src.file)
            && let Some(decoded) = decode_track_audio(&bytes, &src.file, src.start_frame)
        {
            self.loaded.insert(track, Arc::new(decoded));
        }

        if self.loaded.contains_key(&track) {
            self.current_track = Some(track);
            self.looping = looping;
            self.pos_frame = 0.0;
            self.fade_remaining = 0;
            self.fade_total = 0;
            self.state = PlayState::Playing;
        } else {
            self.state = PlayState::Stopped;
            self.current_track = None;
        }
    }

    /// Mixes resampled stereo MD+ audio into `stereo_i16` (`[L, R, L, R, ...]`).
    ///
    /// Performs zero work when disabled, stopped, paused, or when no track is loaded.
    pub fn mix_into(&mut self, stereo_i16: &mut [i16], output_rate_hz: f64) {
        if !self.is_active() || stereo_i16.is_empty() || output_rate_hz <= 0.0 {
            return;
        }
        let Some(track_num) = self.current_track else {
            return;
        };
        let Some(track) = self.loaded.get(&track_num).cloned() else {
            self.state = PlayState::Stopped;
            return;
        };
        let total_frames = track.frame_count();
        if total_frames == 0 {
            self.state = PlayState::Stopped;
            return;
        }

        let step = f64::from(track.sample_rate) / output_rate_hz;
        let base_vol = f64::from(self.volume) / 255.0;

        for pair in stereo_i16.as_chunks_mut::<2>().0 {
            let idx = self.pos_frame as usize;
            if idx >= total_frames {
                if self.looping {
                    let loop_start = track.loop_frame.min(total_frames - 1);
                    let loop_len = (total_frames - loop_start) as f64;
                    if loop_len > 0.0 {
                        self.pos_frame =
                            loop_start as f64 + ((self.pos_frame - loop_start as f64) % loop_len);
                    } else {
                        self.state = PlayState::Stopped;
                        break;
                    }
                } else {
                    self.state = PlayState::Stopped;
                    break;
                }
            }

            let idx0 = (self.pos_frame as usize).min(total_frames - 1);
            let frac = self.pos_frame - idx0 as f64;
            let idx1 = if idx0 + 1 < total_frames {
                idx0 + 1
            } else if self.looping {
                track.loop_frame.min(total_frames - 1)
            } else {
                idx0
            };

            let l0 = f64::from(track.samples[idx0 * 2]);
            let r0 = f64::from(track.samples[idx0 * 2 + 1]);
            let l1 = f64::from(track.samples[idx1 * 2]);
            let r1 = f64::from(track.samples[idx1 * 2 + 1]);

            let mut gain = base_vol;
            if self.fade_remaining > 0 {
                let fade = f64::from(self.fade_remaining) / f64::from(self.fade_total.max(1));
                gain *= fade;
                self.fade_remaining -= 1;
                if self.fade_remaining == 0 {
                    self.state = PlayState::Paused;
                    self.fade_total = 0;
                    break;
                }
            }

            let l = ((l0 + (l1 - l0) * frac) * gain).round() as i32;
            let r = ((r0 + (r1 - r0) * frac) * gain).round() as i32;
            pair[0] =
                (i32::from(pair[0]) + l).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;
            pair[1] =
                (i32::from(pair[1]) + r).clamp(i32::from(i16::MIN), i32::from(i16::MAX)) as i16;

            self.pos_frame += step;
        }
    }
}

/// Parses a CUE sheet and extracts all `AUDIO` tracks (`1..=99`) with their
/// backing filenames and optional `INDEX 01` starting frame offsets.
#[must_use]
pub fn parse_cue_tracks(cue_text: &str) -> BTreeMap<u8, TrackSource> {
    let mut tracks = BTreeMap::new();
    let mut current_file: Option<String> = None;
    let mut current_track: Option<u8> = None;
    let mut current_is_audio = false;

    for raw_line in cue_text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("FILE ") {
            if let Some(name) = extract_cue_filename(line) {
                current_file = Some(name);
            }
            current_track = None;
            current_is_audio = false;
        } else if upper.starts_with("TRACK ") {
            let mut parts = line.split_whitespace();
            let _kw = parts.next();
            let num = parts.next().and_then(|s| s.parse::<u8>().ok());
            let kind = parts.next().map(str::to_ascii_uppercase);
            current_track = num;
            current_is_audio = kind.as_deref() == Some("AUDIO");
            if current_is_audio
                && let (Some(n), Some(file)) = (current_track, current_file.as_ref())
            {
                tracks
                    .entry(n)
                    .or_insert_with(|| TrackSource { file: file.clone(), start_frame: 0 });
            }
        } else if upper.starts_with("INDEX ") && current_is_audio {
            let mut parts = line.split_whitespace();
            let _kw = parts.next();
            let idx_num = parts.next();
            let msf = parts.next();
            if idx_num == Some("01")
                && let (Some(n), Some(msf_str)) = (current_track, msf)
                && let Some(frames) = parse_msf_to_sample_frames(msf_str)
                && let Some(entry) = tracks.get_mut(&n)
            {
                entry.start_frame = frames;
            }
        }
    }

    tracks
}

fn extract_cue_filename(line: &str) -> Option<String> {
    let rest = line.get(5..)?.trim_start();
    if let Some(after_quote) = rest.strip_prefix('"') {
        let end = after_quote.find('"')?;
        Some(after_quote[..end].to_owned())
    } else {
        rest.split_whitespace().next().map(str::to_owned)
    }
}

fn parse_msf_to_sample_frames(msf: &str) -> Option<usize> {
    let mut parts = msf.split(':');
    let m: usize = parts.next()?.parse().ok()?;
    let s: usize = parts.next()?.parse().ok()?;
    let f: usize = parts.next()?.parse().ok()?;
    let sectors = (m * 60 + s) * 75 + f;
    // 1 CDDA sector = 2352 bytes = 588 stereo 16-bit sample frames.
    Some(sectors * 588)
}

/// Parses a trailing track number (`1..=99`) from a filename stem such as
/// `game-1.pcm`, `game-02.wav`, or `track03.wav`.
#[must_use]
pub fn parse_trailing_track_number(name: &str) -> Option<u8> {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let (stem, _) = base.rsplit_once('.')?;
    let digits_start = stem.bytes().rposition(|b| !b.is_ascii_digit()).map_or(0, |i| i + 1);
    let digits = &stem[digits_start..];
    if digits.is_empty() {
        return None;
    }
    let num: u8 = digits.parse().ok()?;
    (1..=99).contains(&num).then_some(num)
}

fn has_ext_ignore_case(name: &str, ext: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| e.eq_ignore_ascii_case(ext))
}

/// Decodes RIFF/WAVE 16-bit PCM or MSU-1 / raw 44.1 kHz stereo `.pcm` bytes.
fn decode_track_audio(bytes: &[u8], file_name: &str, start_frame: usize) -> Option<LoadedTrack> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WAVE" {
        return decode_wav(bytes, start_frame);
    }
    if bytes.len() >= 8 && &bytes[0..4] == b"MSU1" {
        let loop_frame = u32::from_le_bytes([bytes[4], bytes[5], bytes[6], bytes[7]]) as usize;
        let samples = decode_le_i16_stereo(&bytes[8..], start_frame);
        if samples.is_empty() {
            return None;
        }
        return Some(LoadedTrack {
            samples,
            sample_rate: CD_SAMPLE_RATE,
            loop_frame: loop_frame.saturating_sub(start_frame),
        });
    }
    if has_ext_ignore_case(file_name, "pcm") || has_ext_ignore_case(file_name, "bin") {
        let samples = decode_le_i16_stereo(bytes, start_frame);
        if samples.is_empty() {
            return None;
        }
        return Some(LoadedTrack { samples, sample_rate: CD_SAMPLE_RATE, loop_frame: 0 });
    }
    None
}

fn decode_wav(bytes: &[u8], start_frame: usize) -> Option<LoadedTrack> {
    let mut pos = 12usize;
    let mut audio_format = 0u16;
    let mut channels = 0u16;
    let mut sample_rate = CD_SAMPLE_RATE;
    let mut bits_per_sample = 0u16;
    let mut data_slice: Option<&[u8]> = None;

    while pos + 8 <= bytes.len() {
        let id = &bytes[pos..pos + 4];
        let size =
            u32::from_le_bytes([bytes[pos + 4], bytes[pos + 5], bytes[pos + 6], bytes[pos + 7]])
                as usize;
        let body_start = pos + 8;
        let body_end = body_start.saturating_add(size).min(bytes.len());
        let body = &bytes[body_start..body_end];

        if id == b"fmt " && body.len() >= 16 {
            audio_format = u16::from_le_bytes([body[0], body[1]]);
            channels = u16::from_le_bytes([body[2], body[3]]);
            sample_rate = u32::from_le_bytes([body[4], body[5], body[6], body[7]]);
            bits_per_sample = u16::from_le_bytes([body[14], body[15]]);
        } else if id == b"data" {
            data_slice = Some(body);
        }

        // RIFF chunks are padded to an even byte boundary.
        pos = body_end + (size & 1);
    }

    if audio_format != 1 || bits_per_sample != 16 || sample_rate == 0 {
        return None;
    }
    let data = data_slice?;
    let samples = match channels {
        2 => decode_le_i16_stereo(data, start_frame),
        1 => {
            let start_byte = start_frame.saturating_mul(2);
            if start_byte >= data.len() {
                return None;
            }
            let mut out = Vec::with_capacity(data.len() - start_byte);
            for chunk in data[start_byte..].as_chunks::<2>().0 {
                let s = i16::from_le_bytes(*chunk);
                out.push(s);
                out.push(s);
            }
            out
        }
        _ => return None,
    };

    if samples.is_empty() {
        return None;
    }
    Some(LoadedTrack { samples, sample_rate, loop_frame: 0 })
}

fn decode_le_i16_stereo(bytes: &[u8], start_frame: usize) -> Vec<i16> {
    let start_byte = start_frame.saturating_mul(4);
    if start_byte >= bytes.len() {
        return Vec::new();
    }
    let slice = &bytes[start_byte..];
    let frame_count = slice.len() / 4;
    let mut out = Vec::with_capacity(frame_count * 2);
    for frame in slice.as_chunks::<4>().0 {
        out.push(i16::from_le_bytes([frame[0], frame[1]]));
        out.push(i16::from_le_bytes([frame[2], frame[3]]));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_wav(sample_rate: u32, samples: &[(i16, i16)]) -> Vec<u8> {
        let data_len = (samples.len() * 4) as u32;
        let riff_len = 36 + data_len;
        let mut out = Vec::with_capacity(44 + data_len as usize);
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&riff_len.to_le_bytes());
        out.extend_from_slice(b"WAVE");
        out.extend_from_slice(b"fmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes()); // PCM
        out.extend_from_slice(&2u16.to_le_bytes()); // Stereo
        out.extend_from_slice(&sample_rate.to_le_bytes());
        out.extend_from_slice(&(sample_rate * 4).to_le_bytes());
        out.extend_from_slice(&4u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&data_len.to_le_bytes());
        for &(l, r) in samples {
            out.extend_from_slice(&l.to_le_bytes());
            out.extend_from_slice(&r.to_le_bytes());
        }
        out
    }

    #[test]
    fn disabled_or_idle_player_is_exact_zero_cost_noop() {
        let mut player = MdPlusPlayer::new();
        let original = [100i16, -200, 300, -400];
        let mut buf = original;

        player.mix_into(&mut buf, 53_267.0);
        assert_eq!(buf, original);
        assert!(!player.is_active());
    }

    #[test]
    fn parses_cue_sheet_audio_tracks_and_index_offsets() {
        let cue = r#"
FILE "game.bin" BINARY
  TRACK 01 MODE1/2352
    INDEX 01 00:00:00
FILE "track02.wav" WAVE
  TRACK 02 AUDIO
    INDEX 01 00:00:00
FILE "combined.pcm" BINARY
  TRACK 03 AUDIO
    INDEX 01 00:02:00
"#;
        let tracks = parse_cue_tracks(cue);
        assert_eq!(tracks.len(), 2);
        assert_eq!(tracks[&2], TrackSource { file: "track02.wav".into(), start_frame: 0 });
        assert_eq!(
            tracks[&3],
            TrackSource { file: "combined.pcm".into(), start_frame: 2 * 75 * 588 }
        );
    }

    #[test]
    fn discovers_numbered_companions_and_mixes_wav_and_msu1_pcm() {
        let wav = Arc::<[u8]>::from(make_wav(44_100, &[(1000, -1000); 64]));
        let mut pcm = Vec::new();
        pcm.extend_from_slice(b"MSU1");
        pcm.extend_from_slice(&4u32.to_le_bytes()); // loop at frame 4
        for _ in 0..16 {
            pcm.extend_from_slice(&2000i16.to_le_bytes());
            pcm.extend_from_slice(&(-2000i16).to_le_bytes());
        }
        let pcm = Arc::<[u8]>::from(pcm);

        let files = vec!["sonic-1.wav".into(), "sonic-2.pcm".into()];
        let reader = |name: &str| match name {
            "sonic-1.wav" => Some(Arc::clone(&wav)),
            "sonic-2.pcm" => Some(Arc::clone(&pcm)),
            _ => None,
        };

        let mut player = MdPlusPlayer::discover(&files, reader);
        assert_eq!(player.track_count(), 2);
        player.set_enabled(true);

        // Play track 1 once.
        player.handle_command(0x1101, reader);
        assert_eq!(player.state(), PlayState::Playing);
        assert_eq!(player.current_track(), Some(1));

        let mut mix = [100i16, -100, 100, -100];
        player.mix_into(&mut mix, 44_100.0);
        assert_eq!(mix, [1100, -1100, 1100, -1100]);

        // Set volume to ~50% (128/255) and play track 2 looping.
        player.handle_command(0x1580, reader);
        player.handle_command(0x1202, reader);
        assert_eq!(player.volume(), 128);
        let mut loop_mix = [0i16; 64]; // 32 stereo frames > 16-frame track, exercises loop
        player.mix_into(&mut loop_mix, 44_100.0);
        assert_eq!(player.state(), PlayState::Playing);
        assert!(loop_mix[0] > 900 && loop_mix[0] < 1100);
        assert!(loop_mix[1] < -900 && loop_mix[1] > -1100);

        // Pause immediately and resume.
        player.handle_command(0x1300, reader);
        assert_eq!(player.state(), PlayState::Paused);
        let mut paused_buf = [50i16, -50];
        player.mix_into(&mut paused_buf, 44_100.0);
        assert_eq!(paused_buf, [50, -50]);

        player.handle_command(0x1400, reader);
        assert_eq!(player.state(), PlayState::Playing);
    }

    #[test]
    fn parses_trailing_track_numbers_safely() {
        assert_eq!(parse_trailing_track_number("game-1.pcm"), Some(1));
        assert_eq!(parse_trailing_track_number("tracks/Track_09.WAV"), Some(9));
        assert_eq!(parse_trailing_track_number("game-0.pcm"), None);
        assert_eq!(parse_trailing_track_number("game.bin"), None);
    }
}
