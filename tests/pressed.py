"""For the tests of the window on a Mac: a lector that nobody sees, which gets its keys and clicks from the inside (press.m)."""
import json
import os
import signal
import socket
import subprocess
import sys
import time
import urllib.parse
from pathlib import Path

from lector import BIN, running, until

CODES = {"a": 0, "f": 3, "z": 6, "x": 7, "c": 8, "v": 9, "q": 12, "w": 13, "r": 15, "y": 16, "t": 17, "1": 18, "2": 19, "9": 25, "=": 24, "-": 27, "0": 29,
         "]": 30, "u": 32, "[": 33, "i": 34, "l": 37, "\r": 36, "\t": 48, "\x1b": 53, "\uf70f": 111}

# Stopped from outside, a test still tidies up.
signal.signal(signal.SIGTERM, lambda *_: sys.exit(1))


class Door:
    """A line each way with what is loaded into a program."""

    def __init__(self, path):
        self.s = socket.socket(socket.AF_UNIX)
        until(lambda: not self.s.connect_ex(str(path)))
        self.s.settimeout(10)
        self.lines = self.s.makefile("rw")

    def say(self, line):
        self.lines.write(line + "\n")
        self.lines.flush()
        return self.lines.readline().strip()

    def windows(self):
        """The titles of those that show, the one with the keys first."""
        return self.say("windows").split("|")


class Pressed(Door):
    def __init__(self, folder, env, base, *args):
        self.folder, self.base = folder, base
        library, door = folder / "press.dylib", folder / "press.sock"
        if not library.exists():
            frameworks = [word for name in ("AppKit", "AudioToolbox", "Carbon", "QuartzCore") for word in ("-framework", name)]
            subprocess.run(["clang", "-dynamiclib", "-fobjc-arc", "-Wno-deprecated-declarations", *frameworks, str(Path(__file__).with_name("press.m")), "-o", str(library)], check=True)
        for old in folder.glob("press.sock*"):
            old.unlink()
        with open(folder / "log", "a") as log:
            self.p = subprocess.Popen([BIN, "--use-mock-keychain", *args], env=dict(env, DYLD_INSERT_LIBRARIES=str(library), LECTOR_PRESS=str(door)), stdout=log, stderr=log)
        super().__init__(door)
        until(lambda: "--background" in args or self.windows() != [""])
        time.sleep(1)

    def key(self, text, held="-"):
        self.say(f"key {held} {CODES.get(text.lower(), 0)} {urllib.parse.quote(text)}")
        time.sleep(0.25)

    def type(self, text):
        for letter in text:
            self.say(f"key - {CODES.get(letter, 0)} {urllib.parse.quote(letter)}")

    def go(self, where):
        self.key("l", "c")
        self.type(self.base + where)
        self.key("\r")

    def card(self):
        return Door(self.folder / "press.sock.card")

    def session(self):
        try:
            return json.loads((self.folder / "session.json").read_text())
        except (OSError, ValueError):
            return {"tabs": [], "front": 0}

    def titles(self):
        return [t["title"] for t in self.session()["tabs"]]

    def front(self):
        s = self.session()
        return s["tabs"][s["front"]]["title"] if s["front"] < len(s["tabs"]) else None


def end(folder):
    """Nothing that a test started stays, whatever became of the test."""
    for pid in running(folder):
        os.kill(pid, signal.SIGKILL)
