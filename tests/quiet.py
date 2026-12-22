"""What lector tells others by itself, seen from a proxy that all its traffic goes through, needs the network: python3 tests/quiet.py"""
import http.server
import json
import select
import socket
import subprocess
import threading
import time
import urllib.parse

from lector import BIN, Checks, home, until

# Chromium's updates, with the lists of revoked certificates, and a dictionary.
EXPECTED = ("update.googleapis.com", ".gvt1.com")
PAGE = b"""<!doctype html><title>waiting</title><form><input name=email type=email><input name=password type=password><input name=address></form>
<a id=a href="#there" ping="/ping">x</a><script>a.click();
document.title = 'observer ' + ('ReportingObserver' in window) + ', topics ' + ('browsingTopics' in document);</script>"""

asked, told = [], []


class Proxy(http.server.BaseHTTPRequestHandler):
    def do_CONNECT(self):
        host, port = self.path.rsplit(":", 1)
        asked.append(host)
        try:
            far = socket.create_connection((host, int(port)), 10)
        except OSError:
            return self.send_error(502)
        self.send_response(200)
        self.end_headers()
        ends = {self.connection: far, far: self.connection}
        while ready := select.select(list(ends), [], [], 60)[0]:
            for end in ready:
                try:
                    data = end.recv(65536)
                    ends[end].sendall(data)
                except OSError:
                    data = b""
                if not data:
                    far.close()
                    return

    def do_GET(self):
        asked.append(urllib.parse.urlparse(self.path).hostname)
        self.send_error(502)

    do_POST = do_HEAD = do_GET

    def log_message(self, *_):
        pass


class Site(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(PAGE)

    def do_POST(self):
        told.append(self.path)
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        self.send_response(204)
        self.end_headers()

    def log_message(self, *_):
        pass


def serve(what):
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), what)
    server.daemon_threads = True
    threading.Thread(target=server.serve_forever, daemon=True).start()
    return f"127.0.0.1:{server.server_port}"


check = Checks()
folder, env = home()
number = 500 + time.time_ns() % 300
screen = subprocess.Popen(["Xvfb", f":{number}", "-screen", "0", "1200x860x24"], stderr=subprocess.DEVNULL)
time.sleep(0.8)
env["DISPLAY"] = f":{number}"
log = folder / "net.json"
browser = subprocess.Popen([BIN, "--password-store=basic", f"--proxy-server={serve(Proxy)}", f"--log-net-log={log}", f"http://{serve(Site)}/"],
                           env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)


def title():
    try:
        return json.loads((folder / "session.json").read_text())["tabs"][0]["title"]
    except (OSError, ValueError, LookupError):
        return ""


until(lambda: title().startswith("observer"))
# Chromium looks for updates after a minute.
time.sleep(75)
others = sorted({h for h in asked if not h.endswith(EXPECTED)})
check("only updates are asked for", not others, others)
check("and they are, so the proxy sees", len(asked) > 0, asked)
# Where sites want their reports sent: only over https, so not from ours. Chromium keeps a file as soon as it can send any.
check("no reports are kept for sites", not list(folder.rglob("Reporting and NEL")))
check("nor word of a click", "/ping" not in told, told)
check("a page cannot watch for reports, nor ask for interests", title() == "observer false, topics false", title())
check("the network is not written to a file", not log.exists())

browser.terminate()
browser.wait(10)
screen.terminate()
check.done()
