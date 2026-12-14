# How it was made

mdemu combines a pure-Rust port of jgenesis's Sega Mega Drive, 32X, and Mega CD hardware with our
own clean-room replacements for the 32X boot ROMs and the Mega CD BIOS. This page summarizes how
the project was organized between human owner decisions and agent work, how it was built and
verified, and what caveats remain. For the full story of the Mega CD BIOS specifically, see
[How the Mega CD BIOS was made](mega-cd-bios.md).

## Owner decisions vs agent work

| Area | Owner (human) decisions | Agent work |
|---|---|---|
| Base & license | Selected [jgenesis](https://github.com/jsgroth/jgenesis) (`GPL-3.0-only`) as the hardware base, kept GPL code out of MPL-2.0 `forge`, and forbade copying any proprietary boot ROMs | Audited upstream files and licenses, wrote `ATTRIBUTION.md`, and ported the hardware crates to emuforge's workspace layout |
| Clean-room firmware policy | Required built-in replacements for the 32X boot ROMs and Mega CD BIOS with no Sega ROMs in git or required at runtime; authorized boundary-only firmware comparison behind a dev-only feature | Implemented the 32X boot code (`s32x/boot.rs`), the 68000 main/sub Mega CD BIOS (`mega_cd/boot/`), tracing tools (`mdemu-dev trace`), and boundary comparison (`mdemu-dev compare`) |
| Shared infrastructure | Decided what belongs in `forge` (`forge-app`, `forge-state`, `forge-disc`, `forge-libretro`, `forge-c`, `forge-wasm`, `forge-firmware`, extras) vs `mdemu` | Extracted shared disc, state, front-end, and extra crates into `forge` and wired `apps/mdemu*` to them |
| Performance & correctness | Required every optimization to be bit-identical against the previous build, with no per-game hacks | Built lazy catch-up, wait-loop skipping, span VDP rendering, and deferred audio mixing, verified via `mdemu-dev verify` and `reload` |
| Playtesting & release | Played selected titles in the standalone app, reviewed PRs, and cuts versioned releases | Built automated `mdemu-lab` sweeps, CI packaging, documentation, and unit/regression test suites |

## Build order and verification

1. **CPUs and Mega Drive hardware:** Ported `md-m68000`, `md-z80`, VDP, YM2612, PSG, SVP,
   cartridges/EEPROMs, and bus/timing from jgenesis. Verified 68000 and Z80 against
   SingleStepTests datasets and cross-checked Mega Drive frames against the base emulator.
2. **32X hardware and boot code:** Ported `md-sh2` (verified against jgenesis on randomized
   programs covering opcodes, caches, DMA, interrupts, and timers) and 32X VDP/PWM/registers, then
   wrote our own 68000/SH-2 boot code from public 32X cartridge documentation and observed game
   expectations (`crates/mdemu-core/src/s32x/boot.rs`).
3. **Mega CD hardware and BIOS:** Ported Mega CD hardware (second 68000, ASIC graphics, PCM,
   CD controller/drive, Word RAM, backup RAM), verified hardware behavior directly against the
   base without a BIOS, and built our own 68000 main-CPU and sub-CPU BIOS
   ([How it works](mega-cd-bios-internals.md), [How it was made](mega-cd-bios.md)). Where a
   developer owns a real console BIOS dump, `mdemu-dev compare --features firmware` validates
   individual BIOS call boundaries without disassembling or copying Sega's ROM.
4. **Optimization passes:** Added wait-loop skipping across all five processors plus SVP,
   deferred peripheral ticking, span-based VDP rendering, and per-frame audio mixing, checking
   memory, picture, sound, and savestate hashes frame-for-frame against prior builds
   ([Performance](performance.md)).
5. **App, front ends, and extras:** Built `apps/mdemu` on `forge-app`, dual-exported libretro and
   `forge-c` v0.2 in `apps/mdemu-libretro`, added `apps/mdemu-wasm`, and integrated default-built
   optional extras (`extras/md-plus`, NTSC/overscan/speed/autofire/audio mix).

## What this can and cannot show

- **Verified by tests:** Unit tests, SingleStepTests CPU comparisons, savestate round-trip and
  corruption tests, and frame-by-frame optimization equivalence checks confirm internal consistency
  and agreement with the ported base where tested.
- **Not yet verified:** Full human playthroughs across the library, systematic real-hardware
  audio listening comparisons, and peripheral hardware beyond 3-/6-button pads have not been
  completed. Automated lab runs only show whether titles start and respond to scripted inputs
  over a short window; live per-game status is tracked in the
  [compatibility database](https://emuforge.org/emulators/mdemu/compatibility/).
- **Clean-room caveat:** AI agents participated in writing the 32X boot code and Mega CD BIOS, so
  prior training exposure cannot be strictly ruled out in the legal clean-room sense; every rule
  and boundary observation is documented in [Attribution](../ATTRIBUTION.md) and
  [How the Mega CD BIOS was made](mega-cd-bios.md). See also emuforge's
  [firmware guide](https://github.com/emuforge/harness/blob/main/guides/firmware.md).
