# Roadmap

Where mdemu is going. `docs/status.md` says where it is.

1. **The Mega Drive,** from the inside out, each part compared with the base: the
   68000, the Z80, the bus and cartridges, the VDP, the sound chips and the
   controllers. Then the interface for cores, savestates, the app and its menu.
   The bus and the clocks leave room for what comes next.
2. **The rest of the Mega Drive:** PAL, every cartridge type and controller that
   games use, movies, the lab, and the first results.
3. **The 32X:** the SH-2s, its VDP and PWM sound. **Our own replacement for its boot
   ROMs.**
4. **The Mega CD:** its 68000, graphics, sound and drive, and backup memory. CUE/BIN
   and CHD images are read by a shared part in forge that knows no console. **Our
   own replacement for its BIOS,** with the routines that games call.
5. **The Mega CD and the 32X together.**
6. **One binary,** with forge's modes, and the rest of the base
   (`docs/features.md`).
7. **Speed** on modest hardware, against the standard in this repository.
8. **More platforms.**

It is complete when it keeps all of
[the commandments](https://github.com/emuforge/harness/blob/main/guides/commandments.md).
`docs/status.md` lists those it does not keep yet.
