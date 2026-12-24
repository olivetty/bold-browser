"""Versions that come, work, fail and come back on a Mac. First bold-start with small applications in the place of Bold, then Bold itself, unseen,
whose Update is pressed. Needs cargo, and Xcode's tools: python3 tests/macupdate.py [FOLDER FOR PICTURES]"""
import atexit
import fcntl
import os
import pathlib
import platform
import shutil
import subprocess
import sys
import threading
import time

import bold
import pressed
from bold import Checks, home, site, until
from releases import out, place, state, tools

check = Checks()
NAME = "The Bold Browser.app"
LIST = "mac-" + {"arm64": "aarch64"}.get(platform.machine(), platform.machine())
large = os.urandom(3_000_000)
subprocess.run(["clang", "-x", "c", "-", "-o", place / "sleeper"], input="#include <unistd.h>\nint main(void) { sleep(60); }", text=True, check=True)


def make(version, engine=large, says=None):
    """The folder of a version: a script that knows its name, and a program like Chromium's others."""
    folder = place / "made" / version
    shutil.rmtree(folder, ignore_errors=True)
    inside = folder / NAME / "Contents"
    (inside / "MacOS").mkdir(parents=True)
    (inside / "Frameworks").mkdir()
    (inside / "MacOS/bold").write_text(f"#!/bin/sh\necho bold {says or version}\n")
    (inside / "MacOS/bold").chmod(0o755)
    (inside / "Info.plist").write_text(f"<plist><dict><key>BoldVersion</key>\n<string>{version}</string></dict></plist>")
    (inside / "Frameworks/engine").write_bytes(engine)
    shutil.copy(place / "sleeper", inside / "Frameworks/sleeper")
    return folder


def release(version, tool="bold-seal", key="key", **how):
    subprocess.run([tools / tool, "--release", make(version, **how), version, place / key, out / f"v{version}"], check=True)
    shutil.copytree(out / f"v{version}/updates", out / "updates", dirs_exist_ok=True)
    (out / LIST).mkdir(exist_ok=True)
    for name in ("manifest.json", "manifest.sig"):
        shutil.copy(out / f"v{version}" / name, out / LIST)
    state["served"] = []


class Mac:
    """A folder of applications, and what one person has."""

    def __init__(self, name):
        self.app, self.own, self.log = place / name / "Applications" / NAME, place / name / "data/app", place / name / "opened"
        self.app.parent.mkdir(parents=True)
        self.own.mkdir(parents=True)
        opener = place / name / "open"
        # What is opened lives, unless it FAILS.
        opener.write_text(f'#!/bin/sh\necho opened >> "{self.log}"\nif [ -z "$FAILS" ]; then "$1/Contents/Frameworks/sleeper" > /dev/null 2>&1 & fi\n')
        opener.chmod(0o755)
        self.env = dict(os.environ, BOLD_APP=str(self.own), BOLD_OPEN=str(opener))

    def install(self, version):
        shutil.copytree(make(version) / NAME, self.app)

    def keeper(self, *args, **env):
        return subprocess.Popen([tools / "bold-start", *args], env=dict(self.env, **env), stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True)

    def update(self, running):
        said, wrong = self.keeper("--update", running, str(self.app)).communicate(timeout=60)
        return said.strip() or wrong.strip()

    def put(self, *more):
        return self.keeper("--put", str(self.app), *more).communicate(timeout=60)[1].strip()

    def begin(self, says, **env):
        """A Bold that begins, is told what to do, and says how it went, or nothing."""
        watch = self.keeper("--watch", str(self.app), **env)
        told = watch.stdout.readline().strip()
        watch.communicate(says + "\n" if says else "", timeout=60)
        return told

    def version(self):
        return subprocess.run([self.app / "Contents/MacOS/bold"], capture_output=True, text=True).stdout.strip().removeprefix("bold ")

    def there(self):
        return sorted(p.name for p in (self.own / "versions").iterdir())

    def marks(self):
        return sorted(p.name for p in (self.own / "state").iterdir() if p.name != "lock")

    def opened(self):
        return self.log.read_text().count("opened") if self.log.exists() else 0

    def end(self):
        subprocess.run(["pkill", "-f", str(self.app / "Contents/Frameworks/sleeper")])


def small():
    m = Mac("small")
    atexit.register(m.end)
    m.install("1.0.0")
    check("no server: an error, and nothing changes", "no update" in m.update("1.0.0") and m.version() == "1.0.0", m.update("1.0.0"))
    check("a first one is told to go, and works", m.begin("good") == "go" and m.marks() == ["good-1.0.0"], m.marks())
    release("1.1.0")
    check("a new version comes", m.update("1.0.0") == "1.1.0", m.update("1.0.0"))
    check("only what has changed is downloaded", len([s for s in state["served"] if s.endswith(".zst")]) == 2, state["served"])
    check("the one that works is kept beside it", m.there() == ["1.0.0", "1.1.0"], m.there())
    check("what is installed has not changed yet", m.version() == "1.0.0")
    # A Bold that runs: it has the lock, and its helpers.
    lock, helper = open(m.own.parent / "lock", "w"), subprocess.Popen([m.app / "Contents/Frameworks/sleeper"])
    fcntl.flock(lock, fcntl.LOCK_EX)
    putting = m.keeper("--put", str(m.app), "--open")
    time.sleep(0.7)
    still = m.version()
    lock.close()
    time.sleep(0.7)
    check("nothing is exchanged while Bold runs, nor while a helper does", still == m.version() == "1.0.0" and putting.poll() is None)
    helper.kill()
    helper.wait()
    putting.communicate(timeout=20)
    check("and once it has ended the new one is there, and opened", m.version() == "1.1.0" and m.opened() == 1, (m.version(), m.opened()))
    check("whole, and as it was made", (m.app / "Contents/Frameworks/engine").read_bytes() == large and os.listdir(m.app.parent) == [NAME], os.listdir(m.app.parent))
    m.end()
    check("closed before anything was known: nothing is", m.begin("closed") == "go" and m.marks() == ["good-1.0.0"], m.marks())
    check("it runs already: nothing to say", m.update("1.1.0") == "", m.update("1.1.0"))

    check("it fails: the one before comes back at once", m.begin("") == "go" and m.version() == "1.0.0" and m.opened() == 2, (m.version(), m.opened()))
    check("and the new one is known to be bad", "bad-1.1.0" in m.marks() and "tried-1.1.0" not in m.marks(), m.marks())
    m.end()
    check("nor is it brought or installed again", m.update("1.0.0") == "" and m.put() == "" and m.version() == "1.0.0", m.version())

    release("1.2.0")
    m.update("1.0.0")
    m.put()
    check("without --open it is only put there", m.version() == "1.2.0" and m.opened() == 2, (m.version(), m.opened()))
    m.begin("", FAILS="1")
    check("when the older one fails too, it is not the new one's fault", m.version() == "1.0.0" and "bad-1.2.0" not in m.marks(), m.marks())
    m.put()
    (m.own / "state/tried-1.2.0").write_text("...")
    check("after three times without an answer it is told to leave", m.version() == "1.2.0" and m.begin("") == "leave" and m.version() == "1.0.0", m.version())
    m.end()

    release("1.3.0", says="nothing that runs here")
    check("one that cannot say its name is not offered", m.update("1.0.0") == "" and "bad-1.3.0" in m.marks(), m.marks())
    release("1.4.0", tool="stranger-seal", key="stranger")
    check("signed by another: refused", "not signed" in m.update("1.0.0"), m.update("1.0.0"))
    release("1.4.0", engine=os.urandom(2_000_000))
    state["cut"], state["ranges"] = 2, 0
    check("the line breaks twice: it goes on from there", m.update("1.0.0") == "1.4.0" and state["ranges"] >= 1, (state["ranges"], m.there()))
    (m.app.parent / ".bold-1.4.0-0").mkdir()
    m.put()
    check("what was cut short before is tidied", m.version() == "1.4.0" and os.listdir(m.app.parent) == [NAME], os.listdir(m.app.parent))
    m.begin("good")
    m.update("1.4.0")
    check("the old ones are gone", m.there() == ["1.4.0"], m.there())
    release("1.5.0")
    m.app.parent.chmod(0o555)
    check("who may not change the folder is offered nothing", m.update("1.4.0") == "" and m.there() == ["1.4.0"], m.there())
    m.app.parent.chmod(0o755)


def whole():
    """Bold itself."""
    folder, env = home()
    atexit.register(pressed.end, folder)
    built = pathlib.Path(bold.BIN).parents[2]
    app, own = folder / "Applications" / NAME, folder / "app"

    def version(name, to):
        to.parent.mkdir(parents=True, exist_ok=True)
        subprocess.run(["cp", "-Rc", built, to], check=True)
        subprocess.run(["plutil", "-replace", "BoldVersion", "-string", name, to / "Contents/Info.plist"], check=True)
        # The one that asks the test's server, and nobody else.
        shutil.copy(tools / "bold-start", to / "Contents/MacOS/bold-start")
        subprocess.run(["codesign", "--force", "--sign", "-", to / "Contents/MacOS/bold-start", to], check=True, capture_output=True)

    def built_here(name):
        version(name, own / "versions" / f".{name}" / NAME)
        subprocess.run([tools / "bold-seal", "--list", own / "versions" / f".{name}", name], check=True)
        (own / "versions" / f".{name}").rename(own / "versions" / name)

    def said():
        return subprocess.run([app / "Contents/MacOS/bold", "--version"], capture_output=True, text=True).stdout.strip()

    version("7.0.0", app)
    bold.BIN = pressed.BIN = str(app / "Contents/MacOS/bold")
    # It is opened as the test opens it: unseen, and with a door of its own each time.
    opener = folder / "open"
    opener.write_text(f"""#!/bin/sh
n=$(($(cat "{folder}/n" 2>/dev/null) + 1)); echo $n > "{folder}/n"
DYLD_INSERT_LIBRARIES="{folder}/press.dylib" BOLD_PRESS="{folder}/again$n.sock" "$1/Contents/MacOS/bold" --use-mock-keychain >> "{folder}/log" 2>&1 &
""")
    opener.chmod(0o755)
    env = dict(env, BOLD_APP=str(own), BOLD_OPEN=str(opener), BOLD_UPDATE_AFTER="600")
    m = pressed.Pressed(folder, env, site())
    m.go("/other")
    check("Bold is seen to work", until(lambda: (own / "state/good-7.0.0").exists(), 15))
    built_here("7.0.0+1")
    looked = subprocess.run([bold.BIN, "--look"], env=env, capture_output=True, text=True)
    check("it is told to look", looked.returncode == 0, looked.stderr)
    check("and keeps the version that works", until(lambda: (own / "versions/7.0.0/manifest.json").exists(), 20), os.listdir(own / "versions"))
    time.sleep(4)
    if len(sys.argv) > 1:
        m.say(f"photo {sys.argv[1]}/update.png")
    width = float(m.say("place").split()[0])
    m.say(f"click {width - 235} 62")
    check("Update is pressed: Bold ends", until(lambda: m.p.poll() is not None, 20), m.windows() if m.p.poll() is None else "")
    door = folder / "again1.sock"
    check("and the new one begins by itself", until(door.exists, 30) and said() == "bold 7.0.0+1", said())
    n = pressed.Door(door)
    check("with the same tabs", until(lambda: "Other – Bold" in n.windows(), 15), n.windows())
    check("and is seen to work", until(lambda: (own / "state/good-7.0.0+1").exists(), 15), os.listdir(own / "state"))
    signed = subprocess.run(["codesign", "--verify", "--deep", "--strict", app], capture_output=True, text=True)
    check("its signature is whole", signed.returncode == 0, signed.stderr)

    built_here("7.0.0+2")
    n.say("quit")
    check("closed, the next version takes its place unasked", until(lambda: said() == "bold 7.0.0+2", 30), said())
    time.sleep(1)
    check("and is not opened", not (folder / "again2.sock").exists())
    subprocess.run([opener, app], env=env)
    until((folder / "again2.sock").exists, 15)
    until(lambda: (own / "state/tried-7.0.0+2").exists(), 10)
    for pid in bold.running(folder):
        os.kill(pid, 9)
    check("it dies as it begins: the one before comes back, and is opened", until((folder / "again3.sock").exists, 40) and said() == "bold 7.0.0+1", said())
    o = pressed.Door(folder / "again3.sock")
    check("with the tabs", until(lambda: "Other – Bold" in o.windows(), 15), o.windows())
    check("and the other is not tried again", until(lambda: (own / "state/bad-7.0.0+2").exists(), 20), os.listdir(own / "state"))
    o.say("quit")
    until(lambda: not bold.running(folder), 15)


both = [threading.Thread(target=one) for one in (small, whole)]
for one in both:
    one.start()
for one in both:
    one.join()
check.done()
