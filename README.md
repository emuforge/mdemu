<p align="center">
  <img src="assets/logo/mdemu-text.svg" alt="mdemu" width="420">
</p>

A Mega Drive / Genesis emulator core in Rust, part of [emuforge](https://emuforge.org).
Mega Drive and 32X games run. The Mega CD comes next (with CUE/BIN and CHD images): its
hardware is there, and its BIOS, which is our own, is started. Space Ace (USA) starts with it.
Then comes it and the 32X together. A game is all you need: mdemu never requires a BIOS or a
boot ROM.

It is early: `docs/status.md` says what works. Each commit to main is a
[pre-release](https://github.com/emuforge/mdemu/releases) with packages for Linux.

- **Documentation:** <https://emuforge.org/emulators/mdemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/mdemu/compatibility/>
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

mdemu builds on the work of others, which `ATTRIBUTION.md` credits. You need your
own games. None are here, and please do not ask for any.

GPL-3.0-only (`COPYING`), as the project that it is ported from is.
