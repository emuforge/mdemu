# mdemu

mdemu is a Sega Mega Drive / Genesis, Mega CD / Sega CD, and 32X emulator core written in pure
Rust, part of [emuforge](https://emuforge.org). It includes our own built-in replacements for the
Mega CD BIOS and the 32X boot ROMs, so no Sega BIOS or boot ROM files are needed.

These pages are built from the `docs/` folder of
[the repository](https://github.com/emuforge/mdemu) at `main`. Per-game test results live in the
[compatibility database](https://emuforge.org/emulators/mdemu/compatibility/), never in these
pages.

## Using and building

- **[Using mdemu](using.md)**: running cartridges and discs, controls, menu settings, extras, data
  directory, platform notes, and libretro / `forge-c` usage.
- **[Status](status.md)**: implemented console and add-on hardware, apps and front ends,
  commandments remaining, and known gaps and guesses.
- **[Features](features.md)**: emuforge base features, Mega Drive / 32X / Mega CD coverage, and
  optional extras.
- **[Development](development.md)**: building, `tools/check.sh`, `mdemu-dev` benchmarking and
  BIOS tracing, watching original firmware boundaries, and Android/Wasm builds.
- **[Releasing](releasing.md)**: CI workflows, published artifacts for each platform, build
  attestation, and local release builds.
- **[Releases](releases.md)**: versioned release notes and milestone summaries.

## Design

- **[Architecture](architecture.md)**: crates, up to five processors, clocks, stepping order,
  subsystem synchronization, and lazy catch-up.
- **[Performance](performance.md)**: wait-loop skipping, batch VDP drawing, deferred audio mixing,
  bit-identical equivalence checks, and benchmark timings.
- **[Savestates](savestates.md)**: `forge-state` file wrapper, ordered section table, Mega CD
  `BOOT_ID` versioning, validation, and limitations.
- **[How it was made](how-it-was-made.md)**: owner decisions, agent work, porting from jgenesis,
  clean-room boot/BIOS work, and verification caveats.

## Hardware and formats

- **[The hardware](hw/README.md)**: system overview linking [The Mega Drive](hw/mega-drive.md),
  [The VDP](hw/vdp.md), [Sound](hw/sound.md), [Cartridges](hw/cartridges.md),
  [The 32X](hw/32x.md), [The Mega CD](hw/mega-cd.md), and [Discs](hw/discs.md).
- **The Mega CD BIOS:** [How it works](mega-cd-bios-internals.md) and
  [How it was made](mega-cd-bios.md).

mdemu is derived from jgenesis and is licensed under the GNU General Public License, version 3
only (`GPL-3.0-only`). Full credits are in [Attribution](../ATTRIBUTION.md). No game, BIOS, or
other proprietary console data is included.
