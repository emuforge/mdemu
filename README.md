# mdemu

A Mega Drive / Genesis emulator core in Rust, part of [emuforge](https://emuforge.org).
The Mega Drive comes first, then the 32X, the Mega CD (with CUE/BIN and CHD
images), and both together. A game is all you need: mdemu never requires a BIOS or
a boot ROM.

It has only just been started: `docs/status.md` says what works.

- **Documentation:** <https://emuforge.org/emulators/mdemu/docs/>
- **What games do on it:** <https://emuforge.org/emulators/mdemu/compatibility/>
- **To help,** with an agent or without, start from the
  [harness](https://github.com/emuforge/harness).

mdemu builds on the work of others, which `ATTRIBUTION.md` credits. You need your
own games. None are here, and please do not ask for any.

GPL-3.0-only (`COPYING`), as the project that it is ported from is.
