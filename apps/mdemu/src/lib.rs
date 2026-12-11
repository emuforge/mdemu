//! mdemu's standalone mode. The app is forge's: this says what the Mega Drive is, and joins its
//! core to it, with forge's reader of discs for the Mega CD.
//!
//! It is a library so that Android can load it, and so that a front end with several cores in it
//! can take this one ([`CORE`]): the desktop's `main` (`main.rs`) and Android's `android_main`
//! (with the feature `activity`, on by default) both start forge-app with [`EMULATOR`].
#![deny(unsafe_code)]

use std::f32::consts::TAU;

use forge_app::screen::Screen;
#[cfg(feature = "md-plus")]
use forge_app::standalone::CompanionFiles;
use forge_app::standalone::{
    Button, Console, Core, Emulator, Opens, PLAYERS, Setting, Start, Values,
};
#[cfg(feature = "autofire")]
use forge_extra_autofire::{Autofire, TurboRate};
#[cfg(feature = "ntsc")]
use forge_extra_ntsc::{NtscFilter, NtscMode};
#[cfg(feature = "overscan")]
use forge_extra_overscan::OverscanPreset;
#[cfg(feature = "speed")]
use forge_extra_speed::PercentOverclock;
#[cfg(feature = "md-plus")]
use md_plus::MdPlusPlayer;
use mdemu_core::{ControllerKind, FrameSize, MegaDrive, Pad, Region, Settings};
use mdemu_disc::{Disc, disc_data};

const fn button(name: &'static str, pad: &'static str) -> Button {
    Button { name, pad }
}

/// By position. A, B and C are a row under the right thumb, so they are the left, bottom and
/// right buttons. Of the row above them, Y is over B, so it is the top one, and X and Z are the
/// shoulders on their sides.
static BUTTONS: [Button; 12] = [
    button("a", "west"),
    button("b", "south"),
    button("c", "east"),
    button("x", "l1"),
    button("y", "north"),
    button("z", "r1"),
    button("start", "start"),
    button("mode", "select"),
    button("up", "up"),
    button("down", "down"),
    button("left", "left"),
    button("right", "right"),
];

/// Bitmask of action buttons (A, B, C, X, Y, Z) eligible for autofire.
#[cfg(feature = "autofire")]
const AUTOFIRE_MASK: u32 = 0x003F;

/// Model 1 Genesis analog audio low-pass filter cutoff frequency in Hz.
const MODEL1_LPF_CUTOFF_HZ: f32 = 3400.0;

/// Controller port device choices.
const PORT_DEVICES: Values =
    Values::Choice(&["6-Button Pad", "3-Button Pad", "Multitap", "Light Gun", "Mouse"]);

const fn setting(
    name: &'static str,
    label: &'static str,
    values: Values,
    default: i32,
    at_reset: bool,
    on_controls: bool,
) -> Setting {
    Setting { name, label, values, default, at_reset, on_controls, excludes: "", per_game: false }
}

/// Flat settings list ordered from most-used player options to advanced hardware options.
static SETTINGS: &[Setting] = &[
    setting(
        "region",
        "Region",
        Values::Choice(&["Auto", "Americas", "Japan", "Europe"]),
        0,
        true,
        false,
    ),
    setting("port_1", "Port 1", PORT_DEVICES, 0, false, true),
    setting("port_2", "Port 2", PORT_DEVICES, 0, false, true),
    setting(
        "fm_chip",
        "FM chip",
        Values::Choice(&["YM2612 (Model 1)", "YM3438 (Model 2)"]),
        0,
        false,
        false,
    ),
    setting(
        "audio_filter",
        "Audio filter",
        Values::Choice(&["Off", "Model 1 Low-Pass"]),
        0,
        false,
        false,
    ),
    #[cfg(feature = "ntsc")]
    setting(
        "ntsc_filter",
        "NTSC filter",
        Values::Choice(forge_extra_ntsc::BLEED_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "overscan")]
    setting(
        "overscan",
        "Overscan",
        Values::Choice(forge_extra_overscan::STANDARD_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "md-plus")]
    setting("md_plus", "MD+ audio", Values::Toggle, 0, false, false),
    #[cfg(feature = "audio_mix")]
    setting("sound_output", "Sound output", Values::Choice(&["Stereo", "Mono"]), 0, false, false),
    #[cfg(feature = "audio_mix")]
    setting("fm_volume", "FM volume", Values::Range(0, 200, 10, "%"), 100, false, false),
    #[cfg(feature = "audio_mix")]
    setting("psg_volume", "PSG volume", Values::Range(0, 200, 10, "%"), 100, false, false),
    #[cfg(feature = "speed")]
    setting(
        "cpu_overclock",
        "CPU overclock",
        Values::Choice(&forge_extra_speed::PERCENT_CHOICES),
        0,
        false,
        false,
    ),
    #[cfg(feature = "speed")]
    setting("no_sprite_limit", "Remove sprite limit", Values::Toggle, 0, false, false),
    #[cfg(feature = "autofire")]
    setting("turbo_rate", "Autofire", Values::Choice(&TurboRate::CHOICES), 0, false, true),
    setting("cd_speed", "CD speed", Values::Choice(&["Console (1x)", "Fast"]), 0, false, false),
    setting("disc-32x", "32X with discs", Values::Choice(&["Auto", "Always"]), 0, true, false),
    setting("ram-cartridge", "RAM cartridge", Values::Toggle, 0, true, false),
    setting("cd_bram", "CD backup RAM", Values::Choice(&["Per-Game", "Shared"]), 0, true, false),
    setting("tmss", "TMSS", Values::Toggle, 0, true, false),
    setting(
        "interlace_mode",
        "Interlace mode",
        Values::Choice(&["Single Field", "Double Field"]),
        0,
        false,
        false,
    ),
];

/// Looks up the index of a setting in [`SETTINGS`] by its key name.
fn setting_index(name: &str) -> Option<usize> {
    SETTINGS.iter().position(|s| s.name == name)
}

/// Reads a setting's current integer value from `settings`, falling back to its default.
fn setting_value(settings: &[i32], name: &str) -> i32 {
    setting_index(name)
        .map(|i| settings.get(i).copied().unwrap_or(SETTINGS[i].default))
        .unwrap_or(0)
}

/// What forge-app runs.
pub static EMULATOR: Emulator = Emulator {
    name: "mdemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["md", "gen", "smd", "bin", "32x"],
    buttons: &BUTTONS,
    settings: SETTINGS,
    own_screen: false,
    help: "\
Keys: arrows or W A S D, C (A), Z (B), X (C), 1 (X), V (Y), 2 (Z), Enter (start),
      Backspace (mode)
Gamepad: D-pad or left stick, left button (A), bottom (B), right (C), top (Y),
      shoulders (X and Z), start, select (mode)",
    load: |game, start| Ok(Box::new(Game::load(game, start)?)),
};

/// A picture's shape with square dots.
fn square(size: FrameSize) -> f64 {
    // A picture of two fields has twice the lines in the same height.
    let height = if size.height > 240 { size.height / 2 } else { size.height };
    // With a 32X and narrow dots from the console, each of the 32X's dots is four wide.
    let width = f64::from(size.width) / if size.width > 320 { 4.0 } else { 1.0 };
    width / f64::from(height)
}

fn controller_kind(value: i32) -> ControllerKind {
    match value {
        1 => ControllerKind::ThreeButtons,
        _ => ControllerKind::SixButtons,
    }
}

fn pad(held: u16) -> Pad {
    let [a, b, c, x, y, z, start, mode, up, down, left, right] =
        std::array::from_fn(|bit| held & 1 << bit != 0);
    Pad { up, down, left, right, a, b, c, x, y, z, start, mode }
}

fn console_settings(settings: &[i32]) -> Settings {
    Settings {
        region: match setting_value(settings, "region") {
            1 => Some(Region::Americas),
            2 => Some(Region::Japan),
            3 => Some(Region::Europe),
            _ => None,
        },
        disc_32x: setting_value(settings, "disc-32x") == 1,
        ram_cartridge: setting_value(settings, "ram-cartridge") == 1,
        controllers: [
            controller_kind(setting_value(settings, "port_1")),
            controller_kind(setting_value(settings, "port_2")),
        ],
        tmss: setting_value(settings, "tmss") != 0,
        ..Settings::default()
    }
}

struct Game {
    console: MegaDrive,
    /// What its id is made from: a cartridge's data, without what a copier added, or what
    /// [`disc_data`] gives.
    data: Vec<u8>,
    /// Whether a Mega CD disc is loaded (and not a cartridge).
    is_disc: bool,
    /// Whether Mega CD backup RAM is stored in the shared port-0 card file instead of per-game.
    shared_cd_bram: bool,
    /// Selected controller kinds for ports 1 and 2.
    controllers: [ControllerKind; 2],
    /// Whether the Model 1 ~3.4 kHz analog audio low-pass filter is active.
    audio_filter: bool,
    /// 1-pole low-pass filter state (`[left, right]`).
    lpf_state: [f32; 2],
    /// Cached 1-pole filter smoothing coefficient `alpha`.
    lpf_alpha: f32,
    /// Interlace presentation mode (`false` = Single Field, `true` = Double Field).
    double_field: bool,
    /// Scratch stereo audio buffer populated only when audio post-processing is active.
    audio_buf: Vec<i16>,
    /// Whether `audio_buf` holds processed audio for the last frame.
    audio_processed: bool,
    /// Scratch RGBA frame buffer used only when video post-processing or overscan is active.
    video_buf: Vec<u8>,
    #[cfg(feature = "overscan")]
    crop_buf: Vec<u8>,
    #[cfg(feature = "overscan")]
    overscan: OverscanPreset,
    #[cfg(feature = "ntsc")]
    ntsc_mode: NtscMode,
    #[cfg(feature = "ntsc")]
    ntsc_filter: NtscFilter,
    #[cfg(feature = "audio_mix")]
    mono_audio: bool,
    #[cfg(feature = "audio_mix")]
    fm_volume: u16,
    #[cfg(feature = "audio_mix")]
    psg_volume: u16,
    #[cfg(feature = "autofire")]
    turbo_rate: TurboRate,
    #[cfg(feature = "autofire")]
    autofire: [Autofire; 2],
    #[cfg(feature = "md-plus")]
    companions: CompanionFiles,
    #[cfg(feature = "md-plus")]
    md_plus_enabled: bool,
    #[cfg(feature = "md-plus")]
    md_plus_discovered: bool,
    #[cfg(feature = "md-plus")]
    md_plus: MdPlusPlayer,
}

impl Game {
    fn from_console(
        console: MegaDrive,
        data: Vec<u8>,
        is_disc: bool,
        shared_cd_bram: bool,
        start: &Start,
    ) -> Self {
        let settings = start.settings();
        let (samples, seconds) = console.sound_rate();
        let sample_rate = samples as f32 / seconds as f32;
        let omega = TAU * MODEL1_LPF_CUTOFF_HZ;
        let lpf_alpha = omega / (omega + sample_rate);

        let controllers = [
            controller_kind(setting_value(settings, "port_1")),
            controller_kind(setting_value(settings, "port_2")),
        ];

        let mut game = Self {
            console,
            data,
            is_disc,
            shared_cd_bram,
            controllers,
            audio_filter: false,
            lpf_state: [0.0; 2],
            lpf_alpha,
            double_field: false,
            audio_buf: Vec::new(),
            audio_processed: false,
            video_buf: Vec::new(),
            #[cfg(feature = "overscan")]
            crop_buf: Vec::new(),
            #[cfg(feature = "overscan")]
            overscan: OverscanPreset::Off,
            #[cfg(feature = "ntsc")]
            ntsc_mode: NtscMode::Off,
            #[cfg(feature = "ntsc")]
            ntsc_filter: NtscFilter::new(),
            #[cfg(feature = "audio_mix")]
            mono_audio: false,
            #[cfg(feature = "audio_mix")]
            fm_volume: 100,
            #[cfg(feature = "audio_mix")]
            psg_volume: 100,
            #[cfg(feature = "autofire")]
            turbo_rate: TurboRate::Off,
            #[cfg(feature = "autofire")]
            autofire: [Autofire::new(); 2],
            #[cfg(feature = "md-plus")]
            companions: start.companions().clone(),
            #[cfg(feature = "md-plus")]
            md_plus_enabled: false,
            #[cfg(feature = "md-plus")]
            md_plus_discovered: false,
            #[cfg(feature = "md-plus")]
            md_plus: MdPlusPlayer::new(),
        };

        for (idx, s) in SETTINGS.iter().enumerate() {
            if !s.at_reset {
                let value = settings.get(idx).copied().unwrap_or(s.default);
                game.set(idx, value);
            }
        }
        game
    }

    fn load(game: &[u8], start: &Start) -> Result<Self, String> {
        let console = MegaDrive::load(game, None, &console_settings(start.settings()));
        let console = console.map_err(|e| e.to_string())?;
        Ok(Self::from_console(console, mdemu_core::cartridge_data(game), false, false, start))
    }

    fn load_disc(disc: forge_disc::Disc, start: &Start) -> Result<Self, String> {
        let mut disc = Box::new(Disc(disc));
        let data = disc_data(&mut *disc);
        let shared_cd_bram = setting_value(start.settings(), "cd_bram") == 1;
        let saved = if shared_cd_bram { start.card(0)? } else { None };
        let console =
            MegaDrive::load_disc(disc, saved.as_deref(), &console_settings(start.settings()));
        Ok(Self::from_console(
            console.map_err(|e| e.to_string())?,
            data,
            true,
            shared_cd_bram,
            start,
        ))
    }

    #[cfg(feature = "md-plus")]
    fn ensure_md_plus_discovered(&mut self) {
        if self.md_plus_discovered || self.is_disc || self.companions.is_empty() {
            self.md_plus_discovered = true;
            return;
        }
        let files = self.companions.list();
        let companions = &self.companions;
        self.md_plus = MdPlusPlayer::discover(&files, |name| companions.read(name));
        self.md_plus_discovered = true;
    }

    fn needs_audio_postprocess(&self) -> bool {
        #[cfg(feature = "audio_mix")]
        if self.mono_audio {
            return true;
        }
        #[cfg(feature = "md-plus")]
        if self.md_plus.is_active() {
            return true;
        }
        self.audio_filter
    }

    fn process_audio(&mut self) {
        #[cfg(feature = "md-plus")]
        if self.md_plus_enabled && !self.is_disc {
            let cmds = self.console.drain_md_plus_commands();
            if !cmds.is_empty() {
                let companions = &self.companions;
                for cmd in cmds {
                    self.md_plus.handle_command(cmd, |name| companions.read(name));
                }
            }
        }

        if !self.needs_audio_postprocess() {
            self.audio_processed = false;
            return;
        }

        let raw = self.console.sound();
        self.audio_buf.clear();
        self.audio_buf.extend_from_slice(raw);

        if self.audio_filter {
            let alpha = self.lpf_alpha;
            for pair in self.audio_buf.as_chunks_mut::<2>().0 {
                for ch in 0..2 {
                    let x = f32::from(pair[ch]);
                    let y = self.lpf_state[ch] + alpha * (x - self.lpf_state[ch]);
                    self.lpf_state[ch] = if y.abs() < 1e-20 { 0.0 } else { y };
                    pair[ch] = y.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16;
                }
            }
        }

        #[cfg(feature = "md-plus")]
        if self.md_plus.is_active() {
            let rate = self.sound_rate();
            self.md_plus.mix_into(&mut self.audio_buf, rate);
        }

        #[cfg(feature = "audio_mix")]
        if self.mono_audio {
            for pair in self.audio_buf.as_chunks_mut::<2>().0 {
                let mono = ((i32::from(pair[0]) + i32::from(pair[1])) / 2) as i16;
                pair[0] = mono;
                pair[1] = mono;
            }
        }

        self.audio_processed = true;
    }

    fn video_filters_active(&self) -> bool {
        #[cfg(feature = "ntsc")]
        if !self.ntsc_mode.is_off() {
            return true;
        }
        #[cfg(feature = "overscan")]
        if !self.overscan.is_off() {
            return true;
        }
        false
    }
}

impl Console for Game {
    fn data(&self) -> Vec<u8> {
        self.data.clone()
    }

    fn about(&self) -> (&'static str, String) {
        let region = match self.console.region() {
            Region::Americas => "Americas",
            Region::Japan => "Japan",
            Region::Europe => "Europe",
        };
        ("Region", region.into())
    }

    fn run_frame(&mut self, mut held: [u16; PLAYERS]) {
        #[cfg(feature = "autofire")]
        if !self.turbo_rate.is_off() {
            for (slot, af) in held.iter_mut().take(2).zip(self.autofire.iter_mut()) {
                *slot = af.apply(u32::from(*slot), AUTOFIRE_MASK, self.turbo_rate) as u16;
            }
        }
        self.console.run_frame([pad(held[0]), pad(held[1])]);
        self.process_audio();
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        let (picture, size) = self.console.picture();
        let single_field_drop = !self.double_field && size.height > 240;

        if !single_field_drop && !self.video_filters_active() {
            // Zero-copy fast path: write each dot directly into the screen buffer.
            let into = screen.pixels(size.width, size.height);
            for (out, color) in into.as_chunks_mut::<4>().0.iter_mut().zip(picture) {
                *out = [color.r, color.g, color.b, 0xFF];
            }
            return Ok(());
        }

        let w = size.width as usize;
        let h = if single_field_drop { (size.height / 2) as usize } else { size.height as usize };
        let byte_len = w * h * 4;
        self.video_buf.resize(byte_len, 0);

        if single_field_drop {
            for y in 0..h {
                let src_row = &picture[(y * 2 * w)..((y * 2 + 1) * w)];
                let dst_row = &mut self.video_buf[(y * w * 4)..((y + 1) * w * 4)];
                for (out, color) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(src_row) {
                    *out = [color.r, color.g, color.b, 0xFF];
                }
            }
        } else {
            for (out, color) in self.video_buf.as_chunks_mut::<4>().0.iter_mut().zip(picture) {
                *out = [color.r, color.g, color.b, 0xFF];
            }
        }

        #[cfg(feature = "ntsc")]
        if !self.ntsc_mode.is_off() {
            self.ntsc_filter.apply_rgba(&mut self.video_buf, w, h, self.ntsc_mode);
        }

        #[cfg(feature = "overscan")]
        if !self.overscan.is_off() {
            let crop = self.overscan.crop_for_dimensions(w, h);
            if !crop.is_empty() {
                let (cw, ch) = forge_extra_overscan::crop_rgba(
                    &self.video_buf,
                    w,
                    h,
                    crop,
                    &mut self.crop_buf,
                );
                let into = screen.pixels(cw as u32, ch as u32);
                into.copy_from_slice(&self.crop_buf);
                return Ok(());
            }
        }

        let into = screen.pixels(w as u32, h as u32);
        into.copy_from_slice(&self.video_buf);
        Ok(())
    }

    fn square(&self) -> f64 {
        let size = self.console.picture().1;
        #[cfg(feature = "overscan")]
        if !self.overscan.is_off() {
            let h = if size.height > 240 { size.height / 2 } else { size.height };
            let crop = self.overscan.crop_for_dimensions(size.width as usize, h as usize);
            if !crop.is_empty() {
                let clamped =
                    forge_extra_overscan::clamp_crop(size.width as usize, h as usize, crop);
                let cw = (size.width as usize - clamped.left - clamped.right) as u32;
                let ch = (h as usize - clamped.top - clamped.bottom) as u32;
                return square(FrameSize { width: cw, height: ch });
            }
        }
        square(size)
    }

    fn sound(&self) -> &[i16] {
        if self.audio_processed { &self.audio_buf } else { self.console.sound() }
    }

    fn sound_rate(&self) -> f64 {
        let (samples, seconds) = self.console.sound_rate();
        samples as f64 / seconds as f64
    }

    fn frame_rate(&self) -> f64 {
        let (frames, seconds) = self.console.frame_rate();
        frames as f64 / seconds as f64
    }

    fn set(&mut self, setting: usize, value: i32) {
        let Some(info) = SETTINGS.get(setting) else {
            return;
        };
        match info.name {
            "port_1" => {
                self.controllers[0] = controller_kind(value);
                self.console.set_controllers(self.controllers);
            }
            "port_2" => {
                self.controllers[1] = controller_kind(value);
                self.console.set_controllers(self.controllers);
            }
            "fm_chip" => {
                self.console.set_ym3438(value == 1);
            }
            "audio_filter" => {
                self.audio_filter = value == 1;
                if !self.audio_filter {
                    self.lpf_state = [0.0; 2];
                }
            }
            #[cfg(feature = "ntsc")]
            "ntsc_filter" => {
                self.ntsc_mode = NtscMode::from_bleed_index(usize::try_from(value).unwrap_or(0));
                if self.ntsc_mode.is_off() {
                    self.ntsc_filter.reset();
                }
            }
            #[cfg(feature = "overscan")]
            "overscan" => {
                self.overscan =
                    OverscanPreset::from_standard_index(usize::try_from(value).unwrap_or(0));
            }
            #[cfg(feature = "md-plus")]
            "md_plus" => {
                let on = value != 0 && !self.is_disc;
                self.md_plus_enabled = on;
                if on {
                    self.ensure_md_plus_discovered();
                    let active = self.md_plus.has_tracks();
                    self.md_plus.set_enabled(active);
                    self.console.set_md_plus_enabled(active);
                } else {
                    self.md_plus.set_enabled(false);
                    self.console.set_md_plus_enabled(false);
                }
            }
            #[cfg(feature = "audio_mix")]
            "sound_output" => {
                self.mono_audio = value == 1;
            }
            #[cfg(feature = "audio_mix")]
            "fm_volume" => {
                self.fm_volume = value.clamp(0, 200) as u16;
                self.console.set_channel_volumes(self.fm_volume, self.psg_volume);
            }
            #[cfg(feature = "audio_mix")]
            "psg_volume" => {
                self.psg_volume = value.clamp(0, 200) as u16;
                self.console.set_channel_volumes(self.fm_volume, self.psg_volume);
            }
            #[cfg(feature = "speed")]
            "cpu_overclock" => {
                let oc = PercentOverclock::from_index(usize::try_from(value).unwrap_or(0));
                self.console.set_cpu_overclock(oc.percent());
            }
            #[cfg(feature = "speed")]
            "no_sprite_limit" => {
                self.console.set_no_sprite_limit(value != 0);
            }
            #[cfg(feature = "autofire")]
            "turbo_rate" => {
                self.turbo_rate = TurboRate::from_index(usize::try_from(value).unwrap_or(0));
                if self.turbo_rate.is_off() {
                    for af in &mut self.autofire {
                        af.reset();
                    }
                }
            }
            "cd_speed" => {
                self.console.set_cd_fast_seek(value == 1);
            }
            "interlace_mode" => {
                self.double_field = value == 1;
            }
            _ => {}
        }
    }

    fn shows_setting(&self, setting: usize) -> bool {
        let Some(info) = SETTINGS.get(setting) else {
            return true;
        };
        match info.name {
            "cd_speed" | "disc-32x" | "ram-cartridge" | "cd_bram" => self.is_disc,
            "md_plus" => !self.is_disc,
            _ => true,
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        let res = self.console.load_state(state);
        if res.is_ok() {
            self.lpf_state = [0.0; 2];
            self.audio_processed = false;
            #[cfg(feature = "autofire")]
            for af in &mut self.autofire {
                af.reset();
            }
        }
        res
    }

    fn battery(&self) -> Option<&[u8]> {
        if self.shared_cd_bram {
            return None;
        }
        Some(self.console.save()).filter(|save| !save.is_empty())
    }

    fn load_battery(&mut self, kept: &[u8]) -> bool {
        if self.shared_cd_bram {
            return true;
        }
        self.console.load_save(kept)
    }

    fn card(&self, port: usize) -> Option<&[u8]> {
        if self.shared_cd_bram && port == 0 {
            Some(self.console.save()).filter(|save| !save.is_empty())
        } else {
            None
        }
    }
}

/// The core as a front end takes it: cartridges are read whole, and discs are opened.
pub static CORE: Core = Core { emulator: &EMULATOR, opens: Opens::Discs(load_disc) };

/// Turns the console on with a Mega CD's disc.
fn load_disc(disc: forge_disc::Disc, start: &Start) -> Result<Box<dyn Console>, String> {
    Ok(Box::new(Game::load_disc(disc, start)?))
}

/// What the desktop knows the app by: its id, its icon and its desktop entry (forge-app's
/// `desktop`). A front end can show the icon too.
pub const DESKTOP: forge_app::desktop::App = forge_app::desktop::App {
    id: "mdemu",
    icon: Some(include_bytes!("../../../packaging/linux/mdemu.png")),
    entry: Some(include_str!("../../../packaging/linux/mdemu.desktop")),
};

/// Does all that the desktop app does.
#[cfg(not(target_os = "android"))]
pub fn main() -> std::process::ExitCode {
    forge_app::desktop::set(DESKTOP);
    forge_app::standalone::main_with_discs(&EMULATOR, load_disc)
}

/// Where Android starts the app (forge-app's NativeActivity). A front end with several cores in
/// it has its own, and builds this one without the feature `activity`.
#[cfg(all(target_os = "android", feature = "activity"))]
#[allow(unsafe_code, reason = "the activity finds the app by this name")]
#[unsafe(no_mangle)]
fn android_main(app: forge_app::standalone::AndroidApp) {
    forge_app::standalone::android_main_with_discs(&EMULATOR, load_disc, app);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn default_values() -> Vec<i32> {
        SETTINGS.iter().map(|s| s.default).collect()
    }

    fn minimal_rom() -> Vec<u8> {
        let mut rom = vec![0; 0x400];
        rom[0x100..0x110].copy_from_slice(b"SEGA MEGA DRIVE ");
        rom
    }

    #[test]
    fn a_wide_picture_of_a_32x_has_nearly_the_shape_of_its_own() {
        let shape = |width, height| square(FrameSize { width, height });
        assert_eq!(shape(320, 224), 320.0 / 224.0);
        assert_eq!(shape(320, 448), 320.0 / 224.0);
        assert!((shape(1293, 224) / shape(320, 224) - 1.0).abs() < 0.02);
    }

    #[test]
    fn each_setting_has_expected_defaults_and_visibility() {
        let mut vals = default_values();
        for s in SETTINGS {
            match s.values {
                Values::Range(_, _, _, _) => assert_eq!(s.default, 100, "{}", s.name),
                _ => assert_eq!(s.default, 0, "{}", s.name),
            }
        }
        assert!(SETTINGS[setting_index("port_1").unwrap()].on_controls);
        assert!(SETTINGS[setting_index("port_2").unwrap()].on_controls);

        vals[setting_index("disc-32x").unwrap()] = 1;
        vals[setting_index("ram-cartridge").unwrap()] = 1;
        vals[setting_index("region").unwrap()] = 2;
        vals[setting_index("tmss").unwrap()] = 1;
        let cs = console_settings(&vals);
        assert!(cs.disc_32x);
        assert!(cs.ram_cartridge);
        assert!(cs.tmss);
        assert_eq!(cs.region, Some(Region::Japan));

        let cart = Game::load(&minimal_rom(), &Start::for_tests(&default_values())).unwrap();
        assert!(cart.shows_setting(setting_index("region").unwrap()));
        assert!(cart.shows_setting(setting_index("port_1").unwrap()));
        assert!(!cart.shows_setting(setting_index("disc-32x").unwrap()));
        assert!(!cart.shows_setting(setting_index("ram-cartridge").unwrap()));
        assert!(!cart.shows_setting(setting_index("cd_speed").unwrap()));
        assert!(!cart.shows_setting(setting_index("cd_bram").unwrap()));
    }

    #[test]
    fn defaults_keep_audio_and_video_postprocessing_zero_cost() {
        let mut cart = Game::load(&minimal_rom(), &Start::for_tests(&default_values())).unwrap();
        assert!(!cart.needs_audio_postprocess());
        assert!(!cart.video_filters_active());

        cart.run_frame([0; PLAYERS]);
        assert!(!cart.audio_processed);

        // Enabling Model 1 audio low-pass filter activates audio post-processing cleanly.
        cart.set(setting_index("audio_filter").unwrap(), 1);
        assert!(cart.needs_audio_postprocess());
        cart.run_frame([0; PLAYERS]);
        assert!(cart.audio_processed);
        assert_eq!(cart.sound().len(), cart.console.sound().len());

        // Disabling returns to zero-copy direct core output.
        cart.set(setting_index("audio_filter").unwrap(), 0);
        cart.run_frame([0; PLAYERS]);
        assert!(!cart.audio_processed);
    }

    #[test]
    fn each_button_is_its_own_on_the_controller() {
        let names = BUTTONS.map(|button| button.name);
        for (bit, name) in names.into_iter().enumerate() {
            let pad = pad(1 << bit);
            let held = [
                ("a", pad.a),
                ("b", pad.b),
                ("c", pad.c),
                ("x", pad.x),
                ("y", pad.y),
                ("z", pad.z),
                ("start", pad.start),
                ("mode", pad.mode),
                ("up", pad.up),
                ("down", pad.down),
                ("left", pad.left),
                ("right", pad.right),
            ];
            assert!(held.iter().all(|(other, held)| *held == (*other == name)), "{name}");
        }
    }
}
