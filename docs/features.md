# Features

mdemu implements the
[emuforge base](https://github.com/emuforge/harness/blob/main/guides/commandments.md#the-base)
and emulates Sega Mega Drive / Genesis, 32X, and Mega CD / Sega CD hardware. **State** is *done*,
*started*, *planned*, *to be surveyed*, or *not for this console*.

## The base

| Feature | State |
|---|---|
| Standard wrapping: standalone, `--core`, `--control`, `forge-c` v0.2 C API, libretro, and WebAssembly | started: standalone, `--core`, and `--control` in `apps/mdemu`; dual-exported libretro + `forge-c` v0.2 in `apps/mdemu-libretro` ([Using mdemu](using.md#in-a-libretro-front-end)); zero-import browser core in `apps/mdemu-wasm` |
| Game loading from command line, file picker, and ZIP archives | done (cartridges and `.cue`/`.chd` discs via `forge-app`, `forge-disc`, and `forge-wasm`) |
| Menu overlay: pause, savestates, controls, settings, reset, and quit | done (via `forge-app`) |
| Window and fullscreen, aspect ratio, VSync, FPS counter, screenshots | done (via `forge-app`) |
| Sound and volume | done (YM2612/YM3438, PSG, 32X PWM, Mega CD PCM and CD-DA via `forge-app`) |
| Gamepads on every port, hotplug, and keyboard | done (via `forge-app` / `gilrs`) |
| Standard button mapping with full remapping | done (via `forge-app`, plus embedded Mega Drive controller SVG/layout assets in `forge-c`) |
| Cartridge SRAM/EEPROM and Mega CD backup RAM / RAM cartridge saves | done (per-game or shared Mega CD backup RAM) |
| Ten savestate slots with thumbnails and `--state` boot | done: versioned `forge-state` sections across Mega Drive, 32X, and Mega CD ([Savestates](savestates.md)) |
| Persistent settings applied live or on reset | done (context-aware disc vs cartridge settings; see [Settings](using.md#settings)) |
| Fast forward and rewind | started: fast forward (`Tab`) works in standalone; interactive rewind buffer in `forge-app` is planned |

## The console's hardware

| Mega Drive | State |
|---|---|
| Raw and copier cartridge formats (`.md`, `.gen`, `.smd`, `.bin`, `.zip`) | done |
| NTSC (Americas and Japan) and PAL (Europe) with auto header detection | done |
| 68000, Z80, VDP, YM2612 / YM3438, and SN76489 PSG | done (edge cases documented in [Status](status.md)) |
| Battery SRAM, EEPROM mappers, and large-cartridge bank switching | done |
| Lock-on cartridges | started: single combined ROM file works; loading two separate files is planned |
| SVP (Sega Virtua Processor) | done |
| 3-button and 6-button controllers | done |
| Multitap / J-Cart, mouse, light guns, XE-1AP | planned (port selector exposed in app Controls menu; core protocols not yet implemented) |

| 32X | State |
|---|---|
| Dual SH-2 CPUs, 256 KiB SDRAM, 32X VDP, and PWM audio | done (known caveats in [Status](status.md)) |
| Built-in 32X boot code | done (replaces proprietary 68000 and SH-2 boot ROMs) |

| Mega CD | State |
|---|---|
| Sub 68000 CPU, Word RAM, ASIC graphics coprocessor, RF5C164 PCM, CD controller/drive, CD-DA | done (known caveats in [Status](status.md)) |
| `.cue`/`.bin` and `.chd` disc images (directly or in `.zip`) | started: loading works; runtime multi-disc swapping is planned |
| 8 KiB internal backup RAM and optional 128 KiB backup RAM cartridge | done (formatted automatically by built-in BIOS; cartridge toggleable in menu) |
| Built-in Mega CD BIOS | started: clean-room 68000 main/sub BIOS covering boot, helpers, compression, drive, audio, and saves ([How it works](mega-cd-bios-internals.md)) |
| Cartridge + Mega CD disc together | planned |
| Mega CD + 32X discs | done (auto-detected from disc header or forced via `32X with discs = Always`) |

## Extras

Optional crates and features plugged into `apps/mdemu` while leaving `crates/mdemu-core` pure.
All extras are compiled in by default and **default to off / stock**:

| Extra | Crate / Feature | What it does |
|---|---|---|
| MD+ / MSU-MD audio | `extras/md-plus` (`md-plus`) | Intercepts `$0003F7FA`..`$0003F7FE` commands on cartridge games and mixes companion CD-quality audio tracks |
| NTSC and color-bleed filters | `forge-extra-ntsc` (`ntsc`) | Color Bleed (Dither Blend), Composite, S-Video, and RGB post-processing |
| Overscan crop | `forge-extra-overscan` (`overscan`) | Live vertical, horizontal, or combined border cropping |
| Audio mix controls | `audio_mix` | Stereo/Mono output plus independent FM (`0%`..`200%`) and PSG (`0%`..`200%`) mix levels |
| Speed and sprite-limit extras | `forge-extra-speed` (`speed`) | 68000 CPU overclock (`125%`..`400%` with stock VBlank timing) and VDP sprite-limit removal |
| Deterministic autofire | `forge-extra-autofire` (`autofire`) | Frame-counted rapid-fire (`Slow`, `Medium`, `Fast`) on A/B/C/X/Y/Z |
