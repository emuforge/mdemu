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
- **What is ported:** nothing yet.
- **What is never ported:** the files `sh2_master_boot_rom.bin`,
  `sh2_slave_boot_rom.bin` and `m68k_vectors.bin` in `backend/s32x-core/src`. They are
  the console's and not the project's.

Its license is in `licenses/jgenesis-LICENSE`.

## Others

None of these is used yet.

- **ares,** <https://github.com/ares-emulator/ares>, ISC, at
  `1875ec6ec4942e162b1ac84ed482dc8d960ed69f`: a second reference. What is ported from
  it is named here first, with its notice in `licenses/`.
