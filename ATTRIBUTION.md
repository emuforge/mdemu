# Attribution

mdemu is a port, and so a derived work, of the project below. Its authors did the
research that this emulator rests on. They have no part in mdemu: please report
its problems here, and not to them.

## The base

- **Project:** jgenesis, <https://github.com/jsgroth/jgenesis>
- **Authors:** jsgroth, and the others in its history.
- **License:** GPL-3.0. Its README says "All code in this repository is licensed
  under the GNU General Public License v3.0 unless explicitly stated otherwise at
  the top of the file". It does not say "or later", so mdemu is GPL-3.0-only. Read
  on 2026-11-29: the README, `LICENSE`, and a search of the crates for these
  consoles for other licenses and copyrights, which found none. Each file is
  read again when it is ported.
- **Commit:** `c00da91eaf406d7bef8775a498646b2e2db51d6c` (2026-11-23)
- **What is ported:**
  - the 68000 (`crates/md-m68000`), from `cpu/m68000-emu`, without its debugger,
    disassembler and log;
  - the Z80 (`crates/md-z80`), from `cpu/z80-emu`, in the same way;
  - the SH-2 (`crates/md-sh2`), from `cpu/sh2-emu`, in the same way, with its tests of
    division. Its table of opcodes is mdemu's own;
  - the VDP (`vdp.rs` and `vdp/`), YM2612 (`ym2612.rs` and `ym2612/`), cartridges with
    their EEPROMs and the SVP (`cartridge.rs`, `cartridge/`, `svp.rs` and `svp/`)
    and memory (`memory.rs`), all in `crates/mdemu-core/src`, from
    `backend/genesis-components`, with its tests of the VDP and the EEPROMs;
  - the PSG (`psg.rs`), from `backend/ti-sn76489`, as this console has it;
  - the bus, its timing, controllers and how the console runs (`bus.rs`, `timing.rs`,
    `input.rs` and `console.rs`), from `backend/genesis-core`;
  - the 32X (`s32x.rs` and `s32x/`: its registers, VDP, PWM sound and memory), from
    `backend/s32x-core`, and how it is joined to the console, from `backend/genesis-core`.
    Its bus is mdemu's own, and its boot code (`s32x/boot.rs`) is not from there;
  - the Mega CD (`mega_cd.rs` and `mega_cd/`: its bus, word RAM, graphics, PCM sound,
    decoder, drive and memory for saves), from `backend/segacd-core`, with its tests of
    word RAM and graphics, and what is on a disc outside its tracks, from `common/cdrom`.
    How its sound is brought to the mixer is mdemu's own, and so is its boot code
    (`mega_cd/boot.rs` and `mega_cd/boot/`), which says what it rests on;
  - how loud the PSG, the PWM and the Mega CD's sound are and the frequencies of the filters (`sound.rs`), from
    `backend/genesis-core`. The mixer itself is mdemu's own;
  - reading bits and bytes (`crates/md-bits`), from
    `common/jgenesis-common/src/num.rs`.
- **What is never ported:** the files `sh2_master_boot_rom.bin`,
  `sh2_slave_boot_rom.bin` and `m68k_vectors.bin` in `backend/s32x-core/src`. They are
  the console's and not the project's.

Its license is in `licenses/jgenesis-LICENSE`.

Its sources name others' research that its code rests on: the gendev.spritesmind.net
forum (with its list of EEPROM games), Kabuto's notes on plutiedev.com, and notaz's
and Tasco Deluxe's documentation of the SVP. The comments in the code say where.

## The 32X's boot code

It is mdemu's own. It rests on public documentation, and on what games' own code after the
first $800 bytes calls, and on what games read and write when they run:

- [WLA-DX's documentation](https://wla-dx.readthedocs.io/en/latest/sega32x.html) of 32X
  cartridges, and [32XDK's wiki](https://github.com/viciious/32XDK/wiki), read on 2026-11-29.
  Search results of developers' posts on gendev.spritesmind.net also helped. The posts
  themselves could not be read.
- Comments in the base's code, which say that games rely on the cache, and that the maker's code
  in cartridges is in the console's ROM too. So that code was not disassembled either.

The console's ROMs were not used, and nor was a disassembly of them.

## The Mega CD's boot code

It is mdemu's own, and `docs/mega-cd-bios.md` says what each part rests on. Two of its calls unpack formats that
Sega Retro's contributors have researched and described. The unpackers are our own code, from facts in the written
descriptions, read on 2026-12-01. Nothing else of the pages was used, such as the code of a game that one of them shows:

- ["Nemesis compression"](https://segaretro.org/Nemesis_compression), revision 1172198, by the contributors to Sega Retro,
  under [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), as its footer says. It says that the format is named
  after Nemesis, who first wrote a program that unpacks it.
- ["Enigma compression"](https://segaretro.org/Enigma_compression), revision 375031, by the contributors to Sega Retro. Its
  license was not read, and none of its text or its example is here.

Some of its calls are checked against Sega's BIOS, run from dumps of a developer's own console and watched only
where it meets the game ([how](docs/development.md#watching-the-original); the harness's
[rules](https://github.com/emuforge/harness/blob/main/guides/firmware.md)). It was never disassembled, none of its
bytes are in this repository, and each part that rests on watching it says so in `boot.rs` and `boot/main.s`, with
the disc that showed it. What that cannot rule out: a routine that does the same as Sega's where it meets the game
can be written in the same way, and an agent that wrote it may have known of Sega's from its training. Only the
SHA-1s of the dumps that the tool knows are here, as facts, with the names that the list of BIOS files on
[libretro's page for Genesis Plus GX](https://docs.libretro.com/library/genesis_plus_gx/) gives files with the same
MD5s.

## Others

- **forge,** emuforge's shared parts, for the app, its menu and savestates:
  <https://github.com/emuforge/forge>, MPL-2.0. The menu's font is from
  `font8x8` by Daniel Hepper, in the public domain.
- **The `pulseaudio` crate** by Colin Marc, MIT, makes and reads the messages for
  PulseAudio and PipeWire, in forge's sound on Linux:
  <https://github.com/colinmarc/pulseaudio-rs>.
- **The gamepad mappings** that `gilrs` has are from the SDL game controller
  database.
- This software is based in part on the work of the Independent JPEG Group
  (through the `jpeg-encoder` crate, which writes screenshots).
- **No-Intro,** <https://no-intro.org>, and **Redump,** <http://redump.org>: the names of the
  releases in the lab's list (`apps/mdemu-lab/games.tsv`) are as in their sets, No-Intro's
  for cartridges and Redump's for discs. The hashes are of a person's own files. Nothing else
  of them is used.
- **SingleStepTests' 68000 tests,** <https://github.com/SingleStepTests/m68000>, MIT, at
  `64b253116a3de04aaac4346c43680960dc9b67e5`, made with MAME's 68000. They are used
  to test the port, and are not in this repository.

- **SingleStepTests' Z80 tests,** <https://github.com/SingleStepTests/z80>, MIT, at
  `ebe1875d48f374bcfd4b505d8eb8ee751568b5f7`, in the same way.

This one is a second reference:

- **ares,** <https://github.com/ares-emulator/ares>, ISC, at
  `1875ec6ec4942e162b1ac84ed482dc8d960ed69f`. It was read to see how it handles the Mega
  CD's word RAM and interrupts, what the drive does when it is told to play during a seek, the end of music before data,
  the 32X's FIFO when a transfer is turned off, and the VDP's window in the second interlaced
  mode. `docs/status.md` says where mdemu does as ares does. It is part of what one rule rests on: an interrupt
  of the sub CPU that is turned off is dropped (`crates/mdemu-core/src/mega_cd/bus.rs`,
  `docs/mega-cd-bios.md`). What is ported from it is named here first, with its notice in
  `licenses/`.
