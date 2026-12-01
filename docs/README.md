# mdemu

A Mega Drive / Genesis, Mega CD and 32X emulator core in Rust, part of
[emuforge](https://emuforge.org). It is ported from jgenesis, which
[ATTRIBUTION.md](../ATTRIBUTION.md) credits, with our own code in place of the Mega CD's BIOS and
the 32X's boot ROMs.

**To know what works,** start with [Status](status.md) and [Features](features.md). The
[compatibility pages](https://emuforge.org/emulators/mdemu/compatibility/) say what each game did.

**To know how the system works,** start with [Architecture](architecture.md): up to five
processors, how they run together, and how they talk to each other. Then there is a page for each part:

- [The Mega Drive](hw/mega-drive.md): the 68000 and the Z80, what each one sees, and the controllers
- [The VDP](hw/vdp.md): the picture, DMA, and what changes in the middle of a line
- [Sound](hw/sound.md): the YM2612 and the PSG, and how all five sources are mixed
- [Cartridges](hw/cartridges.md): files, regions, banks, saves, and the SVP, a processor in a cartridge
- [The 32X](hw/32x.md): two SH-2s, and how a 68000 gives them work
- [The Mega CD](hw/mega-cd.md): a second 68000, and the memory that the two hand to each other
- [Discs](hw/discs.md): the way of a sector from a file to the console's memory
- [How the Mega CD BIOS works](mega-cd-bios-internals.md), and [how it was made](mega-cd-bios.md)

**To build it or work on it:**

- [Development](development.md): how to build, check and test it
- [Performance](performance.md): what makes the core do less work, why the result is the same, and
  what was checked

You need your own games. None are here, and no BIOS or other file of the console's maker is needed.
