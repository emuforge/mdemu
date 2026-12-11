#!/usr/bin/env python3
"""Finds out what Mega CD games want from the BIOS, from outside: what they read, where they wait and
which calls they make, and what happens with other values. docs/development.md has the steps.

    tools/bios.py log BUILD CASES OUT.jsonl [--jobs N] -- TRACE-OPTIONS...
    tools/bios.py show OUT.jsonl [NAME...]
    tools/bios.py try BUILD CASES NAME --read WHO:PLACE:ADDRESS[,...] --at N,N... [--values VALUES] [--jobs N]

BUILD is `mdemu-dev` with `--features trace`. CASES is a list as forge's `builds.py cases` makes it:
{"name": NAME, "args": [GAME, "--idle", "3600"]}. Games are only read. OUT has names of games in it, so
keep it outside of every repository. **It has places, addresses and registers, and no
instructions. Nothing is read from a game's memory for it, but a register can hold some of a game's
data:** delete a log that has more than what a call gets, and publish none. Keep it like this: our BIOS is worked out from outside
(docs/mega-cd-bios.md). No BIOS file is used, and none is looked for.

`log` runs each game with `mdemu-dev trace`, and passes it TRACE-OPTIONS: --bios-reads,
--repeats A-B (frames) and --calls A-B.

`show` says which addresses are read and which calls are made, and by how many games. With NAMEs, it has
all that was found for games whose names have one of them. It leaves out reads of the sub CPU's stack
and, as nearly all games read it, the drive's state. `log` keeps them.

`try` gives one place of one game other values at one address, and groups what happens: where the
game stops, and the pictures after the frames --at. VALUES is `byte` (the 256 values, the same in
both bytes of the word), `word` (the default: the 256 of each byte with 0 in the other, each bit and a
few more) or a list in hex, with commas. With several addresses, all get the same value.
**It refuses a test when a value was never read,** as that looks just like a value that does not matter.
Take the place from the log of that very release: others have it somewhere else.

A value that lets a game go on is a clue, and no fix. Find out why, change the BIOS for all games
without recognising one, look at the pictures, and run other games before and after.
"""

import argparse
import collections
import json
import os
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REFUSED = 3
# The sub CPU's stack ends where the drive's state starts. Games' stacks were not seen below this
STACK_AND_STATE = range(0x5A00, 0x5EA0)


def trace(build, args, options, limit=900):
    """Runs a game. Its status, what was found, and what it said when it went wrong."""
    line = [build, "trace", *args, *options]
    if os.name != "nt":
        line = ["nice", "-n", "19", *line]
    try:
        done = subprocess.run(line, capture_output=True, text=True, timeout=limit, check=False)
    except subprocess.TimeoutExpired:
        return "too long", [], ""
    return done.returncode, [json.loads(found) for found in done.stdout.splitlines()], done.stderr.strip()


def log(options):
    """Logs all games, and says whether all of them ended well."""
    cases = json.loads(options.cases.read_text(encoding="utf-8"))
    work = lambda case: trace(options.build, case["args"], options.options)
    wrong = 0
    with ThreadPoolExecutor(options.jobs) as pool, open(options.out, "w", encoding="utf-8") as out:
        for case, (status, found, error) in zip(cases, pool.map(work, cases)):
            out.write(json.dumps({"name": case["name"], "status": status, "found": found}) + "\n")
            if status not in (0, REFUSED):
                wrong += 1
                print(f"WRONG: {case['name']}: {status} {error[-300:]}")
    print(f"{len(cases)} cases, {wrong} wrong")
    return bool(cases) and not wrong


def is_left_out(found):
    """Whether it is a read of the stack or the drive's state."""
    return found.get("bios") in ("sub", "window") and int(found["address"], 16) in STACK_AND_STATE


def show_game(game):
    """All that was found for a game."""
    print(f"{game['name']} (status {game['status']})")
    reads = collections.defaultdict(list)
    for found in game["found"]:
        if "bios" in found and not is_left_out(found):
            reads[found["bios"], found["place"]].append(found)
        elif "repeat" in found:
            print(
                f"  {found['repeat']} {found['place']} reads {found['address']} {found['count']} times, "
                f"frames {found['first']}-{found['last']}"
            )
        elif "call" in found:
            print(
                f"  frame {found['frame']}: {found['cpu']} calls ${found['call']} from {found['place']}, "
                f"D0-D2 {' '.join(found['d'])}, A0-A2 {' '.join(found['a'])}"
            )
        elif "stopped" in found:
            print(f"  stopped in frame {found['stopped']}: {found['cpu']}, exception {found['exception']}")
    for (who, place), all_found in reads.items():
        first, last = min(f["first"] for f in all_found), max(f["last"] for f in all_found)
        addresses = [f["address"].lstrip("0") or "0" for f in all_found]
        more = f" and {len(addresses) - 8} more up to {addresses[-1]}" if len(addresses) > 8 else ""
        times = sum(f["count"] for f in all_found)
        print(f"  BIOS: {who} {place}, {times} times, frames {first}-{last}: {' '.join(addresses[:8])}{more}")


def ranges(reads):
    """Words one after another that the same games read, as one. A game can read all of the BIOS."""
    found = []
    for (who, address), names in sorted(reads.items()):
        if found and found[-1][0] == who and found[-1][2] + 2 == address and found[-1][3] == names:
            found[-1][2] = address
        else:
            found.append([who, address, address, names])
    return found


def show(options):
    """Says what was found, in all games or in some."""
    games = [json.loads(line) for line in options.log.read_text(encoding="utf-8").splitlines()]
    if options.names:
        chosen = [game for game in games if any(name.lower() in game["name"].lower() for name in options.names)]
        for game in chosen:
            show_game(game)
        return bool(chosen)
    reads, calls = collections.defaultdict(set), collections.defaultdict(set)
    for game in games:
        for found in game["found"]:
            if "bios" in found and not is_left_out(found):
                # Bytes and words of the same place count together
                reads[found["bios"], int(found["address"], 16) & ~1].add(game["name"])
            elif "call" in found:
                number = f" with {found['d'][0]}" if found["cpu"] == "sub" and found["call"] != "5F10" else ""
                calls[found["cpu"], f"${found['call']}{number}"].add(game["name"])
    print(f"{len(games)} games")
    for who, first, last, names in ranges(reads):
        addresses = f"{first:05X}" if first == last else f"{first:05X} to {last:05X}"
        print(f"BIOS: {who} {addresses}: {len(names)} games, such as {min(names)}")
    for (cpu, call), names in sorted(calls.items()):
        print(f"call: {cpu} {call}: {len(names)} games, such as {min(names)}")
    return True


def values_of(text):
    """The words to try."""
    if text == "byte":
        return [value << 8 | value for value in range(256)]
    if text == "word":
        each = {value << shift for value in range(256) for shift in (0, 8)}
        return sorted(each | {0xFFFF, 0x7FFF, 0x8001, 0x5555, 0xAAAA, 0x1234})
    values = [int(value, 16) for value in text.split(",")]
    if not all(0 <= value <= 0xFFFF for value in values):
        raise ValueError
    return values


def outcome(status, found, error):
    """What can be seen of a run: where it stopped, and its pictures."""
    if status != 0:
        sys.exit(f"it went wrong: {status} {error[-300:]}")
    said = []
    for line in found:
        if "stopped" in line:
            said.append(f"stops in frame {line['stopped']} ({line['cpu']}, exception {line['exception']})")
        elif "picture" in line:
            said.append(f"{line['picture']}:{'plain' if line['plain'] else line['hash'][:6]}")
    return " ".join(said)


def try_values(options):
    """Tries the values, and says whether one changed anything."""
    cases = {case["name"]: case for case in json.loads(options.cases.read_text(encoding="utf-8"))}
    if options.name not in cases:
        sys.exit(f"there is no case {options.name}")
    args, at = cases[options.name]["args"], ["--at", options.at]
    reads = options.read.split(",")

    def one(value):
        given = [] if value is None else ["--value", ",".join(f"{read}={value:04X}" for read in reads)]
        status, found, error = trace(options.build, args, [*at, *given])
        used = next((line["used"] for line in found if "used" in line), None)
        if status == 0 and value is not None and (not used or 0 in used):
            return None
        return outcome(status, found, error)

    values = options.values
    with ThreadPoolExecutor(options.jobs) as pool:
        normal, again, *results = pool.map(one, [None, None, *values])
    if normal != again:
        sys.exit("two normal runs are not the same, so this shows nothing")
    unread = [value for value, result in zip(values, results) if result is None]
    if unread:
        sys.exit(
            f"this test shows nothing: with {len(unread)} of {len(values)} values, such as {unread[0]:04X}, "
            "a value was never read. Is the place from the log of this very release?"
        )
    groups = collections.defaultdict(list)
    for value, result in zip(values, results):
        groups[result].append(value)
    print(f"normal: {normal}")
    for result, group in sorted(groups.items(), key=lambda item: -len(item[1])):
        some = " ".join(f"{value:04X}" for value in group[:8]) + (" ..." if len(group) > 8 else "")
        what = "the same" if result == normal else "ANOTHER"
        print(f"{what}, {len(group)} of {len(values)} values ({some}): {result}")
    return any(result != normal for result in groups)


def main(arguments):
    # What is after -- is for mdemu-dev
    at = arguments.index("--") if "--" in arguments else len(arguments)
    arguments, passed = arguments[:at], arguments[at + 1 :]
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    jobs = max(1, (os.cpu_count() or 2) // 2)
    logs = commands.add_parser("log")
    logs.add_argument("build")
    logs.add_argument("cases", type=Path)
    logs.add_argument("out", type=Path)
    logs.add_argument("--jobs", type=int, default=jobs)
    logs.set_defaults(work=log)
    shows = commands.add_parser("show")
    shows.add_argument("log", type=Path)
    shows.add_argument("names", nargs="*")
    shows.set_defaults(work=show)
    tries = commands.add_parser("try")
    tries.add_argument("build")
    tries.add_argument("cases", type=Path)
    tries.add_argument("name")
    tries.add_argument("--read", required=True)
    tries.add_argument("--at", required=True)
    tries.add_argument("--values", type=values_of, default="word")
    tries.add_argument("--jobs", type=int, default=jobs)
    tries.set_defaults(work=try_values)
    options = parser.parse_args(arguments)
    if passed and options.command != "log":
        parser.error("only log takes options for mdemu-dev")
    if options.command == "log" and not passed:
        parser.error("log needs options for mdemu-dev after --, such as -- --bios-reads")
    options.options = passed
    return options.work(options)


if __name__ == "__main__":
    sys.exit(0 if main(sys.argv[1:]) else 1)
