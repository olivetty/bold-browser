#!/usr/bin/env python3
# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""The "100 browsers at once" benchmark: every page of bench/corpus/urls.txt opened at the same moment, one process
per page, by lector or by headless Chrome; or one after the other.

    python3 bench/run100.py lector parallel  OUT      # 100 lector processes at once
    python3 bench/run100.py lector serial    OUT      # one at a time
    python3 bench/run100.py chrome parallel  OUT      # 100 headless Chromes at once, each with its own profile
    python3 bench/run100.py chrome serial    OUT
    python3 bench/run100.py report OUT                # the tables, from what the runs left in OUT

Each process gets its own session, so that its whole tree can be measured and stopped. Measured per page: wall
time, CPU time (user + system, the tree's), the peak memory of its largest process (ru_maxrss). Measured for the
run: the whole wall time, and memory twice, since each way flatters someone: the sum of the resident memory of all
the run's processes (counts shared pages once per process, which overstates Chrome), and how much the machine's
available memory fell (counts everything once, including noise from the rest of the machine). A watchdog stops the
run if available memory falls under 8 GB.

Chrome's DOM after scripts is turned into Markdown by lector itself (--stdin), so both columns of text come from the
same converter: what differs is only whether scripts ran. Tokens are estimated as characters / 4; no tokenizer is
called.
"""

import json
import os
import re
import resource
import signal
import subprocess
import sys
import tempfile
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
LECTOR = os.environ.get("LECTOR", os.path.join(HERE, "..", "bazel-bin", "lector"))
CHROME = os.environ.get("CHROME", "google-chrome")
TIMEOUT = 60.0
FLOOR_KB = 8 * 1024 * 1024


def pages():
    out = []
    for line in open(os.path.join(HERE, "corpus", "urls.txt"), encoding="utf-8"):
        if line.strip() and not line.startswith("#"):
            kind, url = line.rstrip("\n").split("\t")
            out.append((kind, url))
    return out


def meminfo_available_kb():
    for line in open("/proc/meminfo"):
        if line.startswith("MemAvailable:"):
            return int(line.split()[1])
    return 0


class Watch(threading.Thread):
    """Samples, every 100 ms, the resident memory of the run's sessions and the machine's available memory."""

    def __init__(self):
        super().__init__(daemon=True)
        self.sessions = set()
        self.lock = threading.Lock()
        self.stop = False
        self.start_available = meminfo_available_kb()
        self.min_available = self.start_available
        self.peak_rss_kb = 0
        self.peak_processes = 0
        self.tripped = False
        self.page_kb = resource.getpagesize() // 1024

    def run(self):
        while not self.stop:
            with self.lock:
                sessions = set(self.sessions)
            total, count = 0, 0
            for name in os.listdir("/proc"):
                if not name.isdigit():
                    continue
                try:
                    stat = open(f"/proc/{name}/stat").read()
                except OSError:
                    continue
                fields = stat[stat.rfind(")") + 2:].split()
                # After the name: state ppid pgrp session ... rss is field 24 of stat, 22 after the name.
                if int(fields[3]) in sessions:
                    total += int(fields[21]) * self.page_kb
                    count += 1
            self.peak_rss_kb = max(self.peak_rss_kb, total)
            self.peak_processes = max(self.peak_processes, count)
            available = meminfo_available_kb()
            self.min_available = min(self.min_available, available)
            if available < FLOOR_KB and not self.tripped:
                self.tripped = True
                for s in sessions:
                    try:
                        os.killpg(s, signal.SIGKILL)
                    except OSError:
                        pass
            time.sleep(0.1)


def command(tool, url, i, profiles):
    if tool == "lector":
        return [LECTOR, "-v", url]
    return [CHROME, "--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check",
            "--disable-extensions", "--disable-sync", "--mute-audio", "--disable-background-networking",
            f"--user-data-dir={profiles}/p{i}", "--virtual-time-budget=5000", "--dump-dom", url]


def launch(tool, i, url, out, profiles, watch, results):
    ext = "md" if tool == "lector" else "html"
    t0 = time.monotonic()
    p = subprocess.Popen(command(tool, url, i, profiles), stdout=open(f"{out}/{i:03d}.{ext}", "wb"),
                         stderr=open(f"{out}/{i:03d}.err", "wb"), stdin=subprocess.DEVNULL, start_new_session=True)
    with watch.lock:
        watch.sessions.add(p.pid)
    def kill():
        try:
            os.killpg(p.pid, signal.SIGKILL)
        except OSError:
            pass
    timer = threading.Timer(TIMEOUT, kill)
    timer.start()
    _, status, usage = os.wait4(p.pid, 0)
    wall = time.monotonic() - t0
    timer.cancel()
    try:
        os.killpg(p.pid, signal.SIGKILL)  # what the browser left behind
    except OSError:
        pass
    with watch.lock:
        watch.sessions.discard(p.pid)
    results[i] = {
        "exit": os.waitstatus_to_exitcode(status),
        "timed_out": wall >= TIMEOUT - 0.05,
        "wall_ms": wall * 1000,
        "cpu_ms": (usage.ru_utime + usage.ru_stime) * 1000,
        "maxrss_kb": usage.ru_maxrss,
    }


def run(tool, mode, out):
    os.makedirs(out, exist_ok=True)
    folder = f"{out}/{tool}-{mode}"
    os.makedirs(folder, exist_ok=True)
    profiles = tempfile.mkdtemp(prefix="bench-chrome-")
    todo = pages()
    results = {}
    watch = Watch()
    watch.start()
    t0 = time.monotonic()
    if mode == "parallel":
        threads = [threading.Thread(target=launch, args=(tool, i, url, folder, profiles, watch, results))
                   for i, (_, url) in enumerate(todo)]
        for t in threads:
            t.start()
        for t in threads:
            t.join()
    else:
        for i, (_, url) in enumerate(todo):
            launch(tool, i, url, folder, profiles, watch, results)
            if watch.tripped:
                break
    total = time.monotonic() - t0
    watch.stop = True
    watch.join()
    subprocess.run(["rm", "-rf", profiles])
    run_info = {
        "tool": tool, "mode": mode, "pages": len(todo), "wall_s": total,
        "peak_rss_sum_mb": watch.peak_rss_kb / 1024, "peak_processes": watch.peak_processes,
        "available_drop_mb": (watch.start_available - watch.min_available) / 1024,
        "stopped_by_watchdog": watch.tripped,
        "per_page": [dict(results.get(i, {}), kind=k, url=u) for i, (k, u) in enumerate(todo)],
    }
    json.dump(run_info, open(f"{folder}/run.json", "w"), indent=1)
    print(f"{tool} {mode}: {len(todo)} pages in {total:.1f} s; peak {watch.peak_processes} processes, "
          f"{watch.peak_rss_kb / 1024:.0f} MB resident in all, available memory fell {run_info['available_drop_mb']:.0f} MB"
          + ("; STOPPED BY THE WATCHDOG" if watch.tripped else ""))


# --- reading what the runs left ---------------------------------------------------------------------------------

WALLS = re.compile(r"enable javascript|javascript is (disabled|required)|just a moment|verify you are human|captcha|"
                   r"access denied|are you a robot|unusual traffic|checking your browser|attention required", re.I)


def text_of(md):
    """The page's text without lector's header, its status note and the list of link addresses."""
    cut = md.find("\n[1]: ")
    body = md[:cut] if cut >= 0 else md
    lines = [l for l in body.split("\n") if not l.startswith(("Title: ", "URL: ", "> The server answered"))]
    return "\n".join(lines).strip()


def status_of(md):
    m = re.search(r"^> The server answered with status (\d+)\.", md, re.M)
    return int(m.group(1)) if m else 200


def judge(md, exit_code, err):
    if exit_code != 0:
        return "failed"
    text = text_of(md)
    if WALLS.search(text[:3000]) and len(text) < 6000:
        return "wall"  # a bot check or "turn on JavaScript"
    if len(text) < 300:
        return "empty"
    return "text"


def pct(values, q):
    v = sorted(values)
    return v[min(len(v) - 1, int(round(q * (len(v) - 1))))] if v else 0


def report(out):
    runs = {}
    for name in sorted(os.listdir(out)):
        f = f"{out}/{name}/run.json"
        if os.path.exists(f):
            runs[name] = json.load(open(f))
    lines = ["| Run | Pages done | Whole run | Median page | 95th pct page | CPU, all pages | Peak processes | "
             "Resident, all at peak | Available memory fell by | Median page peak |",
             "|---|---|---|---|---|---|---|---|---|---|"]
    verdicts = {}
    for name, r in runs.items():
        pp = [p for p in r["per_page"] if "wall_ms" in p]
        walls = [p["wall_ms"] for p in pp]
        lines.append(
            f"| {name} | {sum(1 for p in pp if p['exit'] == 0)} of {r['pages']}"
            + (" (watchdog)" if r["stopped_by_watchdog"] else "")
            + f" | {r['wall_s']:.1f} s | {pct(walls, .5):.0f} ms | {pct(walls, .95):.0f} ms | "
            f"{sum(p['cpu_ms'] for p in pp) / 1000:.1f} s | {r['peak_processes']} | {r['peak_rss_sum_mb']:.0f} MB | "
            f"{r['available_drop_mb']:.0f} MB | {pct([p['maxrss_kb'] for p in pp], .5) / 1024:.1f} MB |")
        tool = name.split("-")[0]
        for i, p in enumerate(r["per_page"]):
            ext = "md" if tool == "lector" else "html"
            path = f"{out}/{name}/{i:03d}.{ext}"
            if not os.path.exists(path) or "exit" not in p:
                continue
            if tool == "chrome":
                md_path = f"{out}/{name}/{i:03d}.chrome.md"
                if not os.path.exists(md_path):
                    with open(path, "rb") as h, open(md_path, "wb") as o:
                        subprocess.run([LECTOR, "--stdin", p["url"]], stdin=h, stdout=o, stderr=subprocess.DEVNULL)
                md = open(md_path, encoding="utf-8", errors="replace").read()
            else:
                md = open(path, encoding="utf-8", errors="replace").read()
            err = open(f"{out}/{name}/{i:03d}.err", errors="replace").read()
            verdicts.setdefault(name, {})[i] = (judge(md, p["exit"], err), len(text_of(md)), len(md), status_of(md),
                                                p["kind"], p["url"])
    lines.append("")
    for name, v in verdicts.items():
        counts = {}
        for verdict, *_ in v.values():
            counts[verdict] = counts.get(verdict, 0) + 1
        text_chars = sum(x[1] for x in v.values() if x[0] == "text")
        all_chars = sum(x[2] for x in v.values() if x[0] == "text")
        lines.append(f"- **{name}**: {counts.get('text', 0)} pages with text, {counts.get('empty', 0)} empty, "
                     f"{counts.get('wall', 0)} behind a bot check or a JavaScript wall, {counts.get('failed', 0)} failed. "
                     f"On the pages with text: {text_chars / max(1, counts.get('text', 1)):,.0f} characters of text on "
                     f"average, {all_chars / 4 / max(1, counts.get('text', 1)):,.0f} tokens with the links (characters / 4).")
    # Without scripts against with: the same converter on both.
    lp = next((v for n, v in verdicts.items() if n.startswith("lector")), None)
    cp = next((v for n, v in verdicts.items() if n.startswith("chrome")), None)
    if lp and cp:
        lines += ["", "| Kind | Pages | lector has text | Chrome has text | lector has under a third of Chrome's text |",
                  "|---|---|---|---|---|"]
        kinds = {}
        for i, (verdict, chars, _, _, kind, url) in lp.items():
            c = cp.get(i)
            k = kinds.setdefault(kind, [0, 0, 0, 0])
            k[0] += 1
            k[1] += verdict == "text"
            k[2] += bool(c and c[0] == "text")
            k[3] += bool(c and c[0] == "text" and chars < c[1] / 3)
        for kind, k in sorted(kinds.items()):
            lines.append(f"| {kind} | {k[0]} | {k[1]} | {k[2]} | {k[3]} |")
        t = [sum(k[j] for k in kinds.values()) for j in range(4)]
        lines.append(f"| **all** | {t[0]} | {t[1]} | {t[2]} | {t[3]} |")
        lines += ["", "Pages where Chrome found text and lector found under a third of it (scripts needed, or lector "
                  "was turned away):", ""]
        for i, (verdict, chars, _, status, kind, url) in sorted(lp.items()):
            c = cp.get(i)
            if c and c[0] == "text" and chars < c[1] / 3:
                lines.append(f"- {kind}: {url} ({verdict}, status {status}; {chars:,} vs {c[1]:,} characters)")
    text = "\n".join(lines)
    open(f"{out}/summary.md", "w").write(text + "\n")
    print(text)


if __name__ == "__main__":
    if sys.argv[1] == "report":
        report(sys.argv[2])
    else:
        run(sys.argv[1], sys.argv[2], sys.argv[3])
