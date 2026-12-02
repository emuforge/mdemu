//! mdemu's standalone mode. The app is forge's: this says what the Mega Drive is, and joins its
//! core to it, with forge's reader of discs for the Mega CD.
#![forbid(unsafe_code)]

use std::process::ExitCode;

use forge_app::screen::Screen;
use forge_app::standalone::{self, Button, Console, Emulator, PLAYERS, Setting, Values};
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

const REGION: usize = 0;
const CONTROLLERS: usize = 1;
const DISC_32X: usize = 2;

static SETTINGS: [Setting; 3] = [
    Setting {
        name: "region",
        label: "Region",
        values: Values::Choice(&["Auto", "Americas", "Japan", "Europe"]),
        default: 0,
        // It is which console it is.
        at_reset: true,
        on_controls: false,
        excludes: "",
    },
    Setting {
        name: "controllers",
        label: "Buttons",
        // A few games cannot read a controller with six.
        values: Values::Choice(&["Six", "Three"]),
        default: 0,
        at_reset: false,
        on_controls: false,
        excludes: "",
    },
    Setting {
        name: "disc-32x",
        label: "32X with discs",
        // A few discs that need one do not say it, and others ask what to play when there is one.
        values: Values::Choice(&["Auto", "Always"]),
        default: 0,
        // It is what the console has.
        at_reset: true,
        on_controls: false,
        excludes: "",
    },
];

static MDEMU: Emulator = Emulator {
    name: "mdemu",
    version: env!("CARGO_PKG_VERSION"),
    commit: option_env!("EMUFORGE_BUILD_COMMIT"),
    files: &["md", "gen", "smd", "bin", "32x"],
    buttons: &BUTTONS,
    settings: &SETTINGS,
    help: "\
Keys: arrows or W A S D, C (A), Z (B), X (C), 1 (X), V (Y), 2 (Z), Enter (start),
      Backspace (mode)
Gamepad: D-pad or left stick, left button (A), bottom (B), right (C), top (Y),
      shoulders (X and Z), start, select (mode)",
    load: |game, settings| Ok(Box::new(Game::load(game, settings)?)),
};

/// A picture's shape with square dots.
fn square(size: FrameSize) -> f64 {
    // A picture of two fields has twice the lines in the same height.
    let height = if size.height > 240 { size.height / 2 } else { size.height };
    // With a 32X and narrow dots from the console, each of the 32X's dots is four wide.
    let width = f64::from(size.width) / if size.width > 320 { 4.0 } else { 1.0 };
    width / f64::from(height)
}

fn controllers(value: i32) -> [ControllerKind; 2] {
    [if value == 1 { ControllerKind::ThreeButtons } else { ControllerKind::SixButtons }; 2]
}

fn pad(held: u16) -> Pad {
    let [a, b, c, x, y, z, start, mode, up, down, left, right] =
        std::array::from_fn(|bit| held & 1 << bit != 0);
    Pad { up, down, left, right, a, b, c, x, y, z, start, mode }
}

fn console_settings(settings: &[i32]) -> Settings {
    Settings {
        region: match settings[REGION] {
            1 => Some(Region::Americas),
            2 => Some(Region::Japan),
            3 => Some(Region::Europe),
            _ => None,
        },
        disc_32x: settings[DISC_32X] == 1,
        controllers: controllers(settings[CONTROLLERS]),
        ..Settings::default()
    }
}

struct Game {
    console: MegaDrive,
    /// What its id is made from: a cartridge's data, without what a copier added, or what
    /// [`disc_data`] gives.
    data: Vec<u8>,
}

impl Game {
    fn load(game: &[u8], settings: &[i32]) -> Result<Self, String> {
        let console = MegaDrive::load(game, None, &console_settings(settings));
        let console = console.map_err(|e| e.to_string())?;
        Ok(Self { console, data: mdemu_core::cartridge_data(game) })
    }

    fn load_disc(disc: forge_disc::Disc, settings: &[i32]) -> Result<Self, String> {
        let mut disc = Box::new(Disc(disc));
        let data = disc_data(&mut *disc);
        let console = MegaDrive::load_disc(disc, None, &console_settings(settings));
        Ok(Self { console: console.map_err(|e| e.to_string())?, data })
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

    fn run_frame(&mut self, held: [u16; PLAYERS]) {
        self.console.run_frame([pad(held[0]), pad(held[1])]);
    }

    fn present(&mut self, screen: &mut Screen<'_>) -> Result<(), String> {
        let (picture, size) = self.console.picture();
        // Each dot is written once, where the screen wants it.
        let into = screen.pixels(size.width, size.height);
        for (out, color) in into.as_chunks_mut().0.iter_mut().zip(picture) {
            *out = [color.r, color.g, color.b, 0xFF];
        }
        Ok(())
    }

    fn square(&self) -> f64 {
        square(self.console.picture().1)
    }

    fn sound(&self) -> &[i16] {
        self.console.sound()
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
        if setting == CONTROLLERS {
            self.console.set_controllers(controllers(value));
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.console.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.console.load_state(state)
    }

    fn battery(&self) -> Option<&[u8]> {
        Some(self.console.save()).filter(|save| !save.is_empty())
    }

    fn load_battery(&mut self, kept: &[u8]) -> bool {
        self.console.load_save(kept)
    }
}

fn main() -> ExitCode {
    standalone::main_with_discs(&MDEMU, |disc, settings| {
        Ok(Box::new(Game::load_disc(disc, settings)?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wide_picture_of_a_32x_has_nearly_the_shape_of_its_own() {
        let shape = |width, height| square(FrameSize { width, height });
        assert_eq!(shape(320, 224), 320.0 / 224.0);
        assert_eq!(shape(320, 448), 320.0 / 224.0);
        assert!((shape(1293, 224) / shape(320, 224) - 1.0).abs() < 0.02);
    }

    #[test]
    fn each_setting_is_where_it_is_used() {
        let names = SETTINGS.each_ref().map(|setting| setting.name);
        assert_eq!(
            [names[REGION], names[CONTROLLERS], names[DISC_32X]],
            ["region", "controllers", "disc-32x"]
        );
        assert!(SETTINGS.iter().all(|setting| setting.default == 0));
        assert!(!console_settings(&[0, 0, 0]).disc_32x && console_settings(&[0, 0, 1]).disc_32x);
        assert_eq!(console_settings(&[2, 0, 1]).region, Some(Region::Japan));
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
