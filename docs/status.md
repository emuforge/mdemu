# Status

What mdemu implements today, what remains against the emuforge commandments, and where the known
gaps and guesses are. See [ROADMAP.md](../ROADMAP.md) for upcoming milestones. Live per-game test
results are published in the
[compatibility database](https://emuforge.org/emulators/mdemu/compatibility/), never in these
pages.

**mdemu is early software.** Mega Drive, 32X, Mega CD, and Mega CD + 32X hardware are implemented
with built-in 32X boot code and a built-in Mega CD BIOS, while BIOS coverage, multi-disc support,
and full playthrough verification remain in progress.

## The console

| Subsystem | Status |
|---|---|
| Main CPU (68000, `crates/md-m68000`) | Ported from jgenesis and checked against SingleStepTests (`RESET` privilege check enforced). Open edge cases shared with base: `LINK A7`, `STOP`, `CHK`, and address error frame details. |
| Sound CPU (Z80, `crates/md-z80`) | Ported from jgenesis and checked against SingleStepTests (follows test suite on undocumented `BIT`/`NEG`/`RETN`/`IM` opcodes). Undocumented flag bits 3/5, block I/O flags, and interrupt mode 2 (handled as mode 1) remain open. |
| Mega Drive VDP, YM2612 / YM3438, PSG | Implemented in `crates/mdemu-core` with H32/H40, shadow/highlight, interlace, DMA, selectable YM2612 DAC ladder / YM3438 behavior, and per-frame mixing at the YM2612 native rate (~53,267 Hz NTSC). |
| Cartridges and SVP | Raw and copier formats, header-based region detection, bank switching, SRAM, EEPROMs, single-file lock-on images, and the SVP coprocessor (`crates/mdemu-core/src/cartridge.rs`, `svp.rs`). |
| Controllers | Two ports supporting 3-button and 6-button pads. Multitap, J-Cart, mouse, light guns, and XE-1AP are not implemented in the core yet. |
| 32X hardware (`crates/md-sh2`, `s32x/`) | Dual SH-2 CPUs, 256 KiB SDRAM, 32X VDP, PWM audio, FIFO/communication registers, and our built-in 32X boot code (`s32x/boot.rs`). |
| Mega CD hardware (`mega_cd/`) | Sub 68000 CPU, PRG RAM, 1M/2M Word RAM, ASIC graphics coprocessor, RF5C164 PCM, CD-DA, CD controller/drive, 8 KiB internal backup RAM, and optional 128 KiB backup RAM cartridge. |
| Built-in Mega CD BIOS (`mega_cd/boot/`) | Our own main-CPU and sub-CPU 68000 replacement covering boot, VDP/palette/input helpers, Nemesis/Enigma decompression, CD-ROM reading, CD-DA playback, and backup RAM management ([How it works](mega-cd-bios-internals.md)). Actively expanded as missing calls and edge cases are identified. |
| Disc formats (`crates/mdemu-disc`, `forge-disc`) | `.cue`/`.bin` and `.chd`, directly or inside `.zip`, with security-code region detection and header-based CD 32X detection. |
| Savestates | Full-machine versioned `forge-state` sections across Mega Drive, 32X, Mega CD, and Mega CD + 32X ([Savestates](savestates.md)). |

## The app

| Target / Tool | Status |
|---|---|
| Standalone app (`apps/mdemu`) | Runs on Linux (x86-64/arm64, glibc and musl), macOS (universal), iOS (arm64), Windows (x86-64), and Android (arm64) via `forge-app`. Supports `forge-app`'s shared 16-language mini-frontend pause menu, settings, controls, ten savestate slots with thumbnails, fast forward, battery and Mega CD backup saves (per-game or shared), `--core`, `--control`, and default-built extras (MD+/MSU-MD, NTSC/color-bleed, overscan, FM/PSG volume mix, mono output, Model 1 low-pass filter, YM2612/YM3438 toggle, 68000 overclock, sprite-limit removal, fast CD seek, autofire). |
| Libretro + `forge-c` core (`apps/mdemu-libretro`) | Dual-exports libretro (`retro_*`) and `forge-c` v0.2 (`emuforge_*`) with embedded controller assets and cartridge/disc Sega header identification; published for Linux, macOS, Windows, Android, and iOS (`mdemu_core.framework`). |
| WebAssembly core (`apps/mdemu-wasm`) | Zero-import browser Wasm build supporting `.md`/`.gen`/`.smd`/`.bin`/`.32x`, `.chd`, and `.zip`. |
| Developer tool (`apps/mdemu-dev`) | Headless `run`, `verify`, `reload`, and `shot` commands, plus dev-only `--features trace` (`trace`) and `--features firmware` (`compare`, `sub-watch`). |
| Compatibility lab (`apps/mdemu-lab`) | Automated headless library runner and screenshot capture feeding the compatibility database. |

## Commandments not kept yet

Against [the ten commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md):

| Commandment | What remains |
|---|---|
| 1, 2 (Single binary packaging) | Standalone, `--core`, and `--control` are in one binary, and `apps/mdemu-libretro` dual-exports libretro and `forge-c` v0.2, but desktop packages still ship the dynamic library beside the executable rather than as a single file. |
| 5 (Rewind) | Fast forward is implemented in `forge-app`; an interactive rewind buffer in the standalone app is not yet implemented. |
| 8 (Standard speed benchmark) | Automated cross-emulator benchmark standard is not yet finalized in `forge`. |

## Known gaps and guesses

- **Mega CD BIOS coverage:** Some titles rely on BIOS calls, timing assumptions, or sub-CPU
  behaviors not yet implemented in `crates/mdemu-core/src/mega_cd/boot/`. `boot.rs` marks each
  remaining guess. Dropping a masked sub-CPU interrupt while disabled rests on observed behavior
  and ares rather than hardware measurement.
- **Unimplemented add-on modes and peripherals:** Runtime multi-disc swapping, simultaneous
  cartridge + Mega CD disc operation, two-file lock-on cartridges, CD subcode channels, multitap /
  J-Cart adapters, mouse, light guns, and XE-1AP.
- **32X details:** Built-in boot code does not match exact hardware boot cycle count and copies
  the cartridge header checksum rather than summing ROM; SH-2 bus contention stalls, free-running
  timer outputs, watchdog resets, `SLEEP` low-power mode, division unit interrupts, and address
  errors are not modeled; FIFO stop-mid-transfer clears both sides (following ares).
- **Mega CD drive and audio details:** Play-during-seek queues playback on arrival and plays the
  last audio sector before data (following ares); pause-during-seek pauses immediately (following
  jgenesis); CD-DA and PCM resample via 4-point interpolation to the YM2612 mixer rate; full audio
  mix has not yet been systematically compared against real hardware.
- **Mega Drive CPU/VDP edge cases:** 68000 intra-instruction bus access timing is not modeled;
  `DIVS` of `$80000000` by `-1` signals overflow immediately; NTSC V30 completes after 240 lines;
  interlace mode 2 window height matches full screen (following ares); undocumented SVP opcodes
  act as no-ops; `Port 1` / `Port 2` peripheral choices beyond 3-/6-button pads are exposed in the
  app menu only.
- **Mega CD savestate compatibility:** Savestates embed `BOOT_ID` and are rejected when the
  built-in BIOS changes; backup RAM saves are unaffected.
