# mdemu-lab (the compatibility lab)

Runs games without a window and with nobody looking, to find out what they do.
What it finds is published through
[mdemu-compatibility](https://github.com/emuforge/mdemu-compatibility) and shown
on [emuforge.org](https://emuforge.org/emulators/mdemu/compatibility/). The
[harness](https://github.com/emuforge/harness) runs it. Its library has one folder,
and a sweep can have more of them:

```
./harness library megadrive FOLDER
./harness sweep mdemu --jobs 8 32X-FOLDER MEGA-CD-FOLDER
./harness summary mdemu
./harness pack mdemu
```

```
cargo run --release -p mdemu-lab -- help
cargo test -p mdemu-lab
```

It is [forge](https://github.com/emuforge/forge)'s lab of stepped consoles
(`forge-sweep`), with what that needs to know of the Mega Drive. It has no `unsafe`.

## Which games

`games.tsv` has the releases that it runs, for the Mega Drive, the 32X and the Mega
CD. **A game is known by what is in it, and not by its file's name.** So everyone's
results are about the same releases, and nothing that the
[rules](https://github.com/emuforge/harness/blob/main/guides/rules.md#games) leave
out is run or published. It has hashes and names, and no game data. The names are
as in No-Intro's sets, and in Redump's for discs.

- **A cartridge** is known by the SHA-1 of its data, without what a copier added.
- **A disc** is known by the SHA-1 of where its tracks are and of its first 16
  sectors. That is the same for a cue sheet, a CHD and either in a ZIP. It is also how
  the app tells discs apart. With a ZIP, it can take some seconds.
- **The console is in the id and the name of a title** that is not for the Mega Drive
  by itself: `-32x`, `-mega-cd` and `-mega-cd-32x`. The same name is often there for
  more than one, and these are other games.
- Of a game with several discs, the first is there, as the others do not start by
  themselves.
- A title has one line for each release. Files with the same data are one release.
- To add a release, add its line: `mdemu-lab identify FILE` says what identifies it.
  Check that it was licensed and sold at retail when it was new. A title's id and its
  releases never change once they are published.

The region is what the game says that it is for (`docs/status.md`). So a game for several
regions only runs as for one of them.

## What a run is

Each game runs in a process of its own for 60 of the console's seconds, without
saves. Nothing is pressed until four seconds after the first picture. Then Start, and
A with C, are pressed in turn, as games differ in which of those goes on. In the second
half it holds right and presses A with C, and B. The same build does the same each
time, however many jobs there are, except that a run can end early when the machine is
far too slow.

| Outcome | What happened |
|---|---|
| `running` | it still ran at the end. The game can still be wrong in many ways, or stay on its first screen |
| `boot-error` | it could not be started |
| `fatal` | with the Mega CD, a processor stopped with an exception that the game has no handler for: `exception4` is the 68000's number 4 |
| `crashed`, `hung` | the emulator failed |

A cartridge's game handles exceptions itself, and then it is `running`, even when it
does nothing more.

It measures no speed. **How far a game got is a stage, and each one has its evidence:**

| Stage | What shows it |
|---|---|
| `picture` | it showed a picture. That can be wrong, or only a message |
| `responds` | **the controls change the picture.** Every five seconds, the lab goes on from the same state for one second without buttons, and with each of two. The console always does the same, so whatever differs is what the buttons did. It tries left and right first, then up and down, and then A with C, and Start. Only the dots that are not the same in all runs are compared, and forge decides whether that is a proof. Then the run goes on from that state, as if nothing was measured. It can be in a menu |
| `in-game` | the same **with directions**, and an agent or a person saw that it was measured in the game. A demo that Start ends looks like a game, so the other buttons are no proof of one. The lab keeps that picture as `control.jpg` |
| `playable` | **it was run to its end by a movie, and an agent or a person saw that ending.** Its authors, license and link are in the result, as its license asks for that. It can still have faults. The lab does not play movies back yet |

What was seen is noted with `./harness vouch mdemu FILE --by agent`, before `pack`.
A run that proves nothing can still be of a game that works: it can have been in a demo
or a story, or still loading from its disc.

A folder of `--out` (`local/lab`) has a run's record and its pictures, and nothing of
the file that the game was in. `pack` writes what is to be published: the results,
at most two small pictures of each release, and `titles.json` with the titles that
the database does not have yet. **Results need no pictures.**
