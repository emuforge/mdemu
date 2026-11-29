# Status

What works today, and what does not. `ROADMAP.md` says what comes next.

Mega Drive games run, and can be played in the app. No 32X or
Mega CD game can run until our own replacement for that console's boot ROMs or
BIOS is there.

## What is ported

| Part | State |
|---|---|
| 68000 | Done, apart from what is below. It was compared with the base in SingleStepTests' 317,500 cases: registers, flags, the cycles, each access to the bus in order, and the memory that a case names. They differ only in the 1,267 cases of RESET in user mode. RESET is privileged, and the base does not check that |
| Z80 | Done, apart from what is below. It was compared with the base in SingleStepTests' 1,604,000 cases: registers, flags, the cycles, all of the memory, and each access to memory and ports in order. They differ in all of the 132,000 cases of 132 opcodes, where the port follows the tests: BIT with an index, the opcodes of NEG, RETN and IM that are not documented, and two that do nothing |
| Mega Drive | Done, apart from what is below. Compared with the base in 84 files for 3,000 frames each, with one script of buttons: the 68000's memory is the same after each of the 252,000 frames, and so is each of 50 pictures of every file, but for one in three of them (below). The files have the SVP, EEPROMs, battery memory, banks, two games in one file, and PAL. Two of them may not have run, as their memory hardly changed. What the Z80's and the video memory hold was not compared |
| The app | Started, on forge's `standalone`. On a hidden screen, with Sonic 3, real keys were pressed and the pictures looked at: the menu, which stops the game, settings (also kept), regions (after a reset), reset and quit, a new key, full screen (with a double click too), and states, which were loaded after the app was closed. Damaged and empty slots, and a save that does not fit, say so. A person played Sonic 3 and Comix Zone in it, and said that they run well. Not tested: that the press that closes the menu is hidden, that the game follows a new key, a save made in a game, gamepads, how it sounds, speed and Wayland |
| Savestates | Done. 8,000 damaged ones were tried: 305 were refused, and 7,695 ran without stopping the core. The tests try 600 |
| SH-2 | Done, apart from what is below, and not used yet. Compared with the base in 65,536 programs, which start with each opcode and go on with random ones, with interrupts, DMA, the cache and the timers: the registers, each access to the bus and the cycles are the same after each of 5,835,346 steps. Four faults that were put into a copy were all found. Both can be wrong in the same way, as no other tests of it were used |
| The rest of the 32X | Not started |
| Mega CD | Not started |

Open in the 68000, which is the same as the base in these:

- **LINK A7:** 326 cases expect another value on the stack. In the one that was
  looked at, it is the stack pointer from before the instruction, and the base
  has the one after it goes down. The tests are from another emulator, so a
  hardware test has to decide.
- **STOP** (1,230 cases, as many as are in supervisor mode) and **CHK** (107 cases, and
  199 more where only the cycles differ) were not looked into.
- **Address errors:** 55,606 cases end in one. The port is the same as the base in
  them, and neither was compared with what those cases expect.

Open in the Z80. No case is wrong in anything but the flags, or in its cycles:

- **The flags' two bits without a name** (bits 3 and 5) are not emulated, as in the
  base. In 538,106 cases, they are all that is wrong.
- **The other flags** are wrong in 7,880 cases, all of block input and output (INI,
  OUTI and the six like them). The Mega Drive has nothing on the Z80's ports.
- **Interrupt mode 2** is treated as mode 1, as in the base. The cases have no
  interrupts.

Open in the SH-2:

- **Three things stop the base,** and do not stop mdemu: DMA registers at an address
  that is not a multiple of four (they read as 0, and writes do nothing), DMA with a single
  address (it does nothing), and dividing the lowest number by -1 (the highest number, and the
  overflow flag, as for other quotients that do not fit). The first two were seen to stop the
  base in those programs, and the third was read in its code.
- **Not emulated, as in the base:** the free-running timer (its registers can be written), the
  watchdog as more than a timer, SLEEP's low power, interrupts of the division unit, and
  address errors.

Where the Mega Drive is not as in the base, or not done:

- **Games are not recognised.** The base has lists of games for the region, and for
  those that need a controller with three buttons. Here, settings choose both.
  It also skips a wait in the SVP's program for Virtua Racing. Without that, the
  game takes more time, and one picture of 50 differs in three of its
  versions. Putting it back in a copy made the American one the same.
- **Sound** is mixed at the YM2612's own rate, about 53,267 samples a second on an
  NTSC console, and not resampled as in the base. So it is not the same, sample for
  sample. In five games of 50 to 60 seconds, brought to the base's rate, it is as
  loud (within 0.1 %), and stays in time in all but one piece. Each game has 70 to
  89 pieces of half a second, whose median correlation with the base is from 0.967 to 0.996,
  and the lowest is 0.79. What makes the lower ones was not looked into.
- **The YM2612** answers at each of its addresses as a YM3438 does, as in the base.
- **The wait for the YM2612:** the base brings it up to date after each instruction, and
  mdemu once a line and at each access. The results above are with that.
- **Not there:** mice, adapters for more players (and J-Carts), light guns and other
  devices, and cartridges that lock onto another file.
- **The time of the 68000's accesses** within an instruction is not emulated, as in
  the base. Some timing rests on estimates, which the code says.

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1, 2 | emuforge's interface, and the one binary with its modes: forge does not have them yet |
| 3 | everything but standalone mode |
| 4 | the shared button mapping. One mapping is used for all games and gamepads, and both players have the same |
| 5 | rewind, and the interface to settings for front ends |
| 6 | tests of the app's saves and states with many games |
| 8 | a standard for its speed, and measuring it |
| 9 | the lab, movies, the public record of what games do, and the rest of the app's tests |
