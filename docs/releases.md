# Releases

Versioned release notes for mdemu. Live per-game test results are maintained separately in the
[compatibility database](https://emuforge.org/emulators/mdemu/compatibility/).

## 0.1.1

The same emulation as 0.1.0, with the newer shared app and core interface from `forge`.

- **Discs from a server:** in a browser, a disc is read as it is needed and not downloaded first.
- **Smaller downloads:** the Linux programs, libraries and AppImages have no debug information. CI keeps
  it apart, for reading crash reports.
- **Every button has a default key,** also one that a gamepad does not have.
- **For front ends:** core interface 0.3. A page is told the exact shape of the picture, so a game in a
  browser looks as it does in the app.
- **The app** looks at gamepads less often while there is none, which uses less of the processor.

## 0.1.0 - Alpha baseline

First standardized 0.1.0 alpha baseline release of mdemu. mdemu is early software covering the Sega
Mega Drive / Genesis, Mega CD / Sega CD, and 32X in one pure-Rust core with built-in boot code and
BIOS replacements. No BIOS or boot ROM files are required.

### Supported consoles and formats

- **Consoles:** Sega Mega Drive / Genesis (Americas, Japan, Europe; NTSC and PAL), Sega 32X,
  Mega CD / Sega CD, and combined Mega CD + 32X discs.
- **Cartridge formats:** `.md`, `.gen`, `.smd`, `.bin`, and `.32x` (raw or copier formats),
  directly or in `.zip` archives, with SRAM, EEPROM, bank switching, and SVP chip support.
- **Disc formats:** `.cue` (with track files) and `.chd` (directly or in `.zip` archives), with
  8 KB internal backup RAM and optional 128 KB backup RAM cartridge.

### Published platforms and packaging

Built and attested by CI (see [Releasing](releasing.md) for exact filenames and verification):

- **Linux (`x86_64` and `aarch64`, glibc 2.28+ and Alpine musl):** standalone `.AppImage` and
  `.tar.gz`, `mdemu-lab` tarball, and libretro/`forge-c` core zip.
- **macOS (`universal` arm64 + x86-64, macOS 12+):** `mdemu.app` zip and universal
  libretro/`forge-c` core zip.
- **iOS (`arm64`):** unsigned/ad-hoc `.ipa` for sideloading and `mdemu_core.framework`
  (`forge-c`) zip.
- **Windows (`x86_64`):** portable `.zip` with static MSVC CRT and standalone libretro/`forge-c`
  core zip.
- **Android (`arm64`):** signed `.apk` and libretro/`forge-c` core zip.
- **WebAssembly (`wasm32`):** zero-import browser Wasm bundle (`mdemu.wasm`, metadata JSON, and
  JS/TS bindings).

### Implemented hardware, built-in BIOS, and features

- **Mega Drive / Genesis:** 68000, Z80, VDP (with DMA, shadow/highlight, interlace, H32/H40),
  YM2612 / YM3438 FM, SN76489 PSG, SVP chip, and 3-button and 6-button pads.
- **32X:** dual SH-2 CPUs, 32X VDP, PWM audio, and our own built-in 32X boot code replacing the
  proprietary 68000 and SH-2 boot ROMs.
- **Mega CD:** second 68000 sub CPU, ASIC graphics coprocessor, RF5C164 PCM audio, CD-DA audio,
  CD controller/drive, Word RAM / PRG RAM, backup RAM, and our own built-in 68000 Mega CD BIOS
  ([How it works](mega-cd-bios-internals.md)).
- **Performance optimizations:** wait-loop skipping across all five CPUs and SVP, span-based VDP
  rendering, and deferred per-frame audio mixing, verified bit-identically against earlier builds
  ([Performance](performance.md)).
- **App, front ends, and extras:** `forge-app` standalone menu with ten savestate slots and
  thumbnails, fast forward, `--core` / `--control` modes, dual-exported libretro + `forge-c` v0.2
  core with controller assets, and default-built extras (off by default): MD+/MSU-MD audio
  overlay, NTSC/color-bleed filters, overscan cropping, FM/PSG volume balance and mono output,
  Model 1 low-pass filter, YM2612/YM3438 toggle, 68000 overclock (keeping VBlank timing stock),
  sprite-limit removal, fast CD seek, and deterministic autofire.

### Known limitations

- Our Mega CD BIOS is an ongoing clean-room implementation; some titles rely on unimplemented BIOS
  calls, timing nuances, or edge cases.
- Multi-disc swapping while running, combined cartridge + Mega CD disc mode, lock-on from two
  separate ROM files, subcode channels, and peripheral protocols beyond 3-/6-button pads
  (multitap, mouse, light gun) are not implemented yet.
- Mega CD savestates are tied to the built-in BIOS revision (`BOOT_ID`) and will be rejected after
  BIOS updates; battery/backup RAM saves remain compatible.
- Standalone rewind buffer is not yet implemented in `forge-app`.
- mdemu is licensed under `GPL-3.0-only` as a derived work of jgenesis.

### Links

- [Using mdemu](using.md) | [Status](status.md) | [Features](features.md) |
  [Architecture](architecture.md) | [Savestates](savestates.md) | [Releasing](releasing.md) |
  [Attribution](../ATTRIBUTION.md)
- [Compatibility database](https://emuforge.org/emulators/mdemu/compatibility/)

## 0.0.1

Early pre-baseline tag exporting the `forge-c` v0.2 ABI and embedded Mega Drive controller
SVG/layout assets alongside the libretro core, following Windows x86-64 support, native Wasm file
loading, expanded player settings, default-built MD+/MSU-MD extra, and VBlank-preserving 68000
overclock.
