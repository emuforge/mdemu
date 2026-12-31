# Development

You need the Rust toolchain pinned in `rust-toolchain.toml`.

```sh
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; run before every push
tools/check.sh clippy   # run one check: format, clippy, tests, bins, licenses, or markdown
```

`tools/check.sh` also requires Python 3 and two tools:

```sh
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

On Linux, building the standalone app requires `libasound2-dev` and `libudev-dev`.

## Running apps, libretro, and WebAssembly

Standalone app:

```sh
cargo run --release -p mdemu -- path/to/game.md
cargo run --release -p mdemu -- path/to/disc.chd
```

Libretro and `forge-c` dynamic library:

```sh
cargo build --release -p mdemu-libretro
# Produces target/release/libmdemu_libretro.so on Linux (or .dylib / .dll)
forge-libretro-check target/release/libmdemu_libretro.so path/to/game.md
```

WebAssembly core (requires `rustup target add wasm32-unknown-unknown`):

```sh
cargo build --release --target wasm32-unknown-unknown -p mdemu-wasm
```

After changing the Mega CD BIOS assembly in `crates/mdemu-core/src/mega_cd/boot/`, run
`tools/boot.sh` and commit the generated artifacts alongside the assembly.

## After a change for speed

A change for speed must not change anything that games do.
[The optimize playbook](https://github.com/emuforge/harness/blob/main/guides/playbooks/optimize.md)
explains the workflow, and [Performance](performance.md) documents existing optimizations.
`mdemu-dev` (`apps/mdemu-dev`) runs the core without a window alongside forge's
[`tools/builds.py`](https://github.com/emuforge/forge/blob/main/tools/builds.py).

Core subcommands of `mdemu-dev`:

- `run` - per-frame CPU time (JSON) and final RAM hash
- `verify` - per-frame 8-byte hashes of memory, picture, sound, and savestate to `--out`
- `reload` - periodic savestate save/diverge/reload verification
- `shot` - PPM screenshots at `--at` frames to `--out-N.ppm`
- `trace` - Mega CD BIOS call/read tracer (only with `--features trace`)
- `compare`, `sub-watch` - boundary-only BIOS comparison (only with `--features firmware`)

```sh
cargo build --release -p mdemu-dev          # copy target/release/mdemu-dev as OLD
cargo build --release -p mdemu-dev          # copy new build as NEW

../forge/tools/builds.py cases games.json --games GAMES --end .zip -- --plays 3600
../forge/tools/builds.py compare OLD NEW games.json --out results.jsonl
../forge/tools/builds.py reload NEW games.json
../forge/tools/builds.py times OLD NEW games.json --quiet
```

- Cover Mega Drive, SVP, 32X, and Mega CD, in H32 and H40, shadow/highlight, interlaced, and PAL.
- Run with `--idle` as well as `--plays`, and inspect screenshots (`mdemu-dev shot`) to confirm
  timed frames are not paused.
- Keep game lists and result files outside every repository.

## Pictures of many games

Forge's [`tools/pictures.py`](https://github.com/emuforge/forge/blob/main/tools/pictures.py)
captures screenshots across a library, flags static or blank output, compares two builds, and
generates contact sheets:

```sh
../forge/tools/builds.py cases discs.json --games DISCS --end .zip -- --idle 5401
../forge/tools/pictures.py run OLD discs.json old --frames 5401
../forge/tools/pictures.py run NEW discs.json new --frames 5401
../forge/tools/pictures.py compare old new
../forge/tools/pictures.py sheet old sheet.png --new new
```

Use this after changes to the Mega CD BIOS, since every disc exercises it.

## What a Mega CD game wants from the BIOS

`mdemu-dev` includes a `trace` subcommand when built with `--features trace` (off by default,
never in published builds, and refuses `run` timing). `tools/bios.py` wraps it:

```sh
cargo build --release -p mdemu-dev --features trace --target-dir target/trace
TRACE=target/trace/release/mdemu-dev

tools/bios.py log $TRACE discs.json log.jsonl -- --bios-reads --calls 0-5401 --repeats 1800-2400
tools/bios.py show log.jsonl
tools/bios.py show log.jsonl "Name of a game"
tools/bios.py try $TRACE discs.json "Name of a game" --read sub:4389C:5E80 --at 2100,2700 --values byte
```

1. **Find where a disc stops** with screenshots under `--plays`, `--idle`, and targeted
   `--press BUTTONS:A-B` inputs.
2. **Log repeated reads (`--repeats`)** from that frame onward (`--only A10000-A1001F` for
   infrequently polled ports).
3. **Log reads into BIOS regions (`--bios-reads`)** across `console`, `sub` (`$0`-`$5FFF`),
   `window`, and `dma`.
4. **Cross-check across multiple discs** to separate shared BIOS behavior from game-specific loops.
5. **Probe values with `try`** at a specific PC and address to test hypotheses.
6. **Implement the general hardware/BIOS rule** without per-game recognition and re-verify across
   discs ([Pictures of many games](#pictures-of-many-games)).

Traces log only addresses, PCs, and call-boundary registers (no instructions and no BIOS ROM).
Keep logs, lists, and screenshots outside every repository and delete any log containing game data.

## Watching the original

With a dump of **your own** console's BIOS, Sega's BIOS can run in place of ours and be observed
strictly at the boundary where it meets the game
([the firmware rules](https://github.com/emuforge/harness/blob/main/guides/firmware.md)). This is
a developer-only feature (`--features firmware` on `mdemu-dev` and `mdemu-core`), off by default,
never published, and refused by `run`:

```sh
cargo build --release -p mdemu-dev --features firmware --target-dir target/firmware
FW=target/firmware/release/mdemu-dev

$FW compare DISC.zip --firmware DUMPS --plays 3000
$FW compare DISC.zip --firmware DUMPS --plays 3000 --detail 5 --call 2A0 --watch ram:FFFE26
$FW sub-watch DISC.zip --firmware DUMPS --plays 1500 --call 5F22 --cmd 82 --detail 5
$FW shot DISC.zip --firmware DUMPS --plays 3000 --at 1200 --out /tmp/original
```

`--firmware` accepts a file or directory (auto-selecting the matching region dump by SHA-1; known
hashes live in `apps/mdemu-dev/src/compare.rs`). `compare` runs the original BIOS and, at each
call into the ROM (`$000000`-`$01FFFF`) or `$FFFD00` jump table, forks the console state to run
the same call through our BIOS and reports boundary differences (registers, memory, VDP, shared
gate-array registers, Word RAM, PRG RAM above `$6000`, and port writes), plus a 60-frame
follow-up check. `sub-watch` logs sub-CPU calls below `$6000` strictly at entry/exit boundaries.

No instructions inside the original BIOS are logged, values matching BIOS ROM reads are masked as
`rom`, and any call copying 64+ bytes from ROM reports only location and length. Screenshots and
reports produced with `--firmware` stay strictly local on your machine.

Batch ranking across a library via `forge/tools/firmware.py` (keep output outside every repo):

```sh
python3 ../forge/tools/builds.py cases /tmp/cases.json --games DISCS --end .zip -- --plays 3000
python3 ../forge/tools/firmware.py run $FW /tmp/cases.json /tmp/fw --firmware DUMPS --jobs 16
python3 ../forge/tools/firmware.py rank /tmp/fw --before /tmp/fw-before
```

Every BIOS change based on boundary observation must document what was watched, the command,
before/after agreement, and any remaining guesses in `boot/main.s` / `boot/sub.s` and
[How the Mega CD BIOS was made](mega-cd-bios.md).

## The Android app

`apps/mdemu` is a library exposing `EMULATOR`, `CORE`, and (under the default `activity` feature)
`android_main` for `forge-app`'s `ForgeActivity`. To build an APK locally (requires Android SDK,
NDK, `aarch64-linux-android` target, and `cargo-ndk`):

```sh
../forge/tools/android-apk.sh mdemu org.emuforge.mdemu mdemu target/android/mdemu.apk
adb install -r target/android/mdemu.apk
```

Started from its icon, the app opens Android's document picker (for Mega CD discs on Android, use
`.chd` or `.zip` rather than bare `.cue`). Launch with arguments via ADB:

```sh
adb shell am start -n org.emuforge.mdemu/org.emuforge.app.ForgeActivity --esa args '<game>,--log,debug'
```

## This documentation

All documentation lives in `docs/` as plain Markdown and is checked by `forge-docs check .`.
Follow [the documentation guide](https://github.com/emuforge/harness/blob/main/guides/documentation.md),
and keep `docs/` and `docs/releases.md` updated with code and release changes. To browse Rustdoc
locally:

```sh
cargo doc --workspace --no-deps --open
```
