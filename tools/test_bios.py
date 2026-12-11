"""Tests for bios.py, with a small program in place of mdemu-dev. `python3 -m unittest discover -s tools`"""

import contextlib
import io
import json
import os
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).parent))
import bios

# "waits" goes on when its place reads $01xx at $5E80. "random" is never the same twice.
PROGRAM = """import json, sys, uuid
command, game, *args = sys.argv[1:]
assert command == "trace"
say = lambda **found: print(json.dumps(found))
if game == "fails":
    sys.exit("it went wrong")
read = dict(count=30000, first=1820, last=5399)
if "--bios-reads" in args:
    say(bios="sub", place="04389C", address="005E80", **read)
    say(bios="sub", place="006000", address="005D00", **read)
    for address in range(0, 20, 2):
        say(bios="console", place="FF225E", address=f"{address:06X}", count=1, first=391, last=391)
if "--calls" in args:
    say(call="5F22", cpu="sub", frame=3, place="006000", d=["12", "0", "0"], a=["A", "0", "0"])
    say(call="378", cpu="console", frame=4, place="FF0000", d=["18", "2", "0"], a=["A", "0", "0"])
if "--repeats" in args:
    say(repeat="sub", place="04389C", address="005E80", **read)
values = args[args.index("--value") + 1].split(",") if "--value" in args else []
used = [int(value.startswith("sub:4389C:5E80=")) for value in values]
goes_on = any(value.startswith("sub:4389C:5E80=01") for value in values)
if "--at" in args:
    name = uuid.uuid4().hex if game == "random" else "abcdef0123456789"
    say(picture=2100, hash=name, plain=not goes_on and game != "random")
if game == "stops" and not goes_on:
    say(stopped=391, cpu="console", exception=12)
say(used=used)
"""


class Bios(unittest.TestCase):
    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = Path(folder.name)
        if os.name == "nt":
            script = self.folder / "mdemu-dev.py"
            script.write_text(PROGRAM, encoding="utf-8")
            self.build = self.folder / "mdemu-dev.cmd"
            self.build.write_text(f'@"{sys.executable}" "{script}" %*\r\n', encoding="utf-8")
        else:
            self.build = self.folder / "mdemu-dev"
            self.build.write_text(f"#!{sys.executable}\n{PROGRAM}", encoding="utf-8")
            self.build.chmod(0o755)
        self.cases = self.folder / "cases.json"
        names = ("waits", "stops", "random", "fails")
        self.cases.write_text(json.dumps([{"name": name, "args": [name, "--idle", "5400"]} for name in names]))
        self.out = self.folder / "log.jsonl"

    def call(self, *arguments):
        said = io.StringIO()
        with contextlib.redirect_stdout(said):
            result = bios.main([str(argument) for argument in arguments])
        return result, said.getvalue()

    def try_one(self, name, read, values):
        return self.call("try", self.build, self.cases, name, "--read", read, "--at", "2100", "--values", values)

    def test_a_log_has_all_games_and_says_which_went_wrong(self):
        well, said = self.call("log", self.build, self.cases, self.out, "--", "--bios-reads", "--calls", "0-9")
        self.assertFalse(well)
        self.assertEqual(said, "WRONG: fails: 1 it went wrong\n4 cases, 1 wrong\n")
        _, said = self.call("show", self.out)
        self.assertIn("4 games\nBIOS: console 00000 to 00012: 3 games, such as random\ncall:", said)
        self.assertIn("call: console $378: 3 games, such as random\ncall: sub $5F22 with 12: 3 games", said)
        # The stack and the drive's state are only in the log
        self.assertNotIn("BIOS: sub", said)
        self.assertIn('"005D00"', self.out.read_text(encoding="utf-8"))

    def test_a_game_has_its_reads_by_place_its_calls_and_where_it_waits(self):
        self.call("log", self.build, self.cases, self.out, "--", "--bios-reads", "--calls", "0-9", "--repeats", "0-9")
        well, said = self.call("show", self.out, "STOPS")
        self.assertTrue(well)
        self.assertIn("stops (status 0)\n", said)
        self.assertIn("  stopped in frame 391: console, exception 12\n", said)
        self.assertIn("  sub 04389C reads 005E80 30000 times, frames 1820-5399\n", said)
        self.assertIn("  frame 4: console calls $378 from FF0000, D0-D2 18 2 0, A0-A2 A 0 0\n", said)
        self.assertIn("BIOS: console FF225E, 10 times, frames 391-391: 0 2 4 6 8 A C E and 2 more up to 12\n", said)
        self.assertFalse(self.call("show", self.out, "not there")[0])

    def test_the_value_that_lets_a_game_go_on_is_found(self):
        changed, said = self.try_one("waits", "sub:4389C:5E80", "byte")
        self.assertTrue(changed)
        self.assertEqual(
            said,
            "normal: 2100:plain\n"
            "the same, 255 of 256 values (0000 0202 0303 0404 0505 0606 0707 0808 ...): 2100:plain\n"
            "ANOTHER, 1 of 256 values (0101): 2100:abcdef\n",
        )
        _, said = self.try_one("stops", "sub:4389C:5E80", "0,100")
        self.assertIn("normal: 2100:plain stops in frame 391 (console, exception 12)\n", said)
        self.assertIn("ANOTHER, 1 of 2 values (0100): 2100:abcdef\n", said)
        self.assertFalse(self.try_one("waits", "sub:4389C:5E80", "0,2")[0])

    def test_a_test_that_shows_nothing_is_refused(self):
        for name, read in (
            ("waits", "sub:1234:5E80"),
            # Only one of two was read
            ("waits", "sub:4389C:5E80,sub:1234:5E80"),
            ("random", "sub:4389C:5E80"),
            ("fails", "sub:4389C:5E80"),
            ("not there", "sub:4389C:5E80"),
        ):
            with self.assertRaises(SystemExit) as refused:
                self.try_one(name, read, "0,1")
            self.assertIsInstance(refused.exception.code, str, name)

    def test_only_words_that_the_same_games_read_are_one_range(self):
        reads = {("console", 0): {"a"}, ("console", 2): {"a"}, ("console", 4): {"a", "b"}}
        reads |= {("console", 8): {"a", "b"}, ("sub", 10): {"a", "b"}}
        found = [[who, first, last] for who, first, last, _ in bios.ranges(reads)]
        self.assertEqual(found, [["console", 0, 2], ["console", 4, 4], ["console", 8, 8], ["sub", 10, 10]])

    def test_the_values(self):
        self.assertEqual(len(bios.values_of("byte")), 256)
        word = bios.values_of("word")
        self.assertEqual((len(word), len(set(word))), (517, 517))
        self.assertTrue({1 << bit for bit in range(16)} <= set(word))
        self.assertEqual(bios.values_of("0,FFFF"), [0, 0xFFFF])
        with self.assertRaises(ValueError):
            bios.values_of("10000")


if __name__ == "__main__":
    unittest.main()
