# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""How lector-web starts: the socket it listens on, and a helper of before that a newer one replaces (docs/WEBKIT.md,
"The icon always starts the newest helper")."""
import os
import signal
import socket
import sys
import time

# lector-web.py itself (set by it), and when the newest of the helper's files was written as this one started.
MAIN = None
STARTED = None


def newest():
    """When the newest of the helper's files was written: lector-web.py and this package."""
    folder = os.path.dirname(os.path.abspath(__file__))
    paths = [MAIN] + [os.path.join(folder, name) for name in os.listdir(folder) if name.endswith(".py")]
    return max(os.stat(p).st_mtime for p in paths if p)


def mark(main):
    global MAIN, STARTED
    MAIN = main
    STARTED = newest()


def replaced():
    try:
        return newest() != STARTED
    except OSError:
        return False


def listening(path):
    """Whether a helper already answers on path."""
    probe = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    try:
        probe.connect(path)
        return True
    except OSError:
        return False
    finally:
        probe.close()


def started_at(pid):
    """When process pid started, in seconds since the epoch (proc(5): field 22 of /proc/PID/stat, in clock ticks
    since boot, and btime in /proc/stat)."""
    with open("/proc/%d/stat" % pid) as f:
        fields = f.read().rsplit(")", 1)[1].split()
    with open("/proc/stat") as f:
        boot = next(int(line.split()[1]) for line in f if line.startswith("btime "))
    return boot + int(fields[19]) / os.sysconf("SC_CLK_TCK")


def lector_running():
    """Whether a lector window of this user runs: a helper serving it is not to be replaced under it."""
    for entry in os.listdir("/proc"):
        if not entry.isdigit():
            continue
        try:
            with open("/proc/%s/comm" % entry) as f:
                name = f.read().strip()
            if name in ("lector", "lector_fast") and os.stat("/proc/" + entry).st_uid == os.getuid():
                return True
        except OSError:
            continue
    return False


def holder(path):
    """The process of this user that holds the socket bound to path: its inode from /proc/net/unix, then the process
    with that socket among its descriptors (proc(5)). Not the socket's SO_PEERCRED, which names the process that
    called listen(): with --background, the parent that went at once."""
    with open("/proc/net/unix") as f:
        inodes = {"socket:[%s]" % p[6] for p in (line.split() for line in f) if len(p) >= 8 and p[7] == path}
    for entry in os.listdir("/proc"):
        if not entry.isdigit() or int(entry) == os.getpid():
            continue
        try:
            if os.stat("/proc/" + entry).st_uid != os.getuid():
                continue
            for fd in os.listdir("/proc/%s/fd" % entry):
                if os.readlink("/proc/%s/fd/%s" % (entry, fd)) in inodes:
                    return int(entry)
        except OSError:
            continue
    return None


def stale(path):
    """The process id of the helper that answers on path if it started before this helper's file was installed and
    no lector window runs; else None."""
    try:
        pid = holder(path)
        if pid is None:
            return None
        with open("/proc/%d/cmdline" % pid, "rb") as f:
            if b"lector-web" not in f.read():
                return None
        if started_at(pid) >= newest() or lector_running():
            return None
        return pid
    except (OSError, ValueError, StopIteration):
        return None


def replace(pid):
    """Ends the helper of before, so that this newer one takes its socket."""
    try:
        os.kill(pid, signal.SIGTERM)
    except ProcessLookupError:
        return
    for _ in range(60):
        if not os.path.exists("/proc/%d" % pid):
            break
        time.sleep(0.05)
    else:
        try:
            os.kill(pid, signal.SIGKILL)
        except ProcessLookupError:
            pass
        time.sleep(0.2)
    print("lector-web: replaced the helper of before (pid %d), older than this one" % pid, file=sys.stderr, flush=True)


def listen(path):
    # systemd's socket activation: the socket is descriptor 3.
    if os.environ.get("LISTEN_PID") == str(os.getpid()) and os.environ.get("LISTEN_FDS") == "1":
        return socket.socket(fileno=3)
    if os.path.exists(path):
        if listening(path):
            old = stale(path)
            if old is not None:
                replace(old)
            elif listening(path):
                return None
        if os.path.exists(path):
            os.unlink(path)
    server = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    server.bind(path)
    os.chmod(path, 0o600)
    server.listen(8)
    return server
