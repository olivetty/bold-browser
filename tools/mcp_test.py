#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""Checks `lector --mcp` the way an MCP client talks to it, offline: the saved pages of testdata/ are served on
127.0.0.1, and every answer is parsed and compared with what lector prints for the same page.

    python3 tools/mcp_test.py bazel-bin/lector
"""

import http.server
import json
import os
import re
import subprocess
import sys
import threading

LECTOR = sys.argv[1] if len(sys.argv) > 1 else "bazel-bin/lector"
ROOT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")
failures = []


def check(what, ok, detail=""):
    print(("ok    " if ok else "FAIL  ") + what + (("  (" + detail + ")") if detail and not ok else ""))
    if not ok:
        failures.append(what)


class Pages(http.server.SimpleHTTPRequestHandler):
    def __init__(self, *a, **k):
        super().__init__(*a, directory=os.path.join(ROOT, "testdata"), **k)

    def log_message(self, *a):
        pass

    def do_GET(self):
        if self.path == "/broken.txt":
            body = b"caf\xe9 \xff\xfe ok \xe2\x82\xac\n"
            self.send_response(200)
            self.send_header("Content-Type", "text/plain")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
            return
        super().do_GET()


server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Pages)
port = server.server_address[1]
threading.Thread(target=server.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{port}"


class Client:
    def __init__(self, *flags):
        self.p = subprocess.Popen([LECTOR, "--mcp", *flags], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                  stderr=subprocess.PIPE)
        self.next = 1

    def send_raw(self, line):
        self.p.stdin.write(line + b"\n")
        self.p.stdin.flush()

    def answer(self):
        line = self.p.stdout.readline()
        return json.loads(line.decode("utf-8"))  # fails on anything but one JSON message in UTF-8

    def request(self, method, params=None):
        msg = {"jsonrpc": "2.0", "id": self.next, "method": method}
        if params is not None:
            msg["params"] = params
        self.next += 1
        self.send_raw(json.dumps(msg).encode())
        a = self.answer()
        assert a.get("id") == msg["id"], (a, msg)
        return a

    def notify(self, method):
        self.send_raw(json.dumps({"jsonrpc": "2.0", "method": method}).encode())

    def read(self, **args):
        a = self.request("tools/call", {"name": "read", "arguments": args})
        r = a["result"]
        return r["content"][0]["text"], r["isError"]

    def close(self):
        self.p.stdin.close()
        code = self.p.wait(timeout=10)
        return code, self.p.stdout.read(), self.p.stderr.read().decode("utf-8", "replace")


# --- the handshake, as a 2026-07-28 client would try it first and then fall back ---
c = Client("--allow-private")
a = c.request("server/discover", {})
check("server/discover gets an error, so a 2026-07-28 client falls back", "error" in a and a["error"]["code"] == -32601)
a = c.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                             "clientInfo": {"name": "test", "version": "0"}})
r = a["result"]
check("initialize echoes 2025-11-25", r["protocolVersion"] == "2025-11-25")
check("initialize declares tools", r["capabilities"] == {"tools": {"listChanged": False}})
check("serverInfo has name and version", r["serverInfo"]["name"] == "lector" and r["serverInfo"]["version"])
c.notify("notifications/initialized")
a = c.request("ping")
check("ping answers {} (and the notification got no answer)", a["result"] == {})
a = c.request("tools/list", {})
tools = a["result"]["tools"]
schema = tools[0]["inputSchema"]
check("one tool, read, with a schema", len(tools) == 1 and tools[0]["name"] == "read" and schema["required"] == ["url"])
check("read is marked read-only", tools[0]["annotations"]["readOnlyHint"] is True)

# --- a page in parts: the parts must add up to the page, each within its length, each with its own links ---
url = base + "/wikipedia.html"
whole = subprocess.run([LECTOR, "--stdin", url], stdin=open(os.path.join(ROOT, "testdata/wikipedia.html"), "rb"),
                       capture_output=True).stdout.decode("utf-8")
cut = whole.find("\n[1]: ")
text, refs = whole[:cut], dict(re.findall(r"^\[(\d+)\]: (.*)$", whole[cut:], re.M))
total = len(text)
NOTE = re.compile(r"\n\(lector: characters ([\d,]+) to ([\d,]+) of ([\d,]+)\. For the rest, call read again with start=(\d+)\.\)$")
start, parts, joined, over, wrong_links, bad_tail = 0, 0, "", [], [], []
while True:
    t, err = c.read(url=url, start=start, max_length=40000)
    parts += 1
    if err or parts > 100:
        check("reading a part", False, t[:200])
        break
    if len(t) > 40000:
        over.append(len(t))
    rest = t[t.find(")\n\n") + 3:] if start > 0 else t
    m = NOTE.search(rest)
    if m:
        a, e = int(m.group(1).replace(",", "")), int(m.group(2).replace(",", ""))
        assert a == start and int(m.group(4)) == e and int(m.group(3).replace(",", "")) == total
        rest = rest[:m.start()]
    else:
        e = total
    # The part's own text is exactly its range of characters; after it come only its links.
    own, tail = rest[:e - start], rest[e - start:]
    if not re.fullmatch(r"\n?(\n(\[\d+\]: [^\n]*\n)+)?", tail):
        bad_tail.append(parts)
    listed = dict(re.findall(r"^\[(\d+)\]: (.*)$", tail, re.M))
    used = set(re.findall(r"\]\[(\d+)\]", own))
    if set(listed) != used or any(refs[n] != listed[n] for n in listed):
        wrong_links.append((parts, len(used), len(listed)))
    joined += own
    if not m:
        break
    start = e
check("each part lists exactly the links its text uses, with the right addresses", not wrong_links, str(wrong_links[:5]))
check("after a part's text come only its links and the note", not bad_tail, str(bad_tail))
check(f"Wikipedia's page came in {parts} parts", parts > 1)
check("no part is longer than max_length", not over, str(over))
# Compare the text without the blank lines that a cut may keep or drop at the parts' edges.
check("the parts add up to the page's text exactly", joined == text, f"{len(joined)} vs {len(text)} characters")
t, err = c.read(url=url, start=10 ** 9)
check("a start past the end says so, not as an error", not err and "There is nothing at start" in t)

# --- the default length, and short pages whole ---
t, err = c.read(url=url)
check("the default part is at most 40,000 characters", not err and len(t) <= 40000, str(len(t)))
t, err = c.read(url=base + "/example.html")
check("a short page comes whole with its header", not err and t.startswith("Title: ") and "(lector:" not in t, t[:80])

# --- bytes that are not UTF-8 still give a UTF-8 message ---
t, err = c.read(url=base + "/broken.txt")
check("bytes that are not UTF-8 become U+FFFD", not err and "\ufffd" in t and "€" in t, repr(t))

# --- the errors a model can correct, and the ones that are the protocol's ---
t, err = c.read()
check("no url: an error result the model can act on", err and "url" in t)
t, err = c.read(url="ftp://example.com/")
check("not http: an error result", err and "http" in t)
t, err = c.read(url=url, max_length=5)
check("max_length too small: an error result", err and "max_length" in t)
t, err = c.read(url=url, start=-3)
check("a negative start: an error result", err and "start" in t)
a = c.request("tools/call", {"name": "write", "arguments": {}})
check("an unknown tool is a protocol error -32602", a.get("error", {}).get("code") == -32602)
a = c.request("resources/list", {})
check("an unknown method is -32601", a.get("error", {}).get("code") == -32601)
c.send_raw(b'{"jsonrpc": "2.0", "id": 99, "method": ')
a = c.answer()
check("broken JSON is -32700 with id null", a["error"]["code"] == -32700 and a["id"] is None)
c.send_raw(b'[{"jsonrpc": "2.0", "id": 100, "method": "ping"}]')
a = c.answer()
check("a batch is refused with -32600", a["error"]["code"] == -32600)
c.send_raw(b'{"jsonrpc":"2.0","id":"s\\u00e9","method":"ping"}')
a = c.answer()
check("a string id comes back as it was sent", a["id"] == "s\u00e9" and a["result"] == {})
code, rest, log = c.close()
check("closing standard input ends lector with 0 and nothing more on stdout", code == 0 and rest == b"", f"{code} {rest!r}")

# --- without --allow-private, this computer and the networks around it are refused ---
c = Client()
c.request("initialize", {"protocolVersion": "2026-07-28", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}})
for u in [base + "/example.html", f"http://localhost:{port}/example.html", "http://10.0.0.1/", "http://169.254.169.254/latest/meta-data/",
          "http://192.168.1.1/", "http://100.64.0.1/", "http://0.0.0.0/", "http://ip6-localhost/"]:
    t, err = c.read(url=u)
    check(f"refused: {u}", err and "not a public address" in t, t[:160])
# lector's addresses do not take IPv6 literals yet: refused before any connection, by the parser.
t, err = c.read(url="http://[::1]/")
check("refused: http://[::1]/ (the parser takes no IPv6 literal)", err and "not a valid port" in t, t[:160])
code, _, log = c.close()
check("an unknown revision (2026-07-28) is answered with 2025-11-25", "gets 2025-11-25" in log, log[:300])

server.shutdown()
print()
print(f"{len(failures)} failed" if failures else "all passed")
sys.exit(1 if failures else 0)
