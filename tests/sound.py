"""A page is heard, even where the desktop keeps "Chromium" silent. On a sound server of its own (PipeWire), with
nothing to hear: python3 tests/sound.py"""
import json
import os
import subprocess
import time

from lector import BIN, PAGES, Checks, home, scratch, site, until

PAGES["/sound"] = """<title>Sound</title><button style="width:600px;height:400px" onclick="
const c = new AudioContext(), o = c.createOscillator(); o.connect(c.destination); o.start()">Play</button>"""

check = Checks()
folder, env = home()
base = site()
runtime = scratch("lector-sound-")
(folder / ".local/state/wireplumber").mkdir(parents=True)
(folder / ".local/state/wireplumber/stream-properties").write_text(
    '[stream-properties]\nOutput/Audio:application.name:Chromium={"channelMap":["FL", "FR"], "channelVolumes":[1.0, 1.0], "mute":false, "volume":0.0}\n')
(folder / ".config/wireplumber/wireplumber.conf.d").mkdir(parents=True)
(folder / ".config/wireplumber/wireplumber.conf.d/none.conf").write_text(
    "wireplumber.profiles = { main = { hardware.audio = disabled hardware.bluetooth = disabled hardware.video-capture = disabled } }")
sound = dict(env, HOME=str(folder), XDG_RUNTIME_DIR=runtime, DBUS_SESSION_BUS_ADDRESS="unix:path=/nonexistent")
for name in ("XDG_STATE_HOME", "XDG_CONFIG_HOME", "PIPEWIRE_RUNTIME_DIR", "PULSE_RUNTIME_PATH"):
    sound.pop(name, None)
quiet = {"env": sound, "stdin": subprocess.PIPE, "stdout": subprocess.DEVNULL, "stderr": subprocess.DEVNULL}
sink = "{ factory.name=support.null-audio-sink node.name=nothing media.class=Audio/Sink object.linger=true audio.position=[FL FR] }"
started = []
for command in (["pipewire"], ["wireplumber"], ["pipewire-pulse"], ["pw-cli", "-m", "create-node", "adapter", sink]):
    started.append(subprocess.Popen(command, **quiet))
    time.sleep(0.8)
number = 600 + os.getpid() % 300
started.append(subprocess.Popen(["Xvfb", f":{number}", "-screen", "0", "1200x860x24"], stderr=subprocess.DEVNULL))
time.sleep(0.8)


def streams():
    """The name and the volume of what plays."""
    found = []
    for o in json.loads(subprocess.run(["pw-dump"], env=sound, capture_output=True, text=True).stdout or "[]"):
        info = o.get("info") or {}
        props = info.get("props") or {}
        if props.get("media.class") == "Stream/Output/Audio" and info.get("state") == "running":
            found += [(props.get("application.id"), p["volume"]) for p in info["params"].get("Props", []) if "volume" in p]
    return found


env.update(DISPLAY=f":{number}", XDG_RUNTIME_DIR=runtime)
p = subprocess.Popen([BIN, "--password-store=basic", base + "/sound"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
until(lambda: "Sound" in (folder / "session.json").read_text() if (folder / "session.json").exists() else False)
time.sleep(0.5)
subprocess.run(["xdotool", "mousemove", "200", "300", "click", "1"], env=env)
check("the page plays", until(streams), streams())
time.sleep(0.5)
check("as lector, and is heard", streams() == [("lector", 1.0)], streams())
p.terminate()
p.wait(10)
for s in reversed(started):
    s.terminate()
check.done()
