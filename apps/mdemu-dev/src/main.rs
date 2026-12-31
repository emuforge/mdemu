//! Runs the core without a window, for developers: to time it, and to compare two builds frame by
//! frame. forge's `tools/builds.py` uses it (`docs/development.md`). It only reads games.
#![forbid(unsafe_code)]

use std::io::{BufWriter, Write as _};
use std::path::Path;
use std::process::ExitCode;
use std::time::Instant;

use forge_app::files;
use mdemu_core::{MegaDrive, Pad, Region, Settings};
use mdemu_disc::Disc;

#[cfg(feature = "firmware")]
mod compare;
#[cfg(feature = "trace")]
mod trace;

const USAGE: &str = "\
usage: mdemu-dev COMMAND GAME [options]

  run      time for each frame, as JSON, with what is left in memory (a hash)
  verify   hashes of each frame's memory, picture, sound and state, 8 bytes each, to --out
  reload   loads states in the middle, after something else was run, and compares what follows
  shot     pictures after the frames --at (with commas), to --out-N.ppm
  trace    what a Mega CD game reads and calls, as lines of JSON, only with `--features trace`
  compare  only with `--features firmware` and --firmware: runs a Mega CD game with the BIOS of
           your own console, and at each call of the game's into it, runs the same call with ours
           from the same state, and says what differs where they meet the game (forge's
           forge-firmware). The frames are those of --plays and the others (default 2,400)
  sub-watch only with `--features firmware` and --firmware: watches sub CPU calls into `< $6000`
           strictly at the boundary (entry/exit registers, flags, hardware port I/O, game memory
           writes; no instructions inside `< $6000` logged and values matching BIOS reads hidden)

  --plays N       N frames: Start and A in turn for 2,400 frames, and then mostly to the right
  --random N      N frames: Start at first, and then buttons that look random, and are the same
                  each time
  --idle N        N frames without any buttons, for intros and demos
  --start A-B     holds only Start from frame A to before frame B, as for a game that is paused
  --press LIST    holds only these buttons from frame A to before frame B, as BUTTONS:A-B, with
                  commas. BUTTONS has names with +: up, down, left, right, a, b, c, x, y, z,
                  start, mode
  --skip N        `run` does not time the first N frames
  --region KIND   americas, japan or europe (default: what the game says)
  --32x           a disc gets a 32X, also when it does not say that it is for one
  --ram-cartridge a disc gets a 128 KB backup RAM cartridge in the cartridge slot
  --times N       `run` runs this often (default 1)
  --firmware F    with the `firmware` feature only: runs the BIOS from F, a dump of your own
                  console, in place of ours. F can be a folder: the dump for the disc's region is
                  taken from it. Never for `run`. Results never come from it (docs/development.md)

Only for `compare`:
  --detail N      prints the first N calls that differ, as they come
  --call ADDR     only those of this address, in hex
  --watch M:ADDR  8 bytes of the memory M (ram, vram, cram, vsram, vdp, shared, word, prg) at ADDR
  --follow N      frames that a call is followed, to see whether it changes the game (default 60)
  --writes N      writes to ports shown of each side, from the first that differs (default 6)

Only for `sub-watch`:
  --call ADDR     only calls entering this address in hex (e.g. 5F22 or 5F16)
  --cmd HEX       only calls whose D0 low byte matches this hex byte (e.g. 84 or 96)
  --detail N      maximum calls to print (default 20)

Only for `trace` (docs/development.md). It also has a line for the picture after each frame of --at:
  --bios-reads    what the game's own code reads as data where the BIOS is
  --repeats A-B   what each place reads most often, from frame A to before frame B
  --only A-B      only the addresses from A to B in hex, for --repeats. Then all of them are shown
  --calls A-B     the game's BIOS calls in these frames
  --value LIST    other values for one place at one address, as WHO:PLACE:ADDRESS=WORD in hex, with
                  commas. WHO is console, window (the console, in the sub CPU's BIOS) or sub

It ends with status 3 when the core refuses the game.
";

/// The ends of the names of cartridges' files.
const CARTRIDGES: &[&str] = &["md", "gen", "smd", "bin", "32x"];

/// The buttons of each frame, and how many frames there are.
struct Play {
    idle: bool,
    random: bool,
    start: std::ops::Range<usize>,
    presses: Vec<(std::ops::Range<usize>, Pad)>,
    frames: usize,
}

impl Play {
    fn pad(&self, frame: usize) -> Pad {
        let pressed = self.presses.iter().find(|(frames, _)| frames.contains(&frame));
        match frame {
            _ if self.start.contains(&frame) => Pad { start: true, ..Pad::default() },
            _ if pressed.is_some() => pressed.map(|(_, pad)| *pad).unwrap_or_default(),
            _ if self.idle => Pad::default(),
            _ if self.random => random(frame),
            _ => plays(frame),
        }
    }

    fn step(&self, console: &mut MegaDrive, frame: usize) {
        console.run_frame([self.pad(frame), Pad::default()]);
    }
}

/// The dump of `--firmware` for a console of this region: the file, or the one of a folder that
/// is known for that region. Says which it is.
#[cfg(feature = "firmware")]
fn firmware(path: &str, region: Region) -> Result<std::sync::Arc<[u8]>, String> {
    let read = |file: &Path| -> Result<Vec<u8>, String> {
        let dump =
            std::fs::read(file).map_err(|e| format!("--firmware {}: {e}", file.display()))?;
        if dump.len() == compare::SIZE {
            Ok(dump)
        } else {
            Err(format!(
                "--firmware {}: a BIOS has {} bytes, and this {}",
                file.display(),
                compare::SIZE,
                dump.len()
            ))
        }
    };
    let path = Path::new(path);
    if path.is_file() {
        let dump = read(path)?;
        match forge_firmware::identify(&dump, &compare::KNOWN) {
            Ok(name) => eprintln!("firmware: {name}"),
            Err(id) => eprintln!("firmware: SHA-1 {id} is no dump that this knows; going on"),
        }
        return Ok(dump.into());
    }
    let entries =
        std::fs::read_dir(path).map_err(|e| format!("--firmware {}: {e}", path.display()))?;
    for entry in entries.flatten() {
        let file = entry.path();
        let fits =
            std::fs::metadata(&file).is_ok_and(|m| m.is_file() && m.len() == compare::SIZE as u64);
        let Some(dump) = fits.then(|| read(&file).ok()).flatten() else { continue };
        if let Ok(name) = forge_firmware::identify(&dump, &compare::KNOWN)
            && compare::region_of(name) == Some(region)
        {
            eprintln!("firmware: {name}");
            return Ok(dump.into());
        }
    }
    Err(format!("--firmware {}: no known dump for {region:?} is there", path.display()))
}

/// `BUTTONS:A-B`.
fn press(text: &str) -> Option<(std::ops::Range<usize>, Pad)> {
    let (buttons, frames) = text.split_once(':')?;
    let (from, to) = frames.split_once('-')?;
    let mut pad = Pad::default();
    for button in buttons.split('+') {
        *match button {
            "up" => &mut pad.up,
            "down" => &mut pad.down,
            "left" => &mut pad.left,
            "right" => &mut pad.right,
            "a" => &mut pad.a,
            "b" => &mut pad.b,
            "c" => &mut pad.c,
            "x" => &mut pad.x,
            "y" => &mut pad.y,
            "z" => &mut pad.z,
            "start" => &mut pad.start,
            "mode" => &mut pad.mode,
            _ => return None,
        } = true;
    }
    let frames = from.parse().ok()?..to.parse().ok()?;
    (!frames.is_empty()).then_some((frames, pad))
}

/// What goes through many menus, and then through many games.
fn plays(frame: usize) -> Pad {
    let at = frame % 240;
    if frame < 2400 {
        return Pad { start: at < 8, a: (120..128).contains(&at), ..Pad::default() };
    }
    Pad {
        right: at < 170,
        down: (180..200).contains(&at),
        left: at > 215,
        a: frame % 37 < 4,
        b: frame % 53 < 12,
        c: frame % 71 < 12,
        ..Pad::default()
    }
}

/// Start at first, and then buttons that are held for 8 frames.
fn random(frame: usize) -> Pad {
    if frame < 900 {
        return Pad { start: frame % 60 < 4, ..Pad::default() };
    }
    let h = hash(7, &((frame / 8) as u64).to_le_bytes());
    let bit = |n: u32| h >> n & 1 != 0 && h >> (n + 8) & 1 != 0;
    let [up, down, left, right, a, b, c] = [20, 21, 22, 23, 24, 25, 26].map(bit);
    Pad { up, down, left, right, a, b, c, ..Pad::default() }
}

/// A quick hash. It only tells whether something is the same.
fn hash(mut h: u64, data: &[u8]) -> u64 {
    let (words, rest) = data.as_chunks::<8>();
    for word in words {
        h = (h ^ u64::from_le_bytes(*word)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
    }
    rest.iter().fold(h, |h, &byte| (h ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3))
}

/// The memory of all the 68000s and SH-2s that there are.
fn memory(console: &MegaDrive) -> u64 {
    let parts = [Some(console.ram()), console.prg_ram(), console.sdram()];
    parts.into_iter().flatten().fold(1, |h, words| {
        hash(h, &words.iter().flat_map(|word| word.to_le_bytes()).collect::<Vec<u8>>())
    })
}

fn picture(console: &MegaDrive) -> u64 {
    let (picture, size) = console.picture();
    let h = hash(1, &[size.width.to_le_bytes(), size.height.to_le_bytes()].concat());
    hash(h, &picture.iter().flat_map(|c| [c.r, c.g, c.b, c.a]).collect::<Vec<u8>>())
}

fn sound(console: &MegaDrive) -> u64 {
    hash(1, &console.sound().iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>())
}

/// Seconds that this thread ran for, without the time when others had the CPU. Where the system
/// does not say that, it is the time that passed.
fn cpu(start: Instant) -> f64 {
    let ran = std::fs::read_to_string("/proc/thread-self/schedstat").ok();
    let ran = ran.and_then(|text| text.split(' ').next()?.parse::<f64>().ok());
    ran.map_or_else(|| start.elapsed().as_secs_f64(), |ns| ns / 1e9)
}

type New<'a> = dyn Fn() -> Result<MegaDrive, String> + 'a;

/// Goes back to a state in a console that has since run something else, and compares it with one
/// that never did. Says how many frames were compared.
fn reload(play: &Play, new: &New<'_>) -> Result<usize, String> {
    let (mut old, mut other) = (new()?, new()?);
    let (mut frame, mut checked) = (0, 0);
    while frame < play.frames {
        play.step(&mut old, frame);
        frame += 1;
        if frame % 500 != 400 {
            continue;
        }
        let state = old.save_state();
        (frame..frame + 45).for_each(|f| play.step(&mut other, f + 123));
        other.load_state(&state)?;
        for f in frame..(frame + 60).min(play.frames) {
            play.step(&mut old, f);
            play.step(&mut other, f);
            let all =
                |c: &mut MegaDrive| [memory(c), picture(c), sound(c), hash(1, &c.save_state())];
            if all(&mut old) != all(&mut other) {
                return Err(format!("frame {f} differs, after the state of frame {frame}"));
            }
            checked += 1;
        }
        frame = (frame + 60).min(play.frames);
    }
    Ok(checked)
}

fn run(args: &[String]) -> Result<(), String> {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help" | "help")) {
        print!("{USAGE}");
        return Ok(());
    }
    let get = |name: &str| {
        let at = args.iter().position(|arg| arg == name)?;
        args.get(at + 1).map(String::as_str)
    };
    let number = |name: &str, otherwise: usize| {
        get(name).map_or(Ok(otherwise), |n| n.parse().map_err(|_| format!("{name} {n}?")))
    };
    let [command, game, ..] = args else { return Err(USAGE.into()) };
    let path = Path::new(game);
    let region = match get("--region") {
        None => None,
        Some("americas") => Some(Region::Americas),
        Some("japan") => Some(Region::Japan),
        Some("europe") => Some(Region::Europe),
        Some(other) => return Err(format!("--region {other}?")),
    };
    let disc_32x = args.iter().any(|arg| arg == "--32x");
    let ram_cartridge = args.iter().any(|arg| arg == "--ram-cartridge");
    let settings = Settings { region, disc_32x, ram_cartridge, ..Settings::default() };
    let start = match get("--start") {
        None => 0..0,
        Some(text) => {
            let ends =
                text.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)));
            let (from, to) = ends.ok_or_else(|| format!("--start {text}?"))?;
            from..to
        }
    };
    let random = number("--random", 0)?;
    let idle = number("--idle", 0)?;
    let frames = match (idle, random) {
        (0, 0) => number("--plays", 0)?,
        (0, frames) | (frames, _) => frames,
    };
    let presses = get("--press").into_iter().flat_map(|all| all.split(','));
    let presses = presses.map(|text| press(text).ok_or_else(|| format!("--press {text}?")));
    let presses = presses.collect::<Result<_, _>>()?;
    let play = Play { idle: idle > 0, random: random > 0, start, presses, frames };
    let out = || get("--out").ok_or("--out is needed");
    let end = path.extension().unwrap_or_default();
    let disc = ["cue", "chd"].iter().any(|kind| end.eq_ignore_ascii_case(kind))
        || forge_disc::Disc::is_in_zip(path);
    let cartridge = if disc { Vec::new() } else { files::read_game(path, CARTRIDGES)? };
    let load = || {
        let console = if disc {
            let disc = Disc(forge_disc::Disc::open(path)?);
            MegaDrive::load_disc(Box::new(disc), None, &settings)
        } else {
            MegaDrive::load(&cartridge, None, &settings)
        };
        console.map_err(|e| format!("refused: {e}"))
    };
    if cfg!(feature = "trace") && command == "run" {
        return Err("this build has the `trace` feature, so its times mean nothing".into());
    }
    if cfg!(feature = "firmware") && command == "run" {
        return Err("this build has the `firmware` feature, so its times mean nothing".into());
    }
    #[cfg(not(feature = "firmware"))]
    if get("--firmware").is_some() || command == "compare" {
        return Err("--firmware and compare need a build with --features firmware".into());
    }
    #[cfg(feature = "firmware")]
    let dump = match get("--firmware") {
        Some(_) if !disc => return Err("--firmware is for the Mega CD's BIOS: a disc".into()),
        Some(file) => Some(firmware(file, load()?.region())?),
        None if command == "compare" => return Err("compare needs --firmware".into()),
        None => None,
    };
    let new = || {
        #[allow(unused_mut)]
        let mut console = load()?;
        #[cfg(feature = "firmware")]
        if let Some(dump) = &dump {
            console.set_firmware(Some(dump.clone()));
            console.power_on_again();
        }
        Ok::<_, String>(console)
    };
    match command.as_str() {
        "run" => {
            let skip = number("--skip", 0)?.min(frames);
            for _ in 0..number("--times", 1)? {
                let mut console = new()?;
                (0..skip).for_each(|frame| play.step(&mut console, frame));
                let start = Instant::now();
                let before = cpu(start);
                (skip..frames).for_each(|frame| play.step(&mut console, frame));
                let timed = frames - skip;
                let us = (cpu(start) - before) * 1e6 / timed.max(1) as f64;
                let ram = memory(&console);
                println!("{{\"frames\":{timed},\"us\":{us:.2},\"ram\":\"{ram:016x}\"}}");
            }
        }
        "verify" => {
            let file = std::fs::File::create(out()?).map_err(|e| e.to_string())?;
            let (mut file, mut console) = (BufWriter::new(file), new()?);
            for frame in 0..frames {
                play.step(&mut console, frame);
                let state = hash(1, &console.save_state());
                for h in [memory(&console), picture(&console), sound(&console), state] {
                    file.write_all(&h.to_le_bytes()).map_err(|e| e.to_string())?;
                }
            }
            file.flush().map_err(|e| e.to_string())?;
            println!("{frames} frames");
        }
        "reload" => println!("{} frames after loading were the same", reload(&play, &new)?),
        "shot" => {
            let at = get("--at").unwrap_or("0").split(',').map(str::parse);
            let at = at.collect::<Result<Vec<usize>, _>>().map_err(|e| format!("--at: {e}"))?;
            let mut console = new()?;
            for frame in 0..=at.iter().copied().max().unwrap_or(0) {
                play.step(&mut console, frame);
                if at.contains(&frame) {
                    let (dots, size) = console.picture();
                    let mut data = format!("P6 {} {} 255\n", size.width, size.height).into_bytes();
                    data.extend(dots.iter().flat_map(|c| [c.r, c.g, c.b]));
                    std::fs::write(format!("{}-{frame:06}.ppm", out()?), data)
                        .map_err(|e| e.to_string())?;
                }
            }
        }
        #[cfg(feature = "firmware")]
        "compare" => {
            let Some(dump) = dump.clone() else { return Err("compare needs --firmware".into()) };
            let hex = |name: &str, text: &str| {
                u32::from_str_radix(text.trim_start_matches('$'), 16)
                    .map_err(|_| format!("{name} {text}?"))
            };
            let watch = match get("--watch") {
                None => None,
                Some(text) => {
                    let (memory, at) =
                        text.split_once(':').ok_or_else(|| format!("--watch {text}?"))?;
                    Some((memory.to_string(), hex("--watch", at)?))
                }
            };
            let options = forge_firmware::Options {
                frames: if frames == 0 { 2400 } else { frames },
                detail: number("--detail", 0)?,
                only: get("--call").map(|text| hex("--call", text)).transpose()?,
                watch,
                follow: number("--follow", 60)? as u64,
                writes: number("--writes", 6)?,
                digits: 6,
                ..forge_firmware::Options::default()
            };
            let mut ours = load()?;
            for _ in 0..300 {
                ours.run_frame([Pad::default(); 2]);
                if compare::has_jumps(&ours) {
                    break;
                }
            }
            let mut machine = compare::MegaCd::new(load()?, dump, &ours)?;
            let input = |frame: usize| compare::encode(play.pad(frame - 1));
            print!("{}", forge_firmware::compare(&mut machine, &input, &options).text());
        }
        #[cfg(feature = "firmware")]
        "sub-watch" => {
            let Some(dump) = dump.clone() else { return Err("sub-watch needs --firmware".into()) };
            let hex = |name: &str, text: &str| {
                u32::from_str_radix(text.trim_start_matches('$'), 16)
                    .map_err(|_| format!("{name} {text}?"))
            };
            let entry = get("--call").map(|text| hex("--call", text)).transpose()?;
            let cmd = get("--cmd")
                .map(|text| {
                    u8::from_str_radix(text.trim_start_matches('$'), 16)
                        .map_err(|_| format!("--cmd {text}?"))
                })
                .transpose()?;
            let limit = number("--detail", 20)?;
            let run_frames = if frames == 0 { 2400 } else { frames };
            let mut console = load()?;
            console.set_firmware(Some(dump));
            console.power_on_again();
            console.start_sub_watch(mdemu_core::firmware::SubWatchFilter { entry, cmd, limit });
            for frame in 0..run_frames {
                console.set_sub_watch_frame(frame as u32);
                play.step(&mut console, frame);
            }
            for log in console.take_sub_watch() {
                let bulk = log.sub_reads >= 64;
                let hides_byte = |b: u8| bulk || log.hidden.contains(&b);
                let fmt_u32 = |v: u32| -> String {
                    if bulk {
                        return "rom".into();
                    }
                    let mut out = String::with_capacity(8);
                    for b in v.to_be_bytes() {
                        if hides_byte(b) {
                            out.push_str("..");
                        } else {
                            use std::fmt::Write as _;
                            let _ = write!(out, "{b:02X}");
                        }
                    }
                    out
                };
                let fmt_ops = |ops: &[(u32, u16, bool)], mask: bool| -> String {
                    ops.iter()
                        .map(|&(addr, val, word)| {
                            let v = if !mask {
                                if word {
                                    format!("{val:04X}")
                                } else {
                                    format!("{:02X}", val as u8)
                                }
                            } else if bulk {
                                "rom".into()
                            } else if word {
                                let [hi, lo] = val.to_be_bytes();
                                let a =
                                    if hides_byte(hi) { "..".into() } else { format!("{hi:02X}") };
                                let b =
                                    if hides_byte(lo) { "..".into() } else { format!("{lo:02X}") };
                                format!("{a}{b}")
                            } else if hides_byte(val as u8) {
                                "..".into()
                            } else {
                                format!("{:02X}", val as u8)
                            };
                            format!("{addr:06X}={v}")
                        })
                        .collect::<Vec<_>>()
                        .join(" ")
                };
                println!(
                    "sub ${:04X} D0={:08X} frame {} from {:06X} cycles {} returned={} sub_reads={}",
                    log.entry,
                    log.in_d[0],
                    log.frame,
                    log.from,
                    log.cycles,
                    log.returned,
                    log.sub_reads
                );
                println!(
                    "  in:  D1={:08X} D2={:08X} A0={:08X} A1={:08X} SR={:04X}",
                    log.in_d[1], log.in_d[2], log.in_a[0], log.in_a[1], log.in_sr
                );
                if !log.in_a0.is_empty() {
                    let s: Vec<_> = log.in_a0.iter().map(|b| format!("{b:02X}")).collect();
                    println!("  (A0): {}", s.join(" "));
                }
                if !log.in_a1.is_empty() {
                    let s: Vec<_> = log.in_a1.iter().map(|b| format!("{b:02X}")).collect();
                    println!("  (A1): {}", s.join(" "));
                }
                let mut changed = Vec::new();
                for i in 0..8 {
                    if log.out_d[i] != log.in_d[i] {
                        changed.push(format!("D{i}={}", fmt_u32(log.out_d[i])));
                    }
                }
                for i in 0..7 {
                    if log.out_a[i] != log.in_a[i] {
                        changed.push(format!("A{i}={}", fmt_u32(log.out_a[i])));
                    }
                }
                if log.out_sr != log.in_sr {
                    changed.push(format!("SR={:04X} (in {:04X})", log.out_sr, log.in_sr));
                }
                println!(
                    "  out: {}",
                    if changed.is_empty() { "unchanged".into() } else { changed.join(" ") }
                );
                if !log.port_reads.is_empty() {
                    println!(
                        "  io_r ({}): {}",
                        log.port_reads.len(),
                        fmt_ops(&log.port_reads, false)
                    );
                }
                if !log.port_writes.is_empty() {
                    println!(
                        "  io_w ({}): {}",
                        log.port_writes.len(),
                        fmt_ops(&log.port_writes, true)
                    );
                }
                if !log.game_writes.is_empty() {
                    println!(
                        "  mem_w ({}): {}",
                        log.game_writes.len(),
                        fmt_ops(&log.game_writes, true)
                    );
                }
            }
        }
        #[cfg(feature = "trace")]
        "trace" => {
            let has = |name: &str| args.iter().any(|arg| arg == name);
            let frames = trace::frames(get("--at"), frames)?;
            let options = trace::options(has("--bios-reads"), get)?;
            trace::run(&mut new()?, &play, &frames, options, trace::only(get)?.as_ref());
        }
        #[cfg(not(feature = "trace"))]
        "trace" => return Err("`trace` needs a build with --features trace".into()),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("mdemu-dev: {e}");
            if e.starts_with("refused: ") { ExitCode::from(3) } else { ExitCode::FAILURE }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn random_buttons_are_the_same_each_time_and_not_always_the_same() {
        let text = |frame| format!("{:?}", random(frame));
        assert_eq!(text(1234), text(1234));
        assert!((1000..1400).any(|frame| text(frame) != text(1000)));
        assert!((900..5000).all(|frame| !random(frame).start));
    }

    #[test]
    fn only_the_buttons_that_are_named_are_pressed() {
        let (frames, pad) = press("a+start:10-12").unwrap();
        assert_eq!(frames, 10..12);
        assert!(pad.a && pad.start && !pad.b && !pad.up);
        for wrong in ["a", "a:5", "a:5-5", "a:6-5", "q:1-2", ":1-2", "a+:1-2"] {
            assert!(press(wrong).is_none(), "{wrong}");
        }
    }

    #[test]
    fn a_game_goes_on_the_same_after_its_state_is_loaded() {
        // Its first instructions count in its memory: addq.l #1,$FF0000 and a jump back
        let mut game = vec![0; 0x400];
        game[0..8].copy_from_slice(&[0, 0xFF, 0x80, 0, 0, 0, 2, 0]);
        game[0x100..0x104].copy_from_slice(b"SEGA");
        game[0x200..0x208].copy_from_slice(&[0x52, 0xB9, 0, 0xFF, 0, 0, 0x60, 0xF8]);
        let new = || MegaDrive::load(&game, None, &Settings::default()).map_err(|e| e.to_string());
        let play = Play { idle: false, random: true, start: 0..0, presses: vec![], frames: 500 };
        assert_eq!(reload(&play, &new), Ok(60));
        let (mut console, before) = (new().unwrap(), memory(&new().unwrap()));
        play.step(&mut console, 0);
        assert_ne!(memory(&console), before);
    }
}
