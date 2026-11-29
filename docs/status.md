# Status

What works today, and what does not. `ROADMAP.md` says what comes next.

No game runs yet. The Mega Drive comes first. No 32X or Mega CD game can run until
our own replacement for that console's boot ROMs or BIOS is there.

## What is ported

| Part | State |
|---|---|
| 68000 | Done, apart from what is below. It was compared with the base in SingleStepTests' 317,500 cases: registers, flags, the cycles, each access to the bus in order, and the memory that a case names. They differ only in the 1,267 cases of RESET in user mode. RESET is privileged, and the base does not check that |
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

## Commandments not kept yet

[What every core has to have](https://github.com/emuforge/harness/blob/main/guides/commandments.md),
and what is missing here. Take a row out when a test shows that it is kept.

| | Missing |
|---|---|
| 1 to 9 | everything: no game runs yet |
| 10 | credit for each further part, as it is ported |
