# Status

What works today, and what does not. `ROADMAP.md` says what comes next.

Mega Drive games run in the core. There is no app to play them with yet. No 32X or
Mega CD game can run until our own replacement for that console's boot ROMs or
BIOS is there.

## What is ported

| Part | State |
|---|---|
| 68000 | Done, apart from what is below. It was compared with the base in SingleStepTests' 317,500 cases: registers, flags, the cycles, each access to the bus in order, and the memory that a case names. They differ only in the 1,267 cases of RESET in user mode. RESET is privileged, and the base does not check that |
| Z80 | Done, apart from what is below. It was compared with the base in SingleStepTests' 1,604,000 cases: registers, flags, the cycles, all of the memory, and each access to memory and ports in order. They differ in all of the 132,000 cases of 132 opcodes, where the port follows the tests: BIT with an index, the opcodes of NEG, RETN and IM that are not documented, and two that do nothing |
| Mega Drive | Done, apart from what is below. Compared with the base in 84 files for 3,000 frames each, with one script of buttons: the 68000's memory is the same after each of the 252,000 frames, and so is each of 50 pictures of every file, but for one in three of them (below). The files have the SVP, EEPROMs, battery memory, banks, two games in one file, and PAL. Two of them may not have run, as their memory hardly changed. What the Z80's and the video memory hold was not compared |
| Savestates | Done. 8,000 damaged ones were tried: 305 were refused, and 7,695 ran without stopping the core. The tests try 600 |
| 32X and Mega CD | Not started |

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

Where the Mega Drive is not as in the base, or not done:

- **Games are not recognised.** The base has lists of games for the region, and for
  those that need a controller with three buttons. Here, settings choose both.
  It also skips a wait in the SVP's program for Virtua Racing. Without that, the
  game takes more time, and one picture of 50 differs in three of its
  versions. Putting it back in a copy made the American one the same.
- **Sound** is mixed at the YM2612's own rate, about 53,267 samples a second, and not
  resampled as in the base. So it is not the same, sample for sample. Sonic 3's was
  only compared roughly: pieces of a quarter of a second have a correlation of 0.93
  to 0.997. It has to be compared better.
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
| 3, 4, 5 | the app, with forge's menu, the button mapping and the settings |
| 6 | keeping saves and savestates in files, which is the app's work |
| 8 | a standard for its speed, and measuring it |
| 9 | the lab, movies, and the public record of what games do |
