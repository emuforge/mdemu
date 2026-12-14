# Savestates

mdemu supports full-machine savestates between frames across Mega Drive, 32X, Mega CD, and
Mega CD + 32X configurations, exposed through `MegaDrive::save_state` and `MegaDrive::load_state`
(`crates/mdemu-core/src/console.rs`). The standalone app provides ten slots per game (`F2` save,
`F4` load, `F6`/`F7` select slot) with thumbnail pictures and `--state N|FILE` boot support.

## File format and sections

When written to disk by `forge-app`, raw core savestate bytes are wrapped by `forge_state::pack`:

- **Magic:** 8-byte header `EMUFORG\x01`.
- **Envelope section:** `FILE` (version 1) containing the emulator name (`"mdemu"`), game ID
  (FNV-1a hash of the cartridge ROM without copier header, or disc TOC plus boot sector), and an
  FNV-1a checksum of the payload.
- **Core stream:** uncompressed little-endian `forge-state` sections in fixed order.

Core sections written by `MegaDrive::save_state`:

| Order | Tag | Current version | Owning crate | Contents |
|---|---|---|---|---|
| 1 | `CONS` | 1 | `mdemu-core` | Console region (`Region::Americas`, `Japan`, `Europe`) and power-on `ram_fill` pattern |
| 2 | `M68K` | 1 | `md-m68000` | Main 68000 registers (`D0`-`D7`, `A0`-`A7`, USP/SSP, `PC`, `SR`), prefetch/execution state, pending interrupts |
| 3 | `Z80 ` | 1 | `md-z80` | Z80 main/alternate registers, `IX`/`IY`/`SP`/`PC`, `I`/`R`, `IFF1`/`IFF2`, interrupt mode, halt/execution state |
| 4 | `BUS ` | 1 | `mdemu-core` | 68000 64 KiB work RAM, Z80 8 KiB RAM, Z80 busreq/reset/bank registers, VDP (VRAM, CRAM, VSRAM, registers, FIFO/DMA, scanline state), YM2612 FM channels/timers/LFO, SN76489 PSG, audio mixer/filters, cartridge bank registers/SRAM/EEPROM/SVP state, controller ports, cycle counters, TMSS flag |
| 5 | `32X ` | 1 | `mdemu-core` / `md-sh2` | Present only when 32X is attached: Master and Slave SH-2 CPUs (registers, caches, DMA, timers, division unit), 256 KiB SDRAM, 32X VDP framebuffers/registers, PWM audio, FIFO and communication registers |
| 6 | `MCD ` | 2 | `mdemu-core` / `md-m68000` | Present only when Mega CD is attached: `BOOT_ID` revision tag (v2+), sub-CPU 68000, 512 KiB PRG RAM, 256 KiB Word RAM (1M/2M mode), ASIC graphics coprocessor, RF5C164 PCM sound, CD-DA/PCM resamplers and filters, CD controller/drive state, 8 KiB internal backup RAM, optional 128 KiB RAM cartridge, gate-array/communication registers |

Not stored in a savestate: the cartridge ROM image, disc sector data, derived wait-loop caches
(`Waits`, `Z80Waits`), finished RGBA presentation buffers, and app-level extra state (such as
MD+ audio playback position or low-pass filter state, which resets cleanly on load).

## Save and load protocol

### Saving

1. `MegaDrive::save_state` is called at a frame boundary after all lazy subsystems have caught up
   so no deferred work or lookahead state is serialized.
2. `MegaDrive::state` serializes `CONS`, `M68K`, `Z80 `, `BUS `, and optionally `32X ` and/or
   `MCD ` into a `StateIo`.

### Loading

1. `forge_state::check` verifies section framing and checks that the top-level section tag list
   matches the exact attached hardware configuration (`CONS`, `M68K`, `Z80 `, `BUS `, plus `32X `
   and/or `MCD ` only when active).
2. `MegaDrive::load_state` snapshots the current live state before reading so any failure restores
   the running console cleanly without partial mutation.
3. `CONS` verifies matching console region. For Mega CD states, `MCD ` (v2) checks that the
   embedded `BOOT_ID` matches the running build's built-in Mega CD BIOS binary (v1 states lacked
   `BOOT_ID` and are rejected).
4. After reading all sections, `Bus::is_sane` validates synchronization invariants (such as clock
   offsets between CPUs) so malformed or hostile states cannot stall catch-up loops.
5. In `apps/mdemu`, successful load clears the analog audio filter state and autofire counters.

## Versioning and compatibility rules

- Each top-level section carries a `u16` version. Appending fields requires bumping the section's
  version while preserving read support for older versions (except where incompatible, as with
  `MCD ` v1 lacking `BOOT_ID`).
- Layout and corruption tests in `crates/mdemu-core` verify round-trip determinism across Mega
  Drive, 32X, Mega CD, and Mega CD + 32X configurations, and ensure damaged states never panic or
  hang the core.

## Limitations

- **Mega CD BIOS updates invalidate Mega CD savestates:** because the sub-CPU executes code copied
  from mdemu's built-in Mega CD BIOS into PRG RAM, `MCD ` checks `BOOT_ID` and refuses states from
  a different BIOS revision. Battery and backup RAM saves remain compatible across updates.
- **Save RAM rollback:** Cartridge SRAM/EEPROM and Mega CD backup RAM live inside `BUS ` and
  `MCD `, so loading a savestate rolls back in-game save memory to the point of the save.
- **Extras state:** App-level MD+ track playback position is not stored in the core savestate.
