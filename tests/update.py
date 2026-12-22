"""Versions that come, work, fail and go: lector-start with a server, a key and a disk of the test's own, and small
programs in the place of lector. Needs cargo: python3 tests/update.py"""
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import threading
import time

from lector import ROOT, Checks, scratch, until

check = Checks()
place = pathlib.Path(scratch("lector-update-"))
out, tools, home = place / "out", place / "tools", place / "home"
target = pathlib.Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target")) / "update-test"
state = {"cut": 0, "served": [], "ranges": 0}


class Releases(http.server.BaseHTTPRequestHandler):
    """As GitHub serves them: the last release, and the files of all in one, `updates`."""
    protocol_version = "HTTP/1.1"

    def log_message(self, *_):
        pass

    def do_GET(self):
        path = self.path.replace("/latest/download/", f"/download/{state.get('latest', 'none')}/").replace("/download/", "")
        file = out / path.lstrip("/")
        if not file.is_file():
            self.send_response(404)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        body, begin = file.read_bytes(), 0
        state["served"].append(file.name)
        if said := self.headers.get("Range"):
            begin = int(said.split("=")[1].rstrip("-"))
            state["ranges"] += 1
            if begin >= len(body):
                self.send_response(416)
                self.send_header("Content-Length", "0")
                self.end_headers()
                return
        self.send_response(206 if begin else 200)
        self.send_header("Content-Length", str(len(body) - begin))
        self.end_headers()
        body = body[begin:]
        if file.suffix == ".zst" and state["cut"] and len(body) > 100000:
            # The line breaks in the middle.
            state["cut"] -= 1
            self.wfile.write(body[: len(body) // 2])
            self.wfile.flush()
            self.connection.shutdown(2)
            self.close_connection = True
            return
        self.wfile.write(body)


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Releases)
threading.Thread(target=server.serve_forever, daemon=True).start()
url = f"http://127.0.0.1:{server.server_port}"


def cargo(**env):
    subprocess.run(["cargo", "build", "-q", "-p", "lector-keeper", "--target-dir", str(target)], cwd=ROOT, env=dict(os.environ, **env), check=True)


# The key first, and then the programs that trust it.
cargo()
seal, start = target / "debug/lector-seal", target / "debug/lector-start"
public = subprocess.run([seal, "--key", place / "key"], capture_output=True, text=True, check=True).stdout.strip()
stranger = subprocess.run([seal, "--key", place / "stranger"], capture_output=True, text=True, check=True).stdout.strip()
cargo(LECTOR_KEY=stranger, LECTOR_UPDATES=url)
tools.mkdir()
shutil.copy(seal, tools / "stranger-seal")
cargo(LECTOR_KEY=public, LECTOR_UPDATES=url)
base = place / "usr"
base.mkdir()
shutil.copy(start, base)
shutil.copy(seal, tools)

GOOD = 'echo "$V $*" >> "$LOG"; [ -z "$LECTOR_GOOD" ] || touch "$LECTOR_GOOD"; sleep ${LIVE:-0.4}'
large = os.urandom(3_000_000)


def make(version, work=GOOD, engine=large, more={}):
    """The folder of a version: a script for lector, and something large beside it."""
    folder = place / "made" / version
    shutil.rmtree(folder, ignore_errors=True)
    (folder / "locales").mkdir(parents=True)
    (folder / "lector").write_text(f"#!/bin/sh\nV={version}\n{work}\n")
    (folder / "lector").chmod(0o755)
    (folder / "engine").write_bytes(engine)
    (folder / "locales/ro.pak").write_text("bună " + version)
    for name, bytes_ in more.items():
        (folder / name).write_bytes(bytes_)
    return folder


def release(version, tool="lector-seal", key="key", **how):
    subprocess.run([tools / tool, "--release", make(version, **how), version, place / key, out / f"v{version}"], check=True)
    shutil.copytree(out / f"v{version}/updates", out / "updates", dirs_exist_ok=True)
    state["latest"] = f"v{version}"
    state["served"] = []


def install(version, **how):
    """As the package does."""
    folder = make(version, **how)
    subprocess.run([tools / "lector-seal", "--list", folder, version], check=True)
    shutil.copytree(folder, base / "versions" / version)


def run(*args, **env):
    """What ran, one after the other, and how it ended."""
    log = place / "log"
    log.write_text("")
    done = subprocess.run([base / "lector-start", *args], env=dict(os.environ, LECTOR_APP=str(home), LOG=str(log), **env), capture_output=True, text=True, timeout=40)
    return [l.strip() for l in log.read_text().splitlines()], done.returncode


def update(running):
    done = subprocess.run([base / "lector-start", "--update", running], env=dict(os.environ, LECTOR_APP=str(home)), capture_output=True, text=True, timeout=60)
    return done.stdout.strip() or done.stderr.strip()


def there():
    return sorted(p.name for p in (home / "versions").iterdir())


install("1.0.0")
check("the version of the package starts, with what it was given", run("https://a.b/c d") == (["1.0.0 https://a.b/c d"], 0), run())
check("no server: an error, and nothing changes", "no update" in update("1.0.0") and run()[0] == ["1.0.0"], update("1.0.0"))

release("1.1.0")
check("a new version comes", update("1.0.0") == "1.1.0", update("1.0.0"))
check("only what has changed is downloaded", len([s for s in state["served"] if s.endswith(".zst")]) == 2, state["served"])
check("and is started", run() == (["1.1.0"], 0), run())
check("it runs already: nothing to say", update("1.1.0") == "", update("1.1.0"))
folder = home / "versions/1.1.0"
check("whole, and as it was made", (folder / "engine").read_bytes() == large and os.access(folder / "lector", os.X_OK) and not os.access(folder / "engine", os.X_OK) and there() == ["1.1.0"], there())

release("1.2.0", work='echo "$V" >> "$LOG"; kill -SEGV $$')
check("a version that crashes comes too", update("1.1.0") == "1.2.0")
check("it is started, and the one before takes its place at once", run(LIVE="9") == (["1.2.0", "1.1.0"], 0), there())
check("it is not tried again", run() == (["1.1.0"], 0))
check("nor brought again", update("1.1.0") == "" and run()[0] == ["1.1.0"], update("1.1.0"))

release("1.3.0", work='echo "$V" >> "$LOG"; sleep 30')
update("1.1.0")
for _ in range(3):
    # It hangs, and the person ends it.
    p = subprocess.Popen([base / "lector-start"], env=dict(os.environ, LECTOR_APP=str(home), LOG="/dev/null"), start_new_session=True)
    time.sleep(0.6)
    os.killpg(p.pid, 15)
    p.wait()
check("a version that hangs is given up after three times", run() == (["1.1.0"], 0), run())

release("1.4.0", work='echo "$V" >> "$LOG"; exit 1')
update("1.1.0")
(home / "versions/1.1.0/lector").rename(place / "away")
(home / "versions/1.1.0/lector").write_text('#!/bin/sh\necho no screen >> "$LOG"\nexit 1\n')
(home / "versions/1.1.0/lector").chmod(0o755)
(base / "versions/1.0.0/lector").rename(place / "away-too")
shutil.copy(home / "versions/1.1.0/lector", base / "versions/1.0.0/lector")
check("when all fail, it is not the new one's fault", run() == (["1.4.0", "no screen", "no screen"], 1) and not (home / "state/bad-1.4.0").exists(), run())
os.replace(place / "away", home / "versions/1.1.0/lector")
os.replace(place / "away-too", base / "versions/1.0.0/lector")
check("and it is, when another one works", run(LIVE="9") == (["1.4.0", "1.1.0"], 0) and (home / "state/bad-1.4.0").exists(), run())

release("1.5.0", engine=os.urandom(2_000_000))
state["cut"] = 2
check("the line breaks twice: it goes on from there", update("1.1.0") == "1.5.0" and state["ranges"] >= 1, (state["ranges"], there()))
check("nothing is left of the way", not [p for p in (home / "versions/1.5.0").iterdir() if p.name.startswith(".")], there())
check("an agent gets the one that is known to work", run("--mcp")[0] == ["1.1.0 --mcp"], run("--mcp"))
check("a person the new one", run()[0] == ["1.5.0"])
update("1.5.0")
check("the old ones are gone", there() == ["1.5.0"], there())

release("1.6.0", tool="stranger-seal", key="stranger")
check("signed by another: refused", "not signed" in update("1.5.0") and there() == ["1.5.0"], update("1.5.0"))
release("1.6.0")
blob = next(out / "updates" / p.name for p in (out / "v1.6.0/updates").iterdir() if p.stat().st_size < 2000)
right = blob.read_bytes()
blob.write_bytes(right[:-3] + b"abc")
check("a file changed on the way: refused", "no update" in update("1.5.0") and there()[-1] == "1.5.0" and run()[0] == ["1.5.0"], (update("1.5.0"), there()))
blob.write_bytes(right)
check("and taken once it is right", update("1.5.0") == "1.6.0", there())
state["latest"] = "v1.1.0"
check("never back to an older one", update("1.6.0") == "" and there()[-1] == "1.6.0", there())

release("1.7.0", engine=os.urandom(2_000_000))
# Something that runs from an old version, until this test ends.
busy = subprocess.Popen([shutil.copy(start, home / "versions/1.5.0/busy"), "--after", str(os.getpid())], env=dict(os.environ, LECTOR_APP=str(home)))
check("two at once: one works, the other leaves it alone", sorted(p.communicate()[0].strip() for p in [subprocess.Popen([base / "lector-start", "--update", "1.6.0"], env=dict(os.environ, LECTOR_APP=str(home)), stdout=subprocess.PIPE, text=True) for _ in range(2)]) in (["", "1.7.0"], ["1.7.0", "1.7.0"]), there())
half = home / "versions/.1.8.0"
half.mkdir()
(half / "lector").write_text("half")
check("half a version is never started", run()[0] == ["1.7.0"], there())
release("1.8.0")
check("and is made whole", update("1.7.0") == "1.8.0" and run()[0] == ["1.8.0"], there())
check("a version that still runs keeps its files", "1.5.0" in there(), there())
busy.kill()
busy.wait()
update("1.8.0")
check("and goes once it has ended", there() == ["1.8.0"], there())
check.done()
