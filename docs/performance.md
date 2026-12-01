# Performance

mdemu does less work for each frame where that cannot change anything. **What it puts out has to be
the same to the last bit:** memory, the picture, sound and savestates. It is not a trade of accuracy
for speed. No shortcut knows any game, and none needs a special kind of CPU or a setting. It is all
safe Rust, without generated machine code.

## What is done

| What is done | Why the result is the same |
|---|---|
| **The layers of a line are put together without branches.** Each dot of sprites and planes is a number that says how far in front it is and which colour it has, and the largest one is seen | The order of the layers is the exact rule's. A test compares all 2,097,152 combinations of a sprite's, plane A's and plane B's dot with it, with and without shadow and highlight, with one backdrop colour. With the VDP's debug register, and in borders, the exact rule draws each dot |
| **A line's colours are made once,** and not for each dot: 64, or 192 with shadow and highlight | Nothing changes the colours while a part of a line is drawn. When something changes in the middle of a line, the rest is drawn again, as before |
| **A row of a tile is taken apart at once:** 8 dots in one 64-bit number. A tile that is all within the line is copied in one piece | A test compares 10,000 rows, also flipped, with each dot by itself. Another one has tiles at all places around the edges |
| **The PSG goes from one sample to the next,** and not through each of its cycles | Nothing happens in the cycles between two samples. A test compares each sample and all that the chip has |
| **The rest of a Z80 instruction is passed at once** | The instruction was run in its first cycle. The others only count down. While the Z80 is held for a DMA, it goes cycle by cycle as before |
| **Nothing is done about the 68000's writes when there are none** | There is nothing to write |

## What was checked

[Development](development.md#after-a-change-for-speed) has the tools. All of the above together was
compared with the core from before it (`f5fe28a`): 21 games (13 for the Mega Drive, one of them with
the SVP, four for the 32X and four for the Mega CD), with 3,000 frames each. **Memory, the picture, sound and the
state are the same in every frame.** The memory is that of the 68000s and the SH-2s. The state has
everything else, such as the Z80's and the video memory. Then states were loaded in the middle of the same
games, after something else was run, and all went on the same. Three of the games ran as on a PAL
console, and one uses shadow and highlight in nearly all of its lines.

**Not checked in games:** interlaced pictures, other regions than each game's own, whole games, and
programs that use the VDP's debug register. The core's own tests have some of these.

## Looking for more

- **Use games in play,** and look at pictures of what is timed. In a first try, several games were paused.
  Then most of the time is spent waiting, and nothing on the screen changes.
- **Count before you build.** Counts do not depend on what else the computer does, as times do.
- **No part takes most of the time on a Mega Drive.** It is shared between drawing, the 68000, the Z80, the two
  sound chips and what is done after each of the 68000's instructions. With a 32X, most of it goes to
  the SH-2s, and with the SVP, to that chip.
- **Letting the 32X fall behind for a fixed time changed memory** in all six games where it was
  tried. It has to be until the next thing that can be seen.
