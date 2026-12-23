"""An agent's work through `lector --mcp`, against a small site of ours: python3 tests/agent.py"""
import json
import os
import re
import subprocess
import time
from concurrent.futures import ThreadPoolExecutor

from lector import BIN, Agent, Checks, Site, home, running, site, until

check = Checks()
folder, env = home()
base = site()
start = time.time()
a = Agent(env, "--allow-private")
print(f"started in {time.time() - start:.1f} s")
# The agent's profile is made now, for whoever asks first; a browser cannot open before it is ready.
early = [Agent(env, "--allow-private") for _ in range(2)]
with ThreadPoolExecutor() as pool:
    first = list(pool.map(lambda one: one.call("read", url=base + "/form", live=True), early))
check("two agents at once, first thing", all("after its scripts" in r for r in first), first)
[one.end() for one in early]


def label(text, name):
    m = re.search(r"\[" + re.escape(name) + r"[^\]]*\]\[([LBF]\d+)\]", text)
    return m.group(1) if m else "none"


check("handshake", a.hello["result"]["protocolVersion"] == "2025-06-18" and a.hello["result"]["serverInfo"]["name"] == "lector", a.hello)
tools = a.ask("tools/list")["result"]["tools"]
check("five tools", [t["name"] for t in tools] == ["read", "find", "act", "tabs", "screenshot"], tools)
check("descriptions are short", len(json.dumps(tools)) < 6000, len(json.dumps(tools)))
check("unknown method", a.ask("server/discover")["error"]["code"] == -32601)
check("unknown tool", a.ask("tools/call", name="x", arguments={})["error"]["code"] == -32602)
a.send("not json")
check("not json", json.loads(a.p.stdout.readline())["error"]["code"] == -32700)
check("nothing open", a.call("read").startswith("!no page is open"))

# Reading, with no browser
r = a.call("read", url=base + "/")
check("short page whole", "# Hello" in r and "as the server sent it" in r and "Small print" not in r and "Menu entry" not in r, r)
check("menus on request", "Menu entry" in (r2 := a.call("read", all=True)) and "Small print" in r2, r2)
a.call("read", url=base + "/")
check("a link is followed without a browser", "Contents (read section=N)" in (r := a.call("act", do="click", target=label(r, "Long page"))) and "as the server sent it" in r, r)
check("budget", len(r) <= 4 * 4000 + 600, len(r))
check("section", "mark7" in (r := a.call("read", section=8)) and "mark8" not in r and r.startswith("## Chapter 7"), r)
check("find", 'section 34 "Chapter 33"' in (r := a.call("find", query="mark33")), r)
parts, at = "", 0
while at is not None:
    r = a.call("read", **{"from": at}, budget=2000)
    m = re.search(r"\n\[There is more: read from=(\d+)\]\n$", r)
    parts += r[: m.start()] if m else r
    at = int(m.group(1)) if m else None
check("parts add up", all(f"mark{i}</p>" not in parts and f"mark{i}\n" in parts for i in range(1, 41)), parts[-300:])
check("links on request", f"]: {base}/long" in (r := a.call("read", url=base + "/", links=True)), r)
check("redirect", f"URL: {base}/long" in (r := a.call("read", url=base + "/go")), r)
check("missing page", "an error page" in (r := a.call("read", url=base + "/nothing")), r)
sent = next(h for p, h in Site.seen if p == "/")
check("asks as Chrome does", "Chrome/" in sent["User-Agent"] and "zstd" in sent["Accept-Encoding"] and "text/html" in sent["Accept"], sent)

# A page that needs its scripts
r = a.call("read", url=base + "/app")
check("scripts run when needed", "# Counter" in r and "after its scripts ran" in r, r)
check("text hidden by style sheets is left out", "TRAP" not in r, r)
s = a.call("act", do="click", target=label(r, "Add"))
check("a real click, and only what changed", "Count 1 by hand" in s and "Counter" not in s, s)
check("labels stay", "Count 2 by hand" in (s := a.call("act", do="click", target=label(r, "Add"))), s)
check("shadow root", "Shadow true" in (s := a.call("act", do="click", target=label(r, "In shadow"))), s)
check("a link made of script", "Followed" in (s := a.call("act", do="click", target=label(r, "Script link"))), s)
check("dialog", "Delete all?" in (s := a.call("act", do="click", target=label(r, "Ask"))) and "Answer false" in s, s)
check("typing", "Echo salut ție entered" in (s := a.call("act", do="type", target=label(r, 'text "Echo"'), text="salut ție", enter=True)), s)
check("typing replaces", "Echo x" in (s := a.call("act", do="type", target=label(r, 'text "Echo"'), text="x")) and "salut" not in s, s)
check("key", "Echo" in (s := a.call("act", do="press", text="Backspace")), s)
check("bad key", a.call("act", do="press", text="Blah").startswith("!no key"))
check("feed", "More of the feed" in (s := a.call("act", do="scroll_down")), s)
check("screenshot", len(a.call("screenshot")) > 5000)
check("new window is a new tab", "It opened a new tab" in (s := a.call("act", do="click", target=label(r, "Window"))) and "Title: Long" in s, s)
check("tabs", "t2 (current): Long" in (s := a.call("tabs")) and "t1: App" in s, s)
check("close", "t2" not in (s := a.call("tabs", close="t2")) and "t1 (current)" in s, s)
check("stale label", a.call("act", do="click", target="B999").startswith("!the last reading"))

r = a.call("read", url=base + "/busy", live=True)
check("a counter that rolls", "\n62 views\n" in r and "\n0\n1\n" not in r, r)
check("nothing hidden to press", "Not shown" not in r and "[Picture button][B" in r and "[Like][B" in r, r)
labels = re.findall(r"\]\[([LBF]\d+)\]", r)
check("each label once", len(labels) == len(set(labels)), labels)

# A form
r = a.call("read", url=base + "/form")
check("fields", '[text "' in r and "Brașov / Cluj" in r and "(off)" in r, r)
s = a.call("act", do="type", target=re.search(r"\[(F\d+)\]", r).group(1), text="Ana")
check("a page only read starts to run first", s.startswith("Nothing was done yet") and "Your name" in s, s)
name, city, gift, secret, send = (label(s, n) for n in ('text "Your name', 'choice "City', 'checkbox "Gift', 'password "Secret', "Send"))
a.call("act", do="type", target=name, text="Ana")
check("wrong option", "Brașov / Cluj" in (s := a.call("act", do="choose", target=city, text="Iași")) and s.startswith("!"), s)
check("choose", '= "Cluj"' in (s := a.call("act", do="choose", target=city, text="cluj")), s)
check("tick", "(on)" in (s := a.call("act", do="click", target=gift)), s)
check("a password does not come back", "hunter2" not in (s := a.call("act", do="type", target=secret, text="hunter2")) and "•••" in s, s)
check("send", "who=Ana city=c gift=on secret=hunter2" in (s := a.call("act", do="click", target=send)) and "Title: Done" in s, s)
check("back", "Title: Form" in (s := a.call("act", do="back")), s)
check("forward", "Title: Done" in (s := a.call("act", do="forward")), s)
check("nowhere further", a.call("act", do="forward").startswith("!there is no page there"))

r = a.call("read", url=base + "/covered")
check("covered", 'covered by "Cookie notice"' in (s := a.call("act", do="click", target=label(r, "Buy"))), s)
a.call("act", do="click", target=label(r, "Accept"))
check("uncovered", s.startswith("!") and a.call("act", do="click", target=label(r, "Buy")).startswith("Done"))

ua = a.call("read", url=base + "/echo-ua")
brands = json.loads(re.search(r"\[\{.*\}\]", ua.replace("\\", "")).group(0)) if "[{" in ua else []
sent = next(h for p, h in Site.seen if p == "/")
check("the same brands as a real page's", brands and ", ".join(f'"{b["brand"]}";v="{b["version"]}"' for b in brands) == sent.get("sec-ch-ua"), (ua, sent.get("sec-ch-ua")))
check("not a robot by its own word", "false" in ua, ua)

# The guard, for an agent that was not let in
b = Agent(env)
for url in [base, "http://localhost/", "http://[::1]/", "http://10.0.0.1/", "http://127.0.0.1.nip.io/", "file:///etc/passwd", "nonsense"]:
    check(f"refuses {url}", (s := b.call("read", url=url)).startswith("!"), s)
check("agents do not see each other's tabs", b.call("tabs") == "No tabs are open.")
b.end()

out = subprocess.run([BIN, "--read", base + "/other"], env=env, capture_output=True, text=True, timeout=30).stdout
check("--read", out.startswith("Title: Other\n") and "# Other" in out, out)
a.end()
check("ends with its last agent", until(lambda: not (folder / "lector.sock").exists(), 10))
# Three agents at once, with no lector running yet: they share one, and it ends with the last.
folder3, env3 = home()
with ThreadPoolExecutor() as pool:
    many = list(pool.map(lambda _: Agent(env3, "--allow-private"), range(3)))
    said = list(pool.map(lambda m: m.call("read", url=base + "/app"), many))
check("three at once", all("# Counter" in s for s in said), said)
check("share one lector", len(running(folder3)) == 1, running(folder3))
for m in many:
    m.end()
check("which ends with the last", until(lambda: not running(folder3), 10), running(folder3))
check("as the first did", not running(folder), running(folder))

# lector ends under an agent, as when it is updated: the agent's pipe finds the next one, and introduces it again.
folder4, env4 = home()
d = Agent(env4, "--allow-private")
d.call("read", url=base + "/other")
old = running(folder4)
os.kill(old[0], 9)
said = d.ask("tools/call", name="read", arguments={"url": base + "/other"})
check("an agent outlives its lector", "result" in said or "started anew" in said["error"]["message"], said)
check("and reads on", "# Other" in (said := d.call("read", url=base + "/other")), said)
check("with a new one", running(folder4) and running(folder4) != old, (old, running(folder4)))
d.end()

# CEF writes the first when a page that showed a dialog closes; nothing is wrong. The second comes on a Mac, from a
# program signed for this computer only.
known = ("Default dialog implementation", "Unable to derive validation category")
log = [l for l in (folder / "log").read_text().splitlines() if l.strip() and not any(k in l for k in known)]
check("quiet log", not log, "\n".join(log))
check.done()
