//! The `trace` command: what the core's trace found, as lines of JSON. `tools/bios.py` reads them.

use std::ops::Range;

use mdemu_core::MegaDrive;
use mdemu_core::trace::{self, Cpu, Options, Read, Reader, Report, Times, Value};

use crate::{Play, picture};

/// How many of the most frequent reads of each processor are shown.
const REPEATS: usize = 25;

fn reader(by: Reader) -> &'static str {
    match by {
        Reader::Console => "console",
        Reader::Window => "window",
        Reader::Sub => "sub",
        Reader::Dma => "dma",
    }
}

fn cpu(cpu: Cpu) -> &'static str {
    match cpu {
        Cpu::Console => "console",
        Cpu::Sub => "sub",
    }
}

fn range(name: &str, text: Option<&str>) -> Result<Range<u32>, String> {
    let Some(text) = text else { return Ok(0..0) };
    let ends = text.split_once('-').and_then(|(a, b)| Some(a.parse().ok()?..b.parse().ok()?));
    ends.ok_or_else(|| format!("{name} {text}?"))
}

/// `WHO:PLACE:ADDRESS=WORD`.
fn value(text: &str) -> Option<Value> {
    let (read, word) = text.split_once('=')?;
    let [who, place, address] = read.split(':').collect::<Vec<_>>()[..] else { return None };
    let reader = [Reader::Console, Reader::Window, Reader::Sub];
    let reader = reader.into_iter().find(|&by| self::reader(by) == who)?;
    let hex = |text| u32::from_str_radix(text, 16).ok();
    let word = u16::from_str_radix(word, 16).ok()?;
    let value = Value { reader, place: hex(place)?, address: hex(address)?, word };
    value.address.is_multiple_of(2).then_some(value)
}

/// The addresses that `--only` names, from the first to the last one.
pub fn only<'a>(get: impl Fn(&str) -> Option<&'a str>) -> Result<Option<Only>, String> {
    let Some(text) = get("--only") else { return Ok(None) };
    let hex = |text| u32::from_str_radix(text, 16).ok();
    let ends = text.split_once('-').and_then(|(a, b)| Some(hex(a)?..=hex(b)?));
    ends.filter(|ends| !ends.is_empty()).map(Some).ok_or_else(|| format!("--only {text}?"))
}

/// Which addresses `--repeats` shows.
pub type Only = std::ops::RangeInclusive<u32>;

/// What is traced, from the command's arguments.
pub fn options<'a>(
    bios_reads: bool,
    get: impl Fn(&str) -> Option<&'a str>,
) -> Result<Options, String> {
    let values = get("--value").into_iter().flat_map(|all| all.split(','));
    let values = values.map(|text| value(text).ok_or_else(|| format!("--value {text}?")));
    Ok(Options {
        bios_reads,
        repeats: range("--repeats", get("--repeats"))?,
        calls: range("--calls", get("--calls"))?,
        values: values.collect::<Result<_, _>>()?,
    })
}

/// The frames whose pictures are wanted, and at the end how many frames are run.
pub fn frames(at: Option<&str>, frames: usize) -> Result<Vec<usize>, String> {
    let at = at.into_iter().flat_map(|all| all.split(',')).map(str::parse);
    let mut all = at.collect::<Result<Vec<usize>, _>>().map_err(|e| format!("--at: {e}"))?;
    if all.iter().any(|&frame| frame >= frames) {
        return Err("--at is after the last frame".into());
    }
    all.push(frames);
    Ok(all)
}

/// Runs a game, and prints what was found.
pub fn run(
    console: &mut MegaDrive,
    play: &Play,
    frames: &[usize],
    options: Options,
    only: Option<&Only>,
) {
    let (Some(&end), at) = (frames.last(), &frames[..frames.len().saturating_sub(1)]) else {
        return;
    };
    trace::start(options);
    for frame in 0..end {
        trace::set_frame(frame as u32);
        play.step(console, frame);
        if let Some(stopped) = console.stopped() {
            let by = if stopped.sub_cpu { "sub" } else { "console" };
            let exception = stopped.exception;
            println!("{{\"stopped\":{frame},\"cpu\":\"{by}\",\"exception\":{exception}}}");
            break;
        }
        if at.contains(&frame) {
            let (dots, _) = console.picture();
            let plain = dots.iter().all(|dot| *dot == dots[0]);
            let hash = picture(console);
            println!("{{\"picture\":{frame},\"hash\":\"{hash:016x}\",\"plain\":{plain}}}");
        }
    }
    for line in lines(&trace::finish(), only) {
        println!("{line}");
    }
}

fn read<By: Copy>(kind: &str, read: &Read<By>, by: fn(By) -> &'static str) -> String {
    let Read { place, address, times: Times { count, first, last }, .. } = read;
    let by = by(read.by);
    format!(
        "{{\"{kind}\":\"{by}\",\"place\":\"{place:06X}\",\"address\":\"{address:06X}\",\
         \"count\":{count},\"first\":{first},\"last\":{last}}}"
    )
}

fn lines(report: &Report, only: Option<&Only>) -> Vec<String> {
    let mut lines: Vec<String> =
        report.bios_reads.iter().map(|found| read("bios", found, reader)).collect();
    for by in [Cpu::Console, Cpu::Sub] {
        let wanted = |address| only.is_none_or(|only| only.contains(address));
        let of_this =
            report.repeats.iter().filter(|found| found.by == by && wanted(&found.address));
        let most = if only.is_some() { usize::MAX } else { REPEATS };
        lines.extend(of_this.take(most).map(|found| read("repeat", found, cpu)));
    }
    lines.extend(report.calls.iter().map(|call| {
        let hex = |all: [u32; 3]| all.map(|n| format!("\"{n:X}\"")).join(",");
        format!(
            "{{\"call\":\"{:X}\",\"cpu\":\"{}\",\"frame\":{},\"place\":\"{:06X}\",\"d\":[{}],\"a\":[{}]}}",
            call.to,
            cpu(call.cpu),
            call.frame,
            call.place,
            hex(call.d),
            hex(call.a)
        )
    }));
    lines.push(format!("{{\"used\":{:?}}}", report.used));
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_and_frames_are_read_and_wrong_ones_refused() {
        let expected = Value { reader: Reader::Sub, place: 0x4389C, address: 0x5E80, word: 0x0101 };
        assert_eq!(value("sub:4389C:5E80=0101"), Some(expected));
        for wrong in ["sub:4389C:5E81=1", "dma:1:0=1", "sub:1=1", "sub:1:2:4=1", "sub:1:2=10000"] {
            assert_eq!(value(wrong), None, "{wrong}");
        }
        assert_eq!(range("--calls", Some("5-9")), Ok(5..9));
        assert_eq!(range("--calls", None), Ok(0..0));
        assert!(range("--calls", Some("5")).is_err());
        assert_eq!(frames(Some("3,9"), 10), Ok(vec![3, 9, 10]));
        assert!(frames(Some("10"), 10).is_err());
        let only = |text| only(|name| (name == "--only").then_some(text));
        assert_eq!(only("A10003-A10005"), Ok(Some(0xA1_0003..=0xA1_0005)));
        assert!(only("5-4").is_err() && only("5").is_err());
    }

    #[test]
    fn what_was_found_is_json_with_places_in_hex() {
        let times = Times { count: 3, first: 1, last: 2 };
        let bios = Read { by: Reader::Window, place: 0xFF_225E, address: 0x10, times };
        let repeat = |by| Read { by, place: 0x6000, address: 0x5E80, times };
        let d = [0x22, 1, 0];
        let call =
            trace::Call { frame: 4, cpu: Cpu::Sub, place: 0x6000, to: 0x5F22, d, a: [0xA, 0, 0] };
        let report = Report {
            bios_reads: vec![bios],
            repeats: vec![repeat(Cpu::Sub); REPEATS + 1],
            calls: vec![call],
            used: vec![0, 7],
        };
        // With --only, all of these addresses are there, and no others
        let count = |only: &Only| super::lines(&report, Some(only)).len() - 3;
        assert_eq!([count(&(0x5E80..=0x5E80)), count(&(0x5E81..=0x5E90))], [REPEATS + 1, 0]);
        let lines = lines(&report, None);
        assert_eq!(lines.len(), 1 + REPEATS + 1 + 1);
        assert_eq!(
            lines[0],
            r#"{"bios":"window","place":"FF225E","address":"000010","count":3,"first":1,"last":2}"#
        );
        assert_eq!(
            lines[REPEATS + 1],
            r#"{"call":"5F22","cpu":"sub","frame":4,"place":"006000","d":["22","1","0"],"a":["A","0","0"]}"#
        );
        assert_eq!(lines.last().unwrap(), r#"{"used":[0, 7]}"#);
    }
}
