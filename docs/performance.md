# Performance

mdemu does less work for each frame where that cannot change anything. **What it puts out has to be
the same to the last bit:** memory, the picture, sound and savestates. It is not a trade of accuracy
for speed. No shortcut knows any game, and none needs a special kind of CPU or a setting. It is all
safe Rust, without generated machine code.

## The idea

**Find out when something can next be seen, and do nothing exactly until then.** Before, every part
of the console ran for a moment after each of the 68000's instructions, about 13,000 times a frame.
Now each part says how long it can be left alone. That time can be too early, which only costs time.
**It is never too late.** An access, an interrupt or anything else that could bring it forward
ends it, and it is found again. What is found ahead is not in a savestate.

**Games wait a lot.** The 68000, the Z80, the SH-2s, the Mega CD's sub CPU and the SVP all often run a
short loop until something happens. Each one has its own way to pass these loops without running them.

## Time and the processors

| What is done | Why the result is the same |
|---|---|
| **The VDP gets behind** until it could be seen: an interrupt, the Z80's interrupt line, the end of a picture, or an access. That can be many lines later. With something to copy or write (DMA and its FIFO), it goes step by step as before | With nothing to copy or write, only its events matter, and they come in the same order at the same pixels. A test with random registers and times compares it with small steps, and checks that nothing that can be seen changes before the time that it says |
| **A wait of the 68000 is replayed.** When it goes back in its program, all of it is as it was the last time, and only memory that a write would change was read, the next time around is kept, step by step. Then each step's cycles and what it leaves on its bus come from there | Everything else still happens for each step: memory refresh, stalls, the Z80, and what is beside the console. The 68000 is put at the right step when there is an interrupt, when the VDP takes the bus, or when the Z80 writes to its memory |
| **A Z80 that waits is parked,** and does nothing. Where it is only depends on how long it was parked | It ends with any change that it could see: its interrupt line, its bus and reset lines, and writes to its memory. R is moved on as often as it would be, and a loop that reads or writes R itself is not passed. Its time is brought up to date when the YM2612 needs it. Waits for the YM2612 are run |
| **When both wait,** and nothing else runs beside the console, only cycles are counted until something could be seen | The same sums are done in the same order, with refresh and stalls |
| **The rest of a Z80 instruction is passed at once** | The instruction was run in its first cycle. The others only count down. While the Z80 is held for a DMA, it goes cycle by cycle as before |
| **The 68000 reads its memory and most of the cartridge's program directly** | Nothing else is at these addresses: that is found when the game starts. With a 32X or a Mega CD, and in cartridges with banks, the program is read as before |

A test runs a game that waits in many ways beside a console that takes none of the shortcuts in this
table, apart from the last two, on NTSC and on PAL. The state, the picture and sound are the same in each
frame, and it checks that waits of both processors were passed.

## Drawing

| What is done | Why the result is the same |
|---|---|
| **A dot of a layer is a byte,** with its colour, palette and priority. Cells of both planes are drawn whole, and several at once, and plane A is not drawn where the window is. Sprites are drawn 8 dots at a time, with masks that find collisions | Tests compare planes, the window and sprites with each dot by itself, 20,000 random cases for each, with everything that they leave for later lines. In a savestate, dots are still the three values that they were |
| **Layers are put together with sums of bytes and no branches,** also with shadow and highlight, so the compiler can do several dots at a time. With the debug register and in borders, the exact rule draws each dot | A test compares all 2,097,152 combinations of a sprite's, plane A's and plane B's dot, with one backdrop colour |
| **A line's colours are made again only when they changed** | They are compared with the colour memory for each line. A loaded state cannot leave old ones |
| **A row of a tile is taken apart at once:** 8 dots in one 64-bit number | A test compares random rows, also flipped, with each dot by itself |

## Sound

| What is done | Why the result is the same |
|---|---|
| **The YM2612's samples are made many at once,** channel by channel, mostly at the frame's end. Between changes of the envelopes and the LFO, which are found ahead, only phases and feedback move. A silent channel skips ahead, but for its feedback and its last samples | A write first makes the samples of the channel that it changes. The DAC's and the LFO's values are kept for each sample. Channels with SSG-EG use the exact code. Tests compare it with one sample at a time, with random writes, resets and states, and check that envelopes do not change before the time that is found |
| **The PSG goes from change to change,** and only catches up for a write and at a frame's end. A write by the Z80 comes before the 68000's running instruction has passed, as ever | Only a write changes what it does. A test compares it with each cycle. Another one writes to both chips from the Z80, and compares mixing after each step with mixing once a frame |
| **Sound is mixed once a frame,** with both sides filtered together. So are both sides of the Mega CD's sound | Adding in another order could change the last bits, so sums keep their order. Tests compare it with one sample at a time, and rounding with Rust's own |

## The Mega CD, the SVP and the 32X

| What is done | Why the result is the same |
|---|---|
| **The Mega CD's hardware runs at its next possible event,** and before what could show or change it: accesses, interrupts, resets and savestates. A sub CPU that waits is left where it is. One that does not wait still runs in each step | A wait has the same registers and writes nothing, and what it reads cannot change by itself. A test runs random programs on the sub CPU, with accesses by the console, interrupts, DMA, graphics, resets and states, and compares them with each step |
| **The SVP runs when the 68000 or DMA reaches its memory or registers,** for a savestate, and at least every 16,384 cycles. Its waits are passed. In Virtua Racing, 89% of its instructions were in two loops that wait | Nothing outside changes what it has while it runs on. So when it jumps back with the same registers and wrote nothing, it does the same again. A test compares random programs with each step |
| **Waits of the SH-2s are passed.** A pass may not write, fill a line of the cache or change its order of use, or use what is in the SH7604. Interrupts, resets, DMA and everything that the pass read are looked at again before each run | It is counted as the exact code counts it, with slices and delay slots, so it stops at the same instruction. A communication port is only looked at when the other SH-2 is not behind |
| **Loops that only count are passed too,** up to where a comparison could change or a number could wrap. In Chaotix, more than half of the SH-2 instructions that were left ran in such loops, and in Stellar Assault nearly 9 of 10 | Counters are only added to and compared, and nothing else uses them |
| **An SH-2 remembers the line of its cache that its code is in,** and looks for interrupts after what can change them. The 32X's VDP, PWM and other parts do less in each step | Everything that can change that line makes it forget it. PWM sums keep their order and where they are split, as their last bits depend on both |

Tests compare 25 kinds of SH-2 loops and 150 random programs with running them, with interrupts, DMA, resets and
loaded states.

## What was checked

[Development](development.md#after-a-change-for-speed) has the tools. All of the above together was
compared with the core from before it (`f5fe28a`).

**67 games: 41 for the Mega Drive (one of them with the SVP), 17 for the Mega CD and 9 for the 32X.** All of them ran for 1,500
frames with buttons that look random, and 21 of them also for 3,000 frames with buttons that get into many games.
In all 163,500 frames, **memory, the picture, sound and the state are the same.** The memory is that of
the 68000s and the SH-2s, and the state has everything else, such as the Z80's and the video memory. Then
states were loaded in the middle of the same 88 runs, after something else was run, and all went on the same.

**Not checked in games:** whole games, interlaced pictures, programs that use the VDP's debug register,
other regions than each game's own, and a 32X with a Mega CD. Tests have some of these.

## What was tried and is not here

| What | What happened |
|---|---|
| Going from slot to slot in the VDP while it copies or writes, and counting controllers' timers only while they run | slightly slower, also in Sonic CD, where the VDP is often at that |
| Applying the 68000's writes without moving their lists | slightly slower |
| Letting writes of the same value be part of the 68000's waits | no gain in five games, also where the 68000 hardly waits |
| Link-time optimization over everything, also with `panic = "abort"`, and a build for CPUs with AVX2 | no clear gain. The build for AVX2 was about 1% faster |
| A larger table for the YM2612 | about 0.2% of a frame, for 12.8 KB of the CPU's cache |
| Keeping a line that is drawn from the same things as in the frame before | not built: an estimate of 1 to 4% of a frame, before the work of knowing what changed |
| Letting the 32X fall behind for a fixed time | memory changed in all six games where it was tried. It has to be until the next thing that can be seen |
| Drawing with AVX2 instructions: planes, layers and colours | about 2.5% faster than the plain code in seven games, with everything above, and the output was the same in eight games. The limit that was set before the test was 3%. It needs a crate with `unsafe`, and a second version for other CPUs |

## Looking for more

- **Large changes helped and small ones did not.** Not doing work saved a lot. Making
  each step of the main loop a little cheaper was slower or made no difference.
- **Use games in play,** and look at pictures of what is timed. In a first try, several games were paused.
  Then most of the time is spent waiting, and nothing on the screen changes.
- **Count before you build.** Counts do not depend on what else the computer does, as times do. They
  found the SVP's two loops and the SH-2s' loops that count.
- **Ideas:** a sub CPU that does not wait still runs in each step, and so do the SH-2s. Games whose
  68000 hardly waits, such as Final Fight CD, gain the least from what is here.
