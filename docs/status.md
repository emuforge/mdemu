# Status

What works today, and what does not. `ROADMAP.md` says what comes next.

No game runs yet. The Mega Drive comes first. No 32X or Mega CD game can run until
our own replacement for that console's boot ROMs or BIOS is there.

## What is ported

| Part | State |
|---|---|
| 68000 | Done, apart from what is below. It was compared with the base in SingleStepTests' 317,500 cases: registers, flags, the cycles, each access to the bus in order, and the memory that a case names. They differ only in the 1,267 cases of RESET in user mode. RESET is privileged, and the base does not check that |
| Z80 | Done, apart from what is below. It was compared with the base in SingleStepTests' 1,604,000 cases: registers, flags, the cycles, all of the memory, and each access to memory and ports in order. They differ in all of the 132,000 cases of 132 opcodes, where the port follows the tests: BIT with an index, the opcodes of NEG, RETN and IM that are not documented, and two that do nothing |
| Everything else | Not started |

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

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1 to 9 | everything: no game runs yet |
| 10 | credit for each further part, as it is ported |
