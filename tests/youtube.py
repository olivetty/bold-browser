"""YouTube plays without its ads. Needs the network: python3 tests/youtube.py [FOLDER FOR PICTURES]"""
import base64
import json
import os
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.request

from lector import BIN, Checks, home, until

VIDEO = "9bZkp7q19f0"
# Clicks the first of the other videos beside this one, and says which.
PICK = """(() => { const now = new URLSearchParams(location.search).get('v'), others = [...document.querySelectorAll('#related a[href^="/watch?v="], ytd-watch-next-secondary-results-renderer a[href^="/watch?v="]')];
  const a = others.find(a => a.checkVisibility() && !a.href.includes(now) && !FAILED.some(v => a.href.includes(v)) && !a.href.includes('list=')); a?.click(); return a && new URL(a.href).searchParams.get('v'); })()"""
SAID = """(() => { const p = document.querySelector('#movie_player'), v = document.querySelector('video'), r = p?.getPlayerResponse?.() || {};
  return { video: r.videoDetails?.videoId, ads: (r.adPlacements?.length || 0) + (r.playerAds?.length || 0) + (r.adSlots?.length || 0), showing: !!p?.classList.contains('ad-showing'),
    time: v?.currentTime || 0, error: document.querySelector('.ytp-error')?.innerText || '' }; })()"""
check = Checks()


class Page:
    """The page in front, over DevTools: as much of WebSocket as one question at a time needs."""

    def __init__(self, port):
        def find():
            try:
                pages = json.load(urllib.request.urlopen(f"http://127.0.0.1:{port}/json", timeout=2))
            except OSError:
                return None
            return next((p["webSocketDebuggerUrl"] for p in pages if "youtube.com" in p["url"] and p["type"] == "page"), None)

        path = until(find, 20).split(str(port), 1)[1]
        self.line = socket.create_connection(("127.0.0.1", port), 15)
        key = base64.b64encode(os.urandom(16)).decode()
        self.line.sendall(f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\n\r\n".encode())
        self.file = self.line.makefile("rb")
        while self.file.readline().strip():
            pass

    def ask(self, code):
        data = json.dumps({"id": 1, "method": "Runtime.evaluate", "params": {"expression": code, "returnByValue": True, "userGesture": True}}).encode()
        self.line.sendall(b"\x81" + struct.pack("!BH", 0x80 | 126, len(data)) + bytes(4) + data)
        size = self.file.read(2)[1]
        size = struct.unpack("!H", self.file.read(2))[0] if size == 126 else struct.unpack("!Q", self.file.read(8))[0] if size == 127 else size
        # Nothing, when the page is just being changed for another.
        return json.loads(self.file.read(size)).get("result", {}).get("result", {}).get("value")


def watch(shields, port, number, out):
    folder, env = home()
    failed = set()
    screen = subprocess.Popen(["Xvfb", f":{number}", "-screen", "0", "1200x860x24"], stderr=subprocess.DEVNULL)
    time.sleep(0.8)
    # No sound server: nobody should hear a test.
    env.update(DISPLAY=f":{number}", LECTOR_SHIELDS=shields, PULSE_SERVER="unix:/nonexistent", XDG_RUNTIME_DIR=str(folder))
    p = subprocess.Popen([BIN, "--password-store=basic", f"--remote-debugging-port={port}", "about:blank"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        until(lambda: shields == "off" or (folder / "lists.dat").exists(), 40)
        time.sleep(1)
        subprocess.run([BIN, f"https://www.youtube.com/watch?v={VIDEO}"], env=env, stdout=subprocess.DEVNULL)
        page = Page(port)
        reject = "(() => { const b = [...document.querySelectorAll('button')].find(b => /^(Reject all|Respinge)/.test(b.innerText.trim())); b?.click(); return !!b })()"
        until(lambda: page.ask(reject), 12)
        for name in ("opened", "from the page"):
            if name == "opened":
                video = VIDEO
            else:
                # Another video picked in the page: the page stays, and asks for the video itself.
                video = until(lambda: page.ask(PICK.replace("FAILED", "[]")), 20)
            until(lambda: (page.ask(SAID) or {}).get("video") == video, 15)
            # Some do not play on a Chromium without H.264 and AAC: then the next one.
            for _ in range(8):
                time.sleep(1)
                if name == "opened" or not (why := page.ask(SAID)["error"]):
                    break
                print(shields, video, "does not play:", " ".join(why.split()), flush=True)
                failed.add(video)
                video = until(lambda: page.ask(PICK.replace("FAILED", json.dumps(sorted(failed)))), 20)
                until(lambda: (page.ask(SAID) or {}).get("video") == video, 15)
            page.ask("document.querySelector('video')?.play()")
            showing = False
            for _ in range(6):
                time.sleep(1)
                said = page.ask(SAID)
                showing |= said["showing"]
            print(shields, name, video, said, flush=True)
            out[shields, name] = dict(said, showing=showing, asked=video)
        if len(sys.argv) > 1:
            subprocess.run(["import", "-window", "root", f"{sys.argv[1]}/youtube-{shields}.png"], env=env)
    finally:
        p.terminate()
        p.wait(10)
        screen.terminate()


out = {}
both = [threading.Thread(target=watch, args=("off", 9341, 341, out)), threading.Thread(target=watch, args=("on", 9342, 342, out))]
[t.start() for t in both]
[t.join() for t in both]
for name in ("opened", "from the page"):
    off, on = out.get(("off", name), {}), out.get(("on", name), {})
    check(f"{name}: with the shields down, there are ads to block", off.get("ads"), off)
    plays = bool(on.get("asked")) and on.get("video") == on["asked"] and on["time"] > 2 and not on["error"]
    check(f"{name}: with them up, it plays", plays, on)
    check(f"{name}: and with none", plays and on["ads"] == 0 and not on["showing"], on)
check.done()
