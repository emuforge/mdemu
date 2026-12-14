# The Mega Drive, the Mega CD and the 32X, in one emulator

mdemu plays games for the Sega Mega Drive (Genesis in North America) together with both of its
add-ons: the Mega CD (Sega CD) and the 32X (including Mega CD + 32X discs). **There is no BIOS or
boot ROM to supply:** mdemu includes our own built-in Mega CD BIOS and 32X boot code, and opens
cartridges (`.md`, `.gen`, `.smd`, `.bin`, `.32x`) and discs (`.cue` or `.chd`) directly or from
`.zip` archives. **Your own game is the only file it needs.**

It is early. Builds are published for Linux (x86-64 and arm64, glibc and musl), macOS (universal),
iOS (arm64), Windows (x86-64), Android (arm64), and WebAssembly, including standalone apps,
libretro / `forge-c` cores, and a browser Wasm core. [Status](status.md) says what is implemented
and where the known gaps are.

## Where it comes from

mdemu is ported from [jgenesis](https://github.com/jsgroth/jgenesis), by jsgroth and the
contributors in its history, under `GPL-3.0-only`. The 68000, Z80, SH-2, VDP, YM2612, PSG, SVP,
32X hardware, and Mega CD hardware come from jgenesis, and mdemu rests on its authors' research.
The proprietary 32X boot ROM binaries in jgenesis were never copied. Select hardware edge cases
also draw on research documented in [ares](https://github.com/ares-emulator/ares) (ISC). Full
lineage, commits, and documentation credits are in [Attribution](../ATTRIBUTION.md).

## What we added

- **Built-in Mega CD BIOS.** Mega CD games rely on system routines in the console's BIOS. mdemu
  ships our own 68000 main-CPU and sub-CPU replacement written from hardware behavior, public
  compression documentation, and boundary observations without copying Sega's ROMs
  ([How it works](mega-cd-bios-internals.md), [How it was made](mega-cd-bios.md)).
- **Built-in 32X boot code.** Replaces the 68000 and dual SH-2 boot ROMs so 32X cartridges and
  CD 32X discs start directly with no external files ([The 32X](hw/32x.md)).
- **Lazy catch-up and wait-loop skipping.** Idle polling loops across the 68000, Z80, SH-2s, sub
  CPU, and SVP are skipped, VDP scanlines draw in spans, and audio mixes once per frame in safe
  Rust. In benchmarked workloads covering Mega Drive, Mega CD, and 32X, the optimization passes
  cut headless core frame time to roughly a third of the earlier build while producing
  bit-identical memory, pictures, sound, and savestates ([Performance](performance.md)). Those
  timings measure fixed headless runs and do not represent full playthroughs.
- **Header- and security-code-based region detection.** Region is derived from cartridge headers
  or Mega CD security-code hashes without per-game title lists, with manual override in settings.
- **Shared emuforge app, front ends, and default-built extras.** Standalone app on `forge-app`
  with menu overlay, ten savestate slots with thumbnails, fast forward, screenshots, libretro and
  `forge-c` v0.2 core exports, WebAssembly core, and default-built extras (off by default):
  MD+/MSU-MD CD audio overlay, NTSC/color-bleed filters, overscan cropping, FM/PSG volume mix and
  mono output, Model 1 low-pass filter, YM2612/YM3438 selector, 68000 overclock, sprite-limit
  removal, and deterministic autofire ([Features](features.md)). Live per-game test results are
  published in the [compatibility database](https://emuforge.org/emulators/mdemu/compatibility/).
