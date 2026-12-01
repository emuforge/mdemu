# Development

You need the Rust toolchain that `rust-toolchain.toml` names.

```
cargo build --release
cargo test --workspace
tools/check.sh          # everything CI runs; before every push
```

`tools/check.sh` also needs two tools:

```
cargo install --locked cargo-deny
cargo install --locked --git https://github.com/emuforge/forge forge-docs
```

On Linux, the app also needs `libasound2-dev` and `libudev-dev`. To play a game:

```
cargo run --release -p mdemu -- GAME
```

## After a change for speed

A change for speed may not change anything that games do.
[The playbook](https://github.com/emuforge/harness/blob/main/guides/playbooks/optimize.md) says how
to find and check one. `mdemu-dev` (`apps/mdemu-dev`) runs the core without a window, and forge's
[`tools/builds.py`](https://github.com/emuforge/forge/blob/main/tools/builds.py) compares two
builds of it frame by frame, or times them. Without arguments, `mdemu-dev` says what it can do.

```
cargo build --release -p mdemu-dev          # the old commit: keep a copy as OLD
cargo build --release -p mdemu-dev          # the new one: keep a copy as NEW

../forge/tools/builds.py cases games.json --games GAMES --end .zip -- --plays 3600
../forge/tools/builds.py compare OLD NEW games.json --out results.jsonl
../forge/tools/builds.py reload NEW games.json
../forge/tools/builds.py times OLD NEW games.json --quiet
```

- **Use a few games of each kind:** Mega Drive, with the SVP, 32X and Mega CD, in H32 and H40,
  with shadow and highlight, interlaced, and PAL. Each case is in the JSON with its own options.
- **Run games without buttons too** (`--idle`), and look at pictures. The other buttons go past intros.
  Final Fight CD's intro was black, and no comparison with buttons had shown it. The same output in two builds
  does not say that it is right.
- **Look at pictures of what is timed** (`mdemu-dev shot`). The buttons can leave a game paused,
  and then most of its time is spent waiting. `--start` can end that, and `--skip` leaves
  the menus out of the time.
- The core always makes its picture and sound, so there is no `core` command or `--headless`.
- Keep it to a minute or two, and keep the lists and results outside of every repository, as they
  have names of your games in them.

## This documentation

It is the Markdown in `docs/`, and emuforge.org makes the pages. The harness says
[how it is written](https://github.com/emuforge/harness/blob/main/guides/documentation.md).
