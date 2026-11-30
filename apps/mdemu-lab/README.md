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
| `running` | it still ran at the end. That is all it says: the game can be wrong in many ways, or stay on its first screen |
| `boot-error` | it could not be started |
| `fatal` | with the Mega CD, a processor stopped with an exception that the game has no handler for: `exception4` is the 68000's number 4 |
| `crashed`, `hung` | the emulator failed |

A cartridge's game handles exceptions itself, and then it is `running`, even when it
does nothing more.

**No run says that a game can be played.** With nobody looking, it never says more
than that there was a picture. A picture can also be wrong, or only a message. It
measures no speed.

A folder of `--out` (`local/lab`) has a run's record and its pictures, and nothing of
the file that the game was in. `pack` writes what is to be published: the results,
at most two small pictures of each release, and `titles.json` with the titles that
the database does not have yet. **Results need no pictures.**
