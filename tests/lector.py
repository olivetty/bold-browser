"""What the tests share: a lector of their own, with a folder and a display apart from the person's, and a small site."""
import atexit
import http.server
import json
import os
import pathlib
import shutil
import subprocess
import sys
import tempfile
import threading
import time
import urllib.parse

ROOT = pathlib.Path(__file__).resolve().parent.parent
MAC = sys.platform == "darwin"
BIN = os.environ.get("LECTOR_BIN", str(ROOT / ("dist/lector.app/Contents/MacOS/lector" if MAC else "target/release/lector")))

LONG = "".join(f"<h2>Chapter {i}</h2><p>{'Plain words about nothing. ' * 40} mark{i}</p>" for i in range(1, 41))
PAGES = {
    "/": """<title>Home</title><nav><a href=/nav>Menu entry</a></nav><main><h1>Hello</h1><p>Some words that make this page long enough to be read as it is.</p>
        <p><a href=/long>Long page</a> <a href=/form>Form</a></p></main><footer>Small print</footer>""",
    "/long": f"<title>Long</title><main><h1>Book</h1>{LONG}</main>",
    "/form": """<title>Form</title><main><h1>Order</h1><form action=/done><label>Your name <input name=who></label>
        <label>City <select name=city><option value=b>Brașov<option value=c>Cluj</select></label><label><input type=checkbox name=gift> Gift</label>
        <input type=password name=secret aria-label=Secret><button>Send</button></form></main>""",
    "/app": """<title>App</title><div id=root></div><style>.no{display:none}.tiny{position:absolute;width:1px;height:1px;overflow:hidden}</style><script>
        const root = document.getElementById('root'); let n = 0;
        setTimeout(() => { root.innerHTML = `<h1>Counter</h1><p id=n>Count 0</p><button id=more>Add</button><button id=ask>Ask</button><button id=win>Window</button>
          <a href="#" id=js>Script link</a><p class=no>TRAP one</p><p class=tiny>TRAP two</p><p style="font-size:0">TRAP three</p>
          <div id=host></div><input id=live placeholder=Echo><p id=echo></p><div style="height:3000px"></div><div id=feed></div>`;
          document.getElementById('host').attachShadow({mode:'open'}).innerHTML = '<button id=s>In shadow</button>';
          document.getElementById('host').shadowRoot.getElementById('s').onclick = e => document.getElementById('n').textContent = 'Shadow ' + e.isTrusted;
          more.onclick = e => { document.getElementById('n').textContent = 'Count ' + (++n) + (e.isTrusted ? ' by hand' : ' by script'); };
          ask.onclick = () => document.getElementById('n').textContent = 'Answer ' + confirm('Delete all?');
          win.onclick = () => window.open('/long'); js.onclick = () => { document.getElementById('n').textContent = 'Followed'; return false; };
          live.oninput = () => echo.textContent = 'Echo ' + live.value; live.onkeydown = e => { if (e.key === 'Enter') echo.textContent += ' entered'; };
          addEventListener('scroll', () => { if (!feed.textContent) feed.textContent = 'More of the feed'; });
        }, 200); </script>""",
    "/covered": """<title>Covered</title><div id=r></div><script>r.innerHTML='<button>Buy</button><div role=dialog aria-label="Cookie notice" style="position:fixed;inset:0;background:#fff"><button onclick="this.parentNode.remove()">Accept</button></div>'</script>""",
    "/busy": """<title>Busy</title><style>.window{overflow:hidden;height:20px;line-height:20px;display:flex}.window>[style]{margin-top:var(--up)}</style><div id=r></div><script>
        const reel = up => `<div style="--up:-${up * 20}px">${[...'0123456789'].map(d => `<div>${d}</div>`).join('')}</div>`;
        r.innerHTML = `<h1>Busy</h1><div class=window><div class=window>${reel(6)}${reel(2)}</div><span>&nbsp;views</span></div><button aria-label="Not shown" style="visibility:hidden">x</button>
          <button aria-label="Picture button" style="font-size:0">y</button><button>Like</button><audio id=a muted loop></audio>`;
        const n = 8000 * 90, w = new DataView(new ArrayBuffer(44 + n)), t = (p, s) => [...s].forEach((c, i) => w.setUint8(p + i, c.charCodeAt()));
        t(0, 'RIFF'); w.setUint32(4, 36 + n, true); t(8, 'WAVEfmt '); w.setUint32(16, 16, true); w.setUint16(20, 1, true); w.setUint16(22, 1, true);
        w.setUint32(24, 8000, true); w.setUint32(28, 8000, true); w.setUint16(32, 1, true); w.setUint16(34, 8, true); t(36, 'data'); w.setUint32(40, n, true);
        a.muted = true; a.src = URL.createObjectURL(new Blob([w], { type: 'audio/wav' })); r.querySelector('[aria-label="Picture button"]').onclick = () => a.play();</script>""",
    "/echo-ua": """<title>UA</title><div id=r></div><script>r.textContent = JSON.stringify(navigator.userAgentData?.brands || 'none') + navigator.webdriver</script>""",
    "/tall": "<title>Tall</title><h1>Tall</h1>" + "<p>line</p>" * 400,
    "/ads": """<title>Ads</title><p id=ad>waiting</p><p id=own>waiting</p><script>
        for (const [id, url] of [['ad', 'https://securepubads.g.doubleclick.net/tag/js/gpt.js'], ['own', 'https://en.wikipedia.org/static/favicon/wikipedia.ico']])
          fetch(url, { mode: 'no-cors' }).then(() => document.getElementById(id).textContent = id + ' came', () => document.getElementById(id).textContent = id + ' blocked');
        </script><div class="ads-banner" style="height:50px">TRAP</div>""",
    "/other": "<title>Other</title><h1>Other</h1><p>A second page.</p>",
    "/born": "<title>Born</title><script>document.title = 'Born ' + Date.now()</script>",
    "/typed": "<title>Typed</title><textarea id=t rows=9 cols=60 autofocus></textarea>",
}


class Site(http.server.BaseHTTPRequestHandler):
    seen = []

    def do_GET(self):
        path = urllib.parse.urlparse(self.path)
        Site.seen.append((self.path, dict(self.headers)))
        if path.path == "/go":
            self.send_response(302)
            self.send_header("Location", "/long")
            self.end_headers()
            return
        page = PAGES.get(path.path)
        if path.path == "/done":
            page = "<title>Done</title><h1>Thanks</h1><p>" + " ".join(f"{k}={v}" for k, v in urllib.parse.parse_qsl(path.query)) + "</p>"
        self.send_response(200 if page else 404)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(("<!doctype html>" + (page or "<title>Missing</title>Nothing here")).encode())

    def log_message(self, *_):
        pass


def site():
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Site)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"http://127.0.0.1:{server.server_port}"


SCRATCH = []


@atexit.register
def tidy():
    """Lector writes its last files a moment after the agent has gone."""
    end = time.time() + 5
    while (left := [f for f in SCRATCH if os.path.exists(f)]) and time.time() < end:
        time.sleep(0.5)
        for folder in left:
            shutil.rmtree(folder, ignore_errors=True)


def scratch(prefix):
    """A temporary folder that goes when the test ends."""
    folder = tempfile.mkdtemp(prefix=prefix, dir="/tmp")
    SCRATCH.append(folder)
    return folder


def home():
    """A folder and an environment apart from the person's. Its lector asks no keyring and blocks no ads."""
    folder = scratch("lector-test-")
    env = dict(os.environ, LECTOR_HOME=folder, LECTOR_SHIELDS="off")
    env.pop("WAYLAND_DISPLAY", None)
    env.pop("DISPLAY", None)
    if cef := os.environ.get("CEF_PATH"):
        env["LD_LIBRARY_PATH"] = cef
    if MAC:
        # What an agent starts, it starts through this: Chromium would write a password of its own into the person's keychain.
        start = pathlib.Path(folder) / "start.sh"
        start.write_text(f'#!/bin/bash\nexec "{BIN}" "$@" --use-mock-keychain\n')
        start.chmod(0o755)
        env["LECTOR_START"] = str(start)
    return pathlib.Path(folder), env


class Agent:
    """An MCP client."""

    def __init__(self, env, *flags):
        self.log = open(env["LECTOR_HOME"] + "/log", "a")
        self.p = subprocess.Popen([BIN, "--mcp", *flags], env=env, stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=self.log, text=True)
        self.n = 0
        self.hello = self.ask("initialize", protocolVersion="2025-06-18", capabilities={}, clientInfo={"name": "test", "version": "1"})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})

    def send(self, message):
        self.p.stdin.write((message if isinstance(message, str) else json.dumps(message)) + "\n")
        self.p.stdin.flush()

    def ask(self, method, **params):
        self.n += 1
        self.send({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params})
        return json.loads(self.p.stdout.readline())

    def call(self, tool, **arguments):
        """The text of the answer, `!` before it if it is an error."""
        result = self.ask("tools/call", name=tool, arguments=arguments)["result"]
        content = result["content"][0]
        return ("!" if result.get("isError") else "") + content.get("text", content.get("data", ""))

    def end(self):
        self.p.stdin.close()
        self.p.wait(10)


def processes():
    """Every process we may look at: its number, its command and its environment, as one text with a space at each end."""
    if MAC:
        for line in subprocess.run(["ps", "-axEww", "-o", "pid=,command="], capture_output=True, text=True, errors="replace").stdout.splitlines():
            pid, _, rest = line.strip().partition(" ")
            yield int(pid), f" {rest} "
        return
    for path in pathlib.Path("/proc").glob("[0-9]*"):
        try:
            both = (path / "cmdline").read_bytes() + (path / "environ").read_bytes()
            yield int(path.name), f" {both.decode(errors='replace').replace(chr(0), ' ')} "
        except OSError:
            pass


def running(folder):
    """The lectors of a folder that run now, without Chromium's helpers and the agents' pipes."""
    def lector(said):
        return said.split()[0].endswith("lector") and " --mcp " not in said and " --type=" not in said
    return [pid for pid, said in processes() if f" LECTOR_HOME={folder} " in said and lector(said)]


class Checks:
    def __init__(self):
        self.failed = self.passed = 0

    def __call__(self, name, ok, said=""):
        self.passed += bool(ok)
        self.failed += not ok
        if not ok:
            print(f"FAILED {name}\n    {str(said)[:1200]}", flush=True)

    def done(self):
        print(f"{self.passed} passed, {self.failed} failed")
        raise SystemExit(self.failed > 0)


def until(what, seconds=10):
    end = time.time() + seconds
    while time.time() < end:
        if value := what():
            return value
        time.sleep(0.05)
    return None
