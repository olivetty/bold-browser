"""What the tests of updates share: releases served as GitHub does, and the programs of `keeper/`, built to trust that server and a key of the
test's own. Needs cargo."""
import http.server
import os
import pathlib
import shutil
import subprocess
import threading

from bold import ROOT, scratch

place = pathlib.Path(scratch("bold-update-"))
out, tools = place / "out", place / "tools"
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
    subprocess.run(["cargo", "build", "-q", "-p", "bold-keeper", "--target-dir", str(target)], cwd=ROOT, env=dict(os.environ, CARGO_PROFILE_DEV_OPT_LEVEL="2", **env), check=True)


# The key first, and then the programs that trust it.
cargo()
seal, start = target / "debug/bold-seal", target / "debug/bold-start"
public = subprocess.run([seal, "--key", place / "key"], capture_output=True, text=True, check=True).stdout.strip()
stranger = subprocess.run([seal, "--key", place / "stranger"], capture_output=True, text=True, check=True).stdout.strip()
cargo(BOLD_KEY=stranger, BOLD_UPDATES=url)
tools.mkdir()
shutil.copy(seal, tools / "stranger-seal")
cargo(BOLD_KEY=public, BOLD_UPDATES=url)
shutil.copy(seal, tools)
shutil.copy(start, tools)
