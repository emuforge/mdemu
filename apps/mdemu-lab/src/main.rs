//! The mdemu compatibility lab: forge's lab of stepped consoles, with what it needs to know of the
//! Mega Drive. See `README.md`.
#![forbid(unsafe_code)]

use std::path::Path;
use std::process::ExitCode;

use forge_app::files;
use forge_sweep::{Buttons, Lab, Machine, NotStarted, Picture};
use mdemu_core::{MegaDrive, Pad, Settings, Stopped};
use mdemu_disc::{Disc, disc_data};

/// The ends of the names of cartridges' files.
const CARTRIDGES: &[&str] = &["md", "gen", "smd", "bin", "32x"];

static LAB: Lab = Lab {
    emulator: "mdemu",
    system: "megadrive",
    commit: env!("LAB_COMMIT"),
    games: include_str!("../games.tsv"),
    kinds: &["md", "gen", "smd", "bin", "32x", "cue", "chd"],
    identify,
    start,
};

/// Whether the file is a disc, or a ZIP with one.
fn is_disc(path: &Path) -> bool {
    let end = path.extension().unwrap_or_default();
    ["cue", "chd"].iter().any(|kind| end.eq_ignore_ascii_case(kind))
        || forge_disc::Disc::is_in_zip(path)
}

fn identify(path: &Path) -> Result<String, String> {
    let data = if is_disc(path) {
        // Its tracks and its first sectors are enough, and a ZIP is not read through for them
        disc_data(&mut Disc(forge_disc::Disc::open_start(path)?))
    } else {
        mdemu_core::cartridge_data(&files::read_game(path, CARTRIDGES)?)
    };
    Ok(files::game_id(&data))
}

fn start(path: &Path) -> Result<Box<dyn Machine>, NotStarted> {
    let settings = Settings::default();
    let console = if is_disc(path) {
        // This reads all of it, and finds damage
        let disc = forge_disc::Disc::open(path).map_err(|_| NotStarted::File)?;
        MegaDrive::load_disc(Box::new(Disc(disc)), None, &settings)
    } else {
        let game = files::read_game(path, CARTRIDGES).map_err(|_| NotStarted::File)?;
        MegaDrive::load(&game, None, &settings)
    };
    Ok(Box::new(Console(console.map_err(|e| NotStarted::Game(e.to_string()))?)))
}

struct Console(MegaDrive);

/// Why a game cannot go on. A published cause has no numbers of their own, so the exception's is
/// a part of a word.
fn cause(stopped: Stopped) -> String {
    let processor = if stopped.sub_cpu { "Mega CD" } else { "console" };
    format!("the {processor}'s processor stopped: exception{}", stopped.exception)
}

impl Machine for Console {
    fn rate(&self) -> f64 {
        let (frames, seconds) = self.0.frame_rate();
        frames as f64 / seconds as f64
    }

    fn run_frame(&mut self, held: Buttons) -> Result<(), String> {
        let Buttons { start, yes, no, right, left, up, down } = held;
        // Some games go on with A, and others with C
        let pad = Pad { start, a: yes, c: yes, b: no, right, left, up, down, ..Pad::default() };
        self.0.run_frame([pad, Pad::default()]);
        self.0.stopped().map_or(Ok(()), |stopped| Err(cause(stopped)))
    }

    fn picture(&self) -> Picture {
        let (picture, size) = self.0.picture();
        Picture {
            width: size.width as usize,
            height: size.height as usize,
            rgb: picture.iter().flat_map(|color| [color.r, color.g, color.b]).collect(),
        }
    }

    fn save_state(&mut self) -> Vec<u8> {
        self.0.save_state()
    }

    fn load_state(&mut self, state: &[u8]) -> Result<(), String> {
        self.0.load_state(state)
    }
}

fn main() -> ExitCode {
    forge_sweep::main(&LAB)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_of_games_is_as_it_should_be() {
        forge_sweep::games::check(LAB.games).unwrap();
    }

    #[test]
    fn a_cartridge_is_known_by_its_data_and_runs_until_its_picture_is_there() {
        let folder = std::env::temp_dir().join(format!("mdemu-lab-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("made.md");
        // Its first instruction is a loop at $200
        let mut game = vec![0; 0x400];
        game[4..8].copy_from_slice(&0x200_u32.to_be_bytes());
        game[0x100..0x104].copy_from_slice(b"SEGA");
        game[0x200..0x202].copy_from_slice(&[0x60, 0xFE]);
        std::fs::write(&path, &game).unwrap();
        assert_eq!(identify(&path), Ok(files::game_id(&mdemu_core::cartridge_data(&game))));
        let mut console = start(&path).unwrap();
        console.run_frame(Buttons { start: true, ..Buttons::default() }).unwrap();
        let picture = console.picture();
        assert_eq!(picture.rgb.len(), picture.width * picture.height * 3);
        let state = console.save_state();
        console.run_frame(Buttons::default()).unwrap();
        assert!(console.save_state() != state);
        console.load_state(&state).unwrap();
        assert!(console.save_state() == state);
        assert!((59.0..61.0).contains(&console.rate()) || (49.0..51.0).contains(&console.rate()));
        assert!(start(&folder.join("none.md")).is_err());
        let _ = std::fs::remove_dir_all(folder);
    }

    #[test]
    fn why_a_game_stopped_names_its_processor_and_the_exception() {
        let why = |sub_cpu| cause(Stopped { sub_cpu, exception: 4 });
        assert_eq!(why(false), "the console's processor stopped: exception4");
        assert_eq!(why(true), "the Mega CD's processor stopped: exception4");
    }
}
