# How the Mega CD BIOS was made

A Mega CD game needs a BIOS: code in the console that loads the game and that the game calls
for the disc drive, the colours, saves and more. The real one belongs to Sega. **mdemu has its
own, worked out from what games do when they run. No Sega BIOS file was used, and a game is all that a
player needs.**

This page says how that was done, what was found, what each part rests on, and what went wrong on
the way. It is for people who want to check it, go on with it or use the same way for another console.

- The code is in `crates/mdemu-core/src/mega_cd/boot/` (`main.s` for the console and `sub.s` for
  the second processor, the sub CPU).
- The notes at the top of `boot.rs`, one folder up, have every call that mdemu has.
- [Status](status.md) says what works.

> **How this was tested:** all 419 discs in the set were run with the old and new BIOS for 2,500 pictures
> (about 40 seconds) each, with the same simple button presses. **406 show more than 10 different pictures, and 371 did before.**
> 51 are better, and 6 were flagged as worse. Both releases of The Terminator now get to their menu and then
> stop, where they were black. The pictures of the other four were looked at, and nothing that worked is broken in them. Dungeon Master II
> shows the same screens about five seconds later. A picture does not
> say that a game works, and **only Lunar: The Silver Star is known to have been played with it**: the person who played it said that it plays, and that the audio is solid. The [public results](https://emuforge.org/emulators/mdemu/compatibility/) are from a separate
> run of the lab.

## What it rests on, and what it does not

**Used:**

- **Games, from outside:** which BIOS calls they make, what they pass, which registers and
  variables they read and write, and where they wait.
- **What discs have outside their security code,** such as their headers.
- **How the hardware works:** mdemu is a port of jgenesis, which has the Mega CD's hardware, and
  ares was read to see how it handles word RAM and interrupts. Both are free software. Neither one's BIOS files were
  used, and no BIOS code came from them.
- **One thing from another project:** the README of `bgyss/snatcher-port` names the two addresses
  where a disc's programs go. Space Ace runs from them. Its file names, its legal section and some lines with
  their contents hidden were looked at too, and not its BIOS code or its journal. Nothing else from that project is in our BIOS.

**Not used:**

- A BIOS file, or a disassembly of one.
- Sega's own BIOS manual, which is confidential and leaked, or text that rests on it.
- The instructions of a disc's security code. Only its length, a checksum, its calls, where the
  processor was and where it wrote were looked at.
- Code from another replacement BIOS. On 2026-11-30, the README, licence, file names and commit titles of
  `clownmdemu-mcd-boot` were read to answer a question about licences. None of its code was read,
  and nothing from it was used.

**What this does not prove:**

- **This was not a strict clean room.** AI agents did the work with a person. What an agent learned in its
  training cannot be ruled out, and the same agent watched games and wrote the code. The rule was not to
  use names or tables of BIOS calls from memory, and to have something that games do for each part, or to
  call it a guess or a choice of our own.
- **One mistake with logs:** the rule is that logs never have a game's instructions. Two scripts that
  looked for headers printed 64 bytes from one file and 32 from another, and some of that can be
  game code. It was not used or published, and both scripts now check for a header first.

## How something is found

Each thing was found in much the same way:

1. **Start our own BIOS, with calls that do nothing.** A game stops, or waits for something. That
   is the first clue.
2. **Find out where it waits, and for what.** A changed copy of mdemu records both
   processors:
   - their place, registers and flags, but **never the instructions**;
   - each BIOS call, with what was passed;
   - the addresses they read and write, and the values of some hardware registers and of variables
     that belong to the BIOS.
3. **Look for the same thing in other games.** One game can do something unusual. When several games
   pass values of the same kind, that shows what the values are for.
4. **Form an idea that can be wrong,** and change one thing in a private version.
5. **Try the other answers too:** all 256 values of a byte, each of its bits, each slot, or the
   opposite answer. "It works now" is weak, and "only this one of 256 values works" is much stronger.
6. **Compare two runs.** When one answer gets further, find the first place where the two differ. That
   shows what the game tests, and can show that the answer was wrong.
7. **Look at the pictures.** A count of different pictures can look good when the graphics are
   scrambled, and bad when a game waits at a menu. Sound can be noise from a crash.
8. **Run other games,** also ones that worked before. This can show that an idea was wrong.
9. **Write it down** as known, a guess or our own choice, and test it. The tests of what is in mdemu are our
   own programs. Faults are also planted in the boot code, to check that the tests find them.

The BIOS **never recognises a game**. An answer can depend on the console's region, but only where
games show that regions differ.

### How sure each part is

| Word | What it means |
|---|---|
| **Seen** | A game shows it directly: it does the same work itself, sets the variables itself, or checks for that value |
| **Tested** | Other answers were tried, and they did not work, or it fits different games |
| **Guess** | It fits what was seen, but so could something else |
| **Our own** | Games need something here. How we do it, or how long it takes, is our own choice |

These words are about what was seen. They do not say that the real BIOS does the same inside.

## Examples

### A game that sets the variables itself: fades

WonderMega and Alshark call `$390` and then `$38C` eight or nine times, mostly five pictures apart. A colour of
the console has eight levels of each of red, green and blue, so a fade from black takes eight steps.
That was only an idea.

**F1 Circus** never calls `$390`. It sets the BIOS's variables itself, and then calls `$38C`:

| Where | What it writes | What it is for |
|---|---|---|
| `$FFFE46` | `$00` | The first colour |
| `$FFFE47` | `$3F` | How many there are, less one: 64 |
| `$FFFE48` | `$000E` | How dark they still are: `$E`, `$C` and so on to 0, which are eight steps |
| `$FFFE4A` | `$002026FC` | Where the colours are |

Before this, F1 Circus called `$38C` 463 times and stayed black. With it, it calls it **exactly eight times** and
shows its first screen. How it knows that the fade is over was not found. It then calls `$388` every five
pictures, which looked like a fade to black. With the zero flag set when all of the colours are black, it
goes on to its intro. With the opposite answer, it calls `$388` only twice, and shows 72 pictures and not 264.

`$390` takes the same kind of list as the call that loads colours (`$2E4`), which is a guess from the
two games that use it.

### Trying every answer: where commands go

With each picture, the console sends the sub CPU 16 bytes. The sub CPU's program in several games takes them as **four slots**,
each a number and a value. Slot 0 goes to the BIOS call `$5F22`. Slots 1 and 3 go to other parts of
the game, where numbers that are multiples of 4 could be places in a table.

Our `$35C` used slot 0. The first new idea was slot 3, as `$35C` is the last of four calls next to each
other. **That was wrong.** Of the slots, only **slot 1** worked. It took 14 releases past where they had been stuck,
though some of them needed more fixes.

- **`$358` is slot 3:** in Panic! and its Japanese version, Switch, only that slot gave sound.
- **`$350` is slot 0:** Final Fight gives it 3, then `$19` with track `$17`, and then 4. These are
  numbers of `$5F22`: pause, go to a track, and go on. This is from what it passes, as it changed no picture.
- **`$354` could be slot 2.** No game was seen to call it, so this was not added.

### Comparing two runs: a byte of the drive's state

`$81` gives a game the state of the drive. Byte 0 is 0 (stopped), 1 (plays), 5 (paused) or 8 (looks for a place).
What byte 1 is took several steps:

1. Of all 256 values, only **1** started Ground Zero Texas. 1 at all times stopped Snatcher and Fresh Cleaner,
   so it was 1 only while the drive looked for data or played it.
2. Of all 256 values, only **5** started Third World War after `$18`.
3. The Terminator was still black. With 0 it read the disc again and again, and looked better. When
   the two runs were compared, it was seen to be **trying the same read again**, so 0 was wrong.
4. Its console tells its sub CPU to wait for **8**. The sub CPU then sets a flag for 8 and clears it for **1**.

So byte 1 has byte 0's numbers: 8 while the drive looks for data, and 1 while it reads. After
`$18`, it is 5. Both versions of The Terminator then reached their menus, and 22 related releases had
about the same counts as before. **1 in step 1 was right for that game, and not all of the answer.**

### A clock that was out of date

Final Fight's intro is a list of steps, each with a time, and it uses the time of the music in the
track. While the drive looks for a place, it gives no time, so ours still had **51 seconds and 34 sectors** from
the last read. The whole intro was due at once, and ended in black. Clearing both times when the
drive starts to look for a place fixed all four versions.

### Two processors that wait for each other: how a game starts

The sub CPU of Psychic Detective sets its flag to 0, and goes on when the console's flag is 0. Its console clears its own flag until the
sub CPU's is 0. Our BIOS had cleared the console's flag before the game, so the sub CPU did not wait, and the console
did not see its 0.

The first experiment set the flag to other values and showed no change in pictures. **It was a bad experiment,
as the flag was 0 for a moment before that.** With no such moment, both went on to the next problem: the
console waited for word RAM, the memory that the two share. Both fixes together started the
game, and neither did alone. Novastorm needed only the second one.

### A difference between regions

Daihoushinden's sub CPU counts 180 pictures before it does anything. On a **Japanese** console, the call
`$364` therefore has to take longer than that. Waits of 2, 30 and 120 pictures had been tried before, and had led to a note that
said not to try a wait again. **They were all too short.**

The same wait stops some American and European games, such as Robo Aleste, so only a Japanese
console has it. It ends when the sub CPU makes its first BIOS call. That is our own choice, as two Japanese games
otherwise got ahead of their consoles. Dark Wizard (Japan) still needs something else.

Ishii Hisaichi no Daiseikai shows another difference. Its sub CPU reads a byte at `$1F0` and compares it. With `J`
it starts, and with `U`, `E` or 0 it stops.

### A game that shows where a program goes

F1 Circus loads a small program, which sets four registers and goes to `$310`:

| Register | Value | What it is for |
|---|---|---|
| A0 | `$200000` | Where the new program is |
| A1 | `$FF0800` | Where it goes |
| A2 | `$FF0936` | Where it starts |
| D0 | `$5000` | How many bytes there are. The game had read 10 sectors, which are `$5000` bytes |

Copying the program and then going to **A1** did not work. Going to **A2** did. All five
discs of Sega Classics use this call too. They had shown the same scene again and again, and then went into
their games. Bytes and words gave them the same results, so the size in bytes is from F1 Circus.

### It was not a bad copy

Death Bringer's console read from address `$200` on, through nearly all addresses. That first looked like a copy
that had gone wrong. But it had read `$1A4`, where a cartridge's header says where its ROM ends, and added up every
word up to there. Ours had 0 there, so the sum went on for nearly all addresses. With a real end, the game
starts. What it does with the sum is not known.

## What there was first

`boot.rs` has every call, with the games that show it. In short:

| Part | What it does | How it was found |
|---|---|---|
| **Loading a game** | Puts both programs from the disc's first 16 sectors in memory, and starts them | Headers of 566 discs, and what runs. The addresses are from a README (above), and Space Ace runs from them |
| **The sub CPU's program** | `$18` of its header says where its table of entries is: the first returns, the second is the game, and the third is called for level 2 | Seen in many games. What the fourth is for is not known |
| **Where programs start** | The console's at `$FFFF0000`, and the sub CPU's at the start of its sector | The Terminator's loop that clears memory, and Cobra, the only one of 419 discs that needs its sector's start |
| **The console's calls** | The video chip, colours, tiles, DMA, controllers, waiting for a picture, and exchanging messages | What games pass, what they do right after a call, and where they wait |
| **The exchange (`$344`)** | The two processors take turns to send each other 16 bytes | **Seen:** Ishii and Sega Classics do all of it themselves |
| **Waiting for a picture (`$308`)** | Sets bit 1 of `$FFFE26` and waits until it is 0 | **Tested:** each bit, in eight games. Others did not let three of them go on |
| **The drive (`$5F22`)** | Music, pause, seeking, reading, and the state of the drive | Games' waits, and all 256 values for parts of the state |
| **Sectors (`$8A` to `$8D`, `$96`)** | Waits for sectors, sends them and ends that. `$96` does not stop a read | How games call them, such as Dungeon Master II, which still takes a sector after `$96` |
| **Saves (`$5F16`)** | Finds, loads, saves, deletes and formats | What games pass and check. **How files are kept is our own,** so saves from elsewhere cannot be used |
| **The Japanese `$364`** | Waits up to 185 pictures | Daihoushinden. That it ends early, and the number 185, are our own |
| **Level 2** | Reaches the game about 200 cycles late | Earnest Evans' console can otherwise miss its sub CPU's answer. How long it takes is our own |

## What was found on 2026-11-30

**These are newer, and all of them are in mdemu.** Pictures are how many different ones a game showed in a short test run (mostly 2,500
frames, about 40 seconds). Button presses were the same simple ones for most games. **Nobody has played these
games.**

### What the console has

| What | How sure | What showed it |
|---|---|---|
| `$350`, `$35C` and `$358` are slots 0, 1 and 3 | `$35C` and `$358` **tested**; `$350` **seen** in what is passed | Lords of Thunder, Formula One, Panic!, Final Fight and others. Before, mdemu had `$35C` as slot 0 |
| `$310` copies D0 bytes from A0 to A1, and goes to A2 | **Seen**, and A1 as the start was **tested** | F1 Circus: 10 sectors. Sega Classics (5): about 74 pictures to 423-779 |
| `$38C` is a step of a fade from black, with variables from `$FFFE46` on | **Seen** | F1 Circus sets them. It calls this 8 times, and not 463 |
| `$390` sets those variables from a list of colours at A1 | **Guess** | WonderMega and Alshark call it before `$38C`, and WonderMega then shows its background colour |
| `$388` is a step of a fade to black, and the zero flag says that it is done | **Tested** | F1 Circus: 8 pictures to 264 |
| `$FFFDAE` is for saves in a cartridge. Without one, it sets carry and D1 is 0 | **Tested**: with carry clear, Lunar lists three saves that are not there. With D1 as it was, Urusei Yatsura says that the cartridge is not formatted. With 1 or 2, Wing Commander and Shining Force CD nearly stop | Burai: no crash in 2,500 frames, and 67 pictures to 220. 54 of the 419 discs call it |
| `$1A4` is the last address of the BIOS | **Seen**. The number, `$1FFFF`, is **our own** | Death Bringer: 2 pictures to 39 |

### What the sub CPU has

| What | How sure | What showed it |
|---|---|---|
| Byte 1 of the drive's state is 8 while it looks for data, and 1 while it reads | **Seen**, and all values were tried in some games | Both versions of The Terminator: 1 picture to about 200. Both stop later |
| Byte 7 is the track for music, as a plain number, and 0 for data | **Tested** with track 51: the Japanese Lunar: The Silver Star goes there, waits for 51, and stayed at its first screen with two digits (`$51`). 0 for data was **tested** in one game | Tenkafubu: 4 pictures to 136. Lunar: The Silver Star waits for 0 after it has read data. With any of 13 other values that were tried, it is black |
| Both times are cleared when the drive starts to look for a place | **Tested**. What the real one gives then is not known | Final Fight (4): 8 pictures to 939-1472 |
| After `$02`, the state is 0 | **Tested**. That the drive is only paused inside is **our own**: stopping it left out two releases | Three versions of Spider-Man vs. The Kingpin: 6 pictures to 481-494. Lethal Enforcers (6): sound for the first time. Both call it again while the state is 5 |
| `$5F0A` sets the jumps at A0 from the header of a program at A1 | **Tested**: with a table at A1, it stops | Dark Wizard (USA): 2 pictures to 25. Its title is only partly drawn |
| `$5E91` is the disc's last track, as a plain number | **Tested**: Lunar (USA) wants track 15. With 14 there it stops at the memorial, as with 0. With 52, its last track, it goes on. That it is the last track is the simplest reading, and not shown in another way | Lunar: The Silver Star (USA and Japan): music, and the story goes on. 2 frames with sound of 12,000 became about 10,000. Wing Commander (2) has music too |
| Bytes 28 to 31 of the drive's state are the time and mode of the last sector that a game took, from `$8D` on | **Tested**. From `$8B` on, Midnight Raiders (USA) is black | Pitfall (2): 2 pictures to 523 and 775 |
| A sector that just came can only be taken after the next level 4 | That a game's own level 5 cannot have it at once was **tested**. Level 4 is **our own** | Radical Rex: its handler calls ours first, and then took a sector that its main program waited for. With level 5 off it ran too, but Tomcat Alley, Fahrenheit and others need it on |
| `$1F0` has the letter of the region | `J` was **tested**. `U` and `E` as the others' letters are a **guess** | Ishii: 2 pictures to 114, but scrambled |
| `$634` goes to the handler of the decoder's interrupt | **Seen**: the game always uses it, also after ours had moved | Flashback gets further. It is black in 2,500 pictures, and gets into the game in the lab's 60 seconds |
| That interrupt goes on after a read, and the decoder stops writing | **Tested** in one game. How it is done is **our own** | Flashback waits for it |
| The sub CPU cannot write below `$5400` | That it needs protection was **seen**. How much is **our own** | Pitfall reads a sector to address 0, over our BIOS. It no longer crashes there. What made it show pictures is bytes 28 to 31 of the drive's state, above |

### How a game starts

| What | How sure | What showed it |
|---|---|---|
| The console's flag (`$A1200E`) is not 0 | **Tested**: it cannot be 0 in between. Psychic Detective works with all nine values that were tried, but games take its bits as orders (see [mistakes](#mistakes-that-are-worth-knowing)). `$20` is **our own** | Psychic Detective (2): 1 picture to 100 and 218. AX-101 (2) |
| With word RAM as one block, the console has it. It is still in two banks at the start | **Tested** | Novastorm (2): 1 picture to 231 and 364. Psychic Detective needs it and the flag |
| The console starts a little after the sub CPU | Needed with that word RAM. The time, 1,000 rounds of a loop, is **our own**: 50 were too few, and 100 to 20,000 worked | Formula One (2) |

### A change to the hardware, and not the BIOS

When the console sends the sub CPU an interrupt that is turned off, **it is dropped, and not kept for later.** Arslan Senki otherwise waits
forever, and with this it gets to the first turn of a battle (9 pictures to 181). ares does this too. One game and another
emulator are good evidence, and **not proof**. The code says that this is what it rests on. It still needs a
test on a console, or documentation.

## Mistakes that are worth knowing

- **A fix can work and show no new picture,** because the next problem comes right after it. Look at where both processors wait, before and after.
- **An experiment can undo itself.** Psychic Detective's flag was 0 for a moment, and a value that was tried for `$364` was put in the
  stack. Look at what the test does.
- **Too short a wait is no answer.** It only says something about that length. A wrong note can then stop others from trying again.
- **Something that runs for longer can be worse.** The Terminator read the disc again and again, and that was the same read that failed each time.
- **Sound can be noise.** Pitfall's frames with sound were most likely from a crash: they went away when it no longer overwrote our BIOS.
- **A picture that changes does not say that a game can be played.** Lunar: The Silver Star had changing pictures, and the list of what is wrong had only its missing sound.
  A player found that it stops at its first scene. It waited for music that had never started.
- **The first explanation can be a real fault, and not the one.** Lunar's list of saves that are not there was one, and looked like the reason why it stopped. It was not.
- **Look at which interrupt code is in.** The change for Radical Rex was first written down as level 2. It is in the handler of level 4. Two planted faults
  that were not found showed that.
- **One game is not all games.** Sending level 2 before every game's handler started three games and broke about 25 others.
- **A button press can look like a difference.** Scripts paused Lords of Thunder and Cadillacs and Dinosaurs. When a result is strange, run it with no buttons pressed.
- **Some games change with small differences in time,** such as Aisle Lord and Seirei Shinseiki. One better or worse result is not enough there.
- **Test all games before a push.** The private version was made with games that did not work. When all 419 discs were run, AX-101 was black, because 2 had been
  chosen for the console's flag, where all values were right for the first game. 4 was right for both, and Cosmic Fantasy Stories was
  black with it. 8, `$10` and `$20` were right for all three, so all 419 discs were run with each. 8 made 58 discs worse than 4 had, `$10` made 10
  worse, and `$20` none. **A few games would not have shown this.** Lunar: The Silver Star was black too. Its wait for byte 7
  had been right with the old BIOS **by accident**, as both numbers were 0. These were fixed without recognising any game.
- **Fewer pictures can be better.** Night Trap showed 498 different pictures before and 297 after. Static counts as a different picture each
  time, and the pictures show that there is less static now and that its clock gets further.
- **The same screens can come later.** Dungeon Master II shows the same screens, about 300 pictures (5 seconds) later
  since the console has word RAM at the start. Why is not known.
- **A failed build leaves the old program.** A test of a new version that did not build tests the old one.

## What is not known

Of 46 releases that showed 10 pictures or fewer with the old BIOS, **35 show more now, and 11 do not.** More pictures do
not mean that a game works: some of the 35 have scrambled or missing graphics, go black or stop. What is known to be wrong with a game is on its
page in the [public results](https://emuforge.org/emulators/mdemu/compatibility/).

Still open:

- **Games:** Microcosm (3), Links (2), Dark Wizard (Japan) and WonderMega. Flashback and Dragon's Lair (Japan) show
  almost nothing in these short runs, and get into the game in longer runs of the lab.
  Slam City (USA) and Surgical Strike (Brazil) are also open. Their headers do not say that they need a 32X, so this
  may not be the BIOS.
- **Calls of the console that do nothing yet:** `$2A0` to `$2AC`, `$2F4`, `$30C`, `$340`, `$378` and `$394` are called by games
  that were looked at. `$2F4` could have to do with sprites, as WonderMega gives it a place just before its colours.
- **Of the sub CPU:** the rest of the drive's state, how `$83` gives its answer, what `$82` gives, and some of the numbers of `$5F22`.
- **Saves in a cartridge:** there is none yet. Aoki Ookami starts without one when C is pressed. When it goes back to the console's menu instead, it is black, as our BIOS has no menu.
- **Times:** how long real calls take. Ours are choices that let games work.
- **The real BIOS:** nothing here was compared with one. A game that works shows that our answer was good enough for what it
  did, and not that the real one is the same.

## How to check this, or go on with it

- **Change one thing at a time,** and say what would show that the idea is wrong. Then try other answers.
- **Use games that you have.** Say which release and region, what was run, and for how long. Never say that a game is playable unless a person played it.
- **Never use a BIOS file, a disassembly of one, or leaked documents for this.** Do not ask for them, offer them or link to them.
- **Never publish a game's code, or a trace with its instructions.** Places, registers, calls and counts are enough.
- **Never make an answer depend on which game it is.** It can depend on the region when games show that.
- **Write down guesses as guesses.** Add a test to `mega_cd/tests.rs`, and plant a fault to see that the test finds it.
- **Update `boot.rs` and this page together.** A changed finding has to say what it was before and why it changed.
- After a change to the boot code, run `tools/boot.sh` and then `tools/check.sh`.

The tools that recorded the games, and the pictures, are not published: they were made for one person's games and
machine. What was found is here and in `boot.rs`, so that it can be checked with other tools.
