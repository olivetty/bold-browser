"""Real sites: what an agent gets from each, and what the window's tabs weigh. Needs the network: python3 tests/real.py [FOLDER]

Nothing here passes or fails: sites change. It prints a table to read.
"""
import glob
import json
import os
import re
import subprocess
import sys
import threading
import time

from lector import BIN, Agent, home, until

SITES = ["https://en.wikipedia.org/wiki/Romania", "https://developer.mozilla.org/en-US/docs/Web/JavaScript", "https://github.com/servo/servo", "https://hotnews.ro", "https://react.dev",
         "https://www.bbc.com/news", "https://www.digi24.ro", "https://www.theverge.com", "https://www.youtube.com", "https://news.ycombinator.com"]
MORE = ["https://www.emag.ro/laptopuri/c", "https://www.reddit.com/r/rust/", "https://docs.rs/serde/latest/serde/", "https://stackoverflow.com/questions/11227809", "https://x.com/rustlang"]


def tree(pid):
    children = {}
    for path in glob.glob("/proc/[0-9]*/stat"):
        try:
            parent = int(open(path).read().rsplit(")", 1)[1].split()[1])
            children.setdefault(parent, []).append(int(path.split("/")[2]))
        except OSError:
            pass
    found, todo = [], [pid]
    while todo:
        found.append(todo.pop())
        todo += children.get(found[-1], [])
    return found


def weight(pid):
    """Memory in MB, shared pages counted once (PSS)."""
    total = 0
    for p in tree(pid):
        try:
            total += sum(int(l.split()[1]) for l in open(f"/proc/{p}/smaps_rollup") if l.startswith("Pss:"))
        except OSError:
            pass
    return total // 1024


def agents():
    folder, env = home()
    env.pop("LECTOR_SHIELDS")
    table = []

    def read(urls):
        a = Agent(env)
        for url in urls:
            start = time.time()
            said = a.call("read", url=url, new_tab=True)
            how = re.search(r"\nTab \w+, (.*), about (\d+) tokens", said)
            table.append(f"{url[8:50]:42} {time.time() - start:5.1f} s  {how.group(2) if how else '-':>6} tokens  answer {len(said) // 4:5}  {how.group(1) if how else said[:90]}")
        a.end()

    all_sites = SITES + MORE
    threads = [threading.Thread(target=read, args=(all_sites[i::3],)) for i in range(3)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    print("\n".join(sorted(table)))


def tabs(pictures):
    folder, env = home()
    env.pop("LECTOR_SHIELDS")
    number = 600 + os.getpid() % 300
    screen = subprocess.Popen(["Xvfb", f":{number}", "-screen", "0", "1200x860x24"], stderr=subprocess.DEVNULL)
    time.sleep(0.8)
    env["DISPLAY"] = f":{number}"
    p = subprocess.Popen([BIN, "--password-store=basic", SITES[0]], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    until(lambda: (folder / "lector.sock").exists())
    time.sleep(4)
    print(f"window, 1 tab: {weight(p.pid)} MB")
    for url in SITES[1:]:
        subprocess.run([BIN, url], env=env)
        time.sleep(2.5)
    if pictures:
        subprocess.run(["import", "-window", "root", pictures + "/real.png"], env=env)
    print(f"window, 10 tabs, just opened: {weight(p.pid)} MB")
    time.sleep(30)
    print(f"window, 10 tabs, 30 s later: {weight(p.pid)} MB")
    p.terminate()
    p.wait(8)
    screen.terminate()


if __name__ == "__main__":
    pictures = sys.argv[1] if len(sys.argv) > 1 else ""
    both = [threading.Thread(target=agents), threading.Thread(target=tabs, args=(pictures,))]
    [t.start() for t in both]
    [t.join() for t in both]
