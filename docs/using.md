# Using mdemu

How to run cartridges and discs, configure controls and settings, manage savestates, and use mdemu
across supported platforms and front ends.

## Starting a game

mdemu opens Mega Drive and 32X cartridges (`.md`, `.gen`, `.smd`, `.bin`, `.32x`) and Mega CD /
Sega CD discs (`.cue` with companion track files, or `.chd`), directly or inside `.zip` archives.
**No Sega BIOS or 32X boot ROM is needed or read:** mdemu includes built-in boot code for both
add-ons. On Mega CD discs, initial boot can take a few seconds before the first picture appears.

- **Graphical picker:** start `mdemu` with no arguments (from your desktop menu, Finder/Dock on
  macOS, or the app icon on Android/iOS) to open the system file picker.
- **Command line:**

```sh
mdemu path/to/game.md [options]
mdemu path/to/disc.chd [options]
```

On Linux, make a downloaded AppImage executable first:

```sh
chmod +x mdemu-*.AppImage
./mdemu-*.AppImage path/to/game.zip
```

Common command-line options (shared across `forge-app` emulators):

| Option | Effect |
|---|---|
| `--data-dir DIR` | Override the data folder (saves, savestates, screenshots, settings) |
| `--fullscreen` | Start in fullscreen and save the setting |
| `--volume N` | Set output volume (`0` to `100`) for this run |
| `--state N\|FILE` | Start directly from savestate slot `0`..`9` or a `.state` file |
| `--log LEVEL` | Log verbosity: `off`, `error`, `warn`, `info` (default), `debug`, `trace` |
| `--frames N` | Exit after `N` frames (for automated runs) |
| `--screenshot-at N` | Save a screenshot at frame `N` |
| `--screenshot-dir DIR` | Directory for screenshots (default: `screenshots/` in the data folder) |
| `--control[=PATH]` | Open a local Unix control socket alongside the window |
| `--core` | Run headless-menu mode driven by JSON over stdin/stdout for a front end |
| `--install-desktop` | Install the Linux desktop entry and icon in `~/.local/share` |
| `--install-libretro DIR` | Copy the companion libretro core library and `.info` file into `DIR` |
| `--version`, `--help` | Print build version/commit or command-line help |

## Controls

Two controller ports support 3-button and 6-button Mega Drive pads via USB/Bluetooth gamepads
(`gilrs`) or the keyboard (port 1). Every binding can be customized from the menu's **Controls**
page and is saved to `controls.txt`.

### Emulator hotkeys

| Key / Input | Action |
|---|---|
| `F1`, `Escape`, or gamepad Guide button | Open or close the menu (pauses the game) |
| `F2` / `F4` | Save / load state in the current slot |
| `F6` / `F7` | Previous / next savestate slot (`0` to `9`) |
| `Tab` (hold) | Fast forward |
| `F11`, `Alt+Enter`, or double-click | Toggle fullscreen |
| `F12` | Save a JPEG screenshot |

### Default Mega Drive controller mapping

Buttons are mapped by physical position (A/B/C across the lower face row, Y above B, X/Z on the
shoulders):

| Gamepad (by position) | Keyboard | Mega Drive 6-button pad |
|---|---|---|
| West / South / East | `C` / `Z` / `X` | A / B / C |
| Left shoulder / North / Right shoulder | `1` / `V` / `2` | X / Y / Z |
| Start / Select | `Enter` / `Backspace` | Start / Mode |
| D-pad or left stick | Arrow keys or `W A S D` | D-pad |

## Settings

The menu provides shared `forge-app` settings (Fullscreen, Aspect, VSync, Show FPS, Volume) plus
the Mega Drive / 32X / Mega CD settings below (defined in `apps/mdemu/src/lib.rs`). All optional
extras default to off / stock (`100%` for volumes).

| Setting | Values (default first unless noted) | Applies | Notes |
|---|---|---|---|
| Region | `Auto`, `Americas`, `Japan`, `Europe` | On reset | Auto uses cartridge header or disc security code |
| Port 1 | `6-Button Pad`, `3-Button Pad`, `Multitap`, `Light Gun`, `Mouse` | Immediately | On Controls page; core implements 3- and 6-button pads |
| Port 2 | `6-Button Pad`, `3-Button Pad`, `Multitap`, `Light Gun`, `Mouse` | Immediately | On Controls page; core implements 3- and 6-button pads |
| FM chip | `YM2612 (Model 1)`, `YM3438 (Model 2)` | Immediately | Toggles YM2612 DAC ladder effect |
| Audio filter | `Off`, `Model 1 Low-Pass` | Immediately | 1-pole ~3.4 kHz analog low-pass filter |
| NTSC filter | `Off`, `Color Bleed (Dither Blend)`, `Composite`, `S-Video`, `RGB` | Immediately | Video post-processing |
| Overscan | `Off`, `Vertical`, `Horizontal`, `Both` | Immediately | Crops border regions |
| MD+ audio | `Off`, `On` | Immediately | Cartridge games only; mixes companion MD+/MSU-MD audio tracks |
| Sound output | `Stereo`, `Mono` | Immediately | Downmixes stereo output to mono |
| FM volume | `0%` to `200%` in `10%` steps (default `100%`) | Immediately | FM channel mix balance |
| PSG volume | `0%` to `200%` in `10%` steps (default `100%`) | Immediately | PSG channel mix balance |
| CPU overclock | `100% (Stock)`, `125%`, `150%`, `200%`, `300%`, `400%` | Immediately | Scales 68000 clock while keeping VBlank timing stock |
| Remove sprite limit | `Off`, `On` | Immediately | Lifts VDP per-scanline sprite and sprite-pixel caps |
| Autofire | `Off`, `Slow`, `Medium`, `Fast` | Immediately | On Controls page; applies to A/B/C/X/Y/Z |
| CD speed | `Console (1x)`, `Fast` | Immediately | Mega CD discs only; speeds up CD seeks |
| 32X with discs | `Auto`, `Always` | On reset | Mega CD discs only; attaches 32X even without header flag |
| RAM cartridge | `Off`, `On` | On reset | Mega CD discs only; inserts 128 KB backup RAM cartridge |
| CD backup RAM | `Per-Game`, `Shared` | On reset | Mega CD discs only; per-game save file or shared memory card |
| TMSS | `Off`, `On` | On reset | Reports TMSS hardware revision bit at `$A10001` |
| Interlace mode | `Single Field`, `Double Field` | Immediately | Presentation mode for VDP interlaced output |

## Data directory and savestates

Default location: `$XDG_DATA_HOME/mdemu` (or `~/.local/share/mdemu`) on Linux,
`~/Library/Application Support/mdemu` on macOS, standard app data storage on Windows, and
app-private storage on Android and iOS. Use `--data-dir DIR` to override.

| Path | Contents |
|---|---|
| `settings.txt`, `controls.txt` | Saved menu settings and controller bindings (`name = value`) |
| `saves/<game id>.sav` | Cartridge battery SRAM / EEPROM, or per-game Mega CD backup RAM (and optional 128 KB RAM cartridge) |
| `states/<game id>/` | Ten savestate slots (`slotN.state`, `slotN.bmp`) |
| `screenshots/` | Screenshots captured with `F12` |

See [Savestates](savestates.md) for the section format and Mega CD BIOS versioning rules.

## Platform notes and the emuforge ecosystem

- **Standalone app (`forge-app`):** Ships `forge-app`'s shared mini-frontend in-game pause menu
  (`F1` / `Escape`), automatically matching the OS locale across 16 languages, with DPI-aware
  landscape and portrait layouts, savestate slot cards with thumbnails, and full mouse, keyboard,
  gamepad, and touch navigation.
- **[emuforge frontend](https://emuforge.org/frontend/):** Multi-system app for Linux, macOS,
  Windows, Android, and iOS that downloads SHA-256-verified `forge-c` cores on demand and shares
  battery saves, Mega CD backup RAM, and savestates with standalone builds.
- **[emuserver](https://emuforge.org/server/):** Self-hosted personal game library server with
  in-browser play, server streaming, on-demand disc streaming for Mega CD discs, cross-device save
  and savestate sync, and pairing with the emuforge app.
- **[wasmemu](https://emuforge.org/web/):** Embeddable WebAssembly player (`<emuforge-player>`
  and `wasmemu-pack`) serving mdemu's `stable` and `nightly` cores at `wasmemu.emuforge.org` on
  `forge`'s shared `emuforge-worker.mjs` runtime and `wasmemu-ui.wasm` overlay.
- **Linux (x86-64 and arm64, glibc and musl):** Published as `.AppImage` and `.tar.gz` standalone
  packages, plus libretro/`forge-c` zips and lab tarballs.
- **macOS (universal arm64 + x86-64, macOS 12+):** Unpack `mdemu.app` from
  `mdemu-universal-macos.zip`. Pre-releases are ad-hoc signed; allow once in System Settings >
  Privacy & Security or run `xattr -dr com.apple.quarantine /Applications/mdemu.app`.
- **iOS (arm64):** Published as an unsigned/ad-hoc `.ipa` for sideloading plus
  `mdemu_core.framework` (`forge-c`) for multi-system front ends.
- **Windows (x86-64):** Portable `.zip` with `mdemu.exe` (static MSVC CRT) and companion
  `mdemu_libretro.dll`.
- **Android (arm64):** Install the signed `.apk`. When opening a Mega CD disc through Android's
  document picker, use `.chd` or `.zip` (a bare `.cue` cannot access sibling `.bin` files through
  the document provider).
- **WebAssembly (`wasm32`):** Zero-import browser Wasm core (`mdemu.wasm`, `mdemu.json`,
  `emuforge-wasm.mjs`, `emuforge-wasm.d.ts`) published in `mdemu-wasm32.zip` and served via
  `wasmemu.emuforge.org`.

## In a libretro front end

`apps/mdemu-libretro` builds a single dynamic library exporting both libretro (`retro_*`) and
emuforge C v0.2 (`emuforge_*`) interfaces, with embedded controller SVG/layout assets and Sega
header identification for cartridges and discs.

To install the companion libretro library and `.info` file from a desktop package into RetroArch:

```sh
mdemu --install-libretro ~/.config/retroarch/cores
```

Standalone libretro archives are also published on the
[releases page](https://github.com/emuforge/mdemu/releases) for Linux (x86-64 and arm64, glibc
and musl), macOS (universal), Windows (x86-64), and Android (arm64), alongside the iOS
`mdemu_core.framework` (`forge-c`) archive.

In libretro mode:

- The front end owns the window, sound, gamepads, savestates, and menu; mdemu's settings appear as
  core options.
- The core requests the game's file path and opens cartridges and discs (`.cue`, `.chd`, `.zip`)
  directly without requiring the front end to unpack archives. No files go in the system/BIOS
  folder.
- RetroPad buttons map by position: Y/B/A = Mega Drive A/B/C, X = Y, L/R = X/Z, Select = Mode.
- Battery saves and Mega CD backup RAM live under `mdemu/saves` in the front end's save directory.
- Multi-disc swapping while running is not supported yet.

mdemu is licensed under `GPL-3.0-only`, and so is its libretro/`forge-c` library. Any distribution
of the library, standalone or integrated into a front end, must comply with `GPL-3.0-only`.
