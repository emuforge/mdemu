# The hardware

How the Sega Mega Drive / Genesis, the 32X, and the Mega CD / Sega CD work, what each processor
sees, and how mdemu models them. Start with [Architecture](../architecture.md) for the crate
layout, clocks, stepping order, and lazy catch-up across up to five processors.

## Subsystems and formats

| Page | Covers |
|---|---|
| [The Mega Drive](mega-drive.md) | Main Motorola 68000 and Zilog Z80 CPUs, memory maps, Z80 bus request and bank switching, and 3-/6-button controllers |
| [The VDP](vdp.md) | Yamaha YM7101 VDP, planes, sprites, shadow/highlight, H32/H40, interlace, DMA, and mid-scanline changes |
| [Sound](sound.md) | YM2612 / YM3438 FM synthesizer, SN76489 PSG, 32X PWM, Mega CD PCM and CD-DA, and per-frame mixing |
| [Cartridges](cartridges.md) | Cartridge file formats, header region detection, bank switching, SRAM/EEPROM saves, lock-on, and the SVP coprocessor |
| [The 32X](32x.md) | Dual Hitachi SH-2 CPUs, SDRAM, 32X VDP overlay, PWM audio, 68000-to-SH-2 communication, and our built-in boot code |
| [The Mega CD](mega-cd.md) | Sub 68000 CPU, PRG RAM, 1M/2M Word RAM handoff, ASIC graphics coprocessor, RF5C164 PCM, CD controller/drive, and backup RAM |
| [Discs](discs.md) | CUE/BIN and CHD disc reading, sector layout, and a sector's path from image file to console memory |

## Built-in Mega CD BIOS

- [How the Mega CD BIOS works](../mega-cd-bios-internals.md): memory layout, boot sequence,
  interrupt vectors, main/sub CPU jump tables, drive commands, CD-DA, and backup RAM formatting.
- [How the Mega CD BIOS was made](../mega-cd-bios.md): sources, compression formats, boundary
  observations, and verification history.
