<p align="center">
  <img src="assets/logo/mdemu-text.svg" alt="mdemu" width="420">
</p>

A Mega Drive / Genesis emulator core in Rust, part of [emuforge](https://emuforge.org).
Mega Drive and 32X games run. So do many Mega CD games (from CUE/BIN and CHD images, also in a
ZIP), with a BIOS of our own that is still being made, and others do not yet. Discs that say
that they need a 32X too have one. A game is all you need: mdemu never requires a BIOS or a
boot ROM.

It is early: `docs/status.md` says what works. Each commit to main is a
[pre-release](https://github.com/emuforge/mdemu/releases) with packages for Linux,
macOS (universal), Windows, Android, iOS, and WebAssembly.

- **Documentation:** <https://emuforge.org/emulators/mdemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/mdemu/compatibility/>
- **All-in-one app:** [emuforge](https://emuforge.org/frontend/) runs mdemu and every other emuforge core on Linux, macOS, Windows, Android, and iOS.
- **Self-hosted library:** [emuserver](https://emuforge.org/server/) serves your games in any browser, streams from your server (including on-demand disc streaming for Mega CD), and syncs saves with the emuforge app.
- **In the browser:** [wasmemu](https://emuforge.org/web/) embeds WebAssembly emuforge cores on websites and web apps via hosted `stable` and `nightly` channels at `wasmemu.emuforge.org`.
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

mdemu builds on the work of others, which `ATTRIBUTION.md` credits. You need your
own games. None are here, and please do not ask for any.

GPL-3.0-only (`COPYING`), as the project that it is ported from is.
