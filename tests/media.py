"""H.264 with AAC plays, which most videos outside YouTube are, and YouTube's live streams. Needs ffmpeg: python3 tests/media.py"""
import base64
import pathlib
import subprocess

from lector import PAGES, Agent, Checks, home, scratch, site, until

check = Checks()
folder, env = home()
file = pathlib.Path(scratch("lector-media-")) / "clip.mp4"
subprocess.run(["ffmpeg", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc=size=320x180:rate=25", "-f", "lavfi", "-i", "sine", "-t", "2",
                "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", str(file)], check=True)
PAGES["/clip"] = """<title>Clip</title><h1>Clip</h1><p id=can></p><p id=was>waiting</p><script>
const v = document.createElement('video'), type = c => MediaSource.isTypeSupported('video/mp4; codecs="' + c + '"');
can.textContent = 'H.264 ' + type('avc1.640028') + ', AAC ' + type('mp4a.40.2');
v.onended = () => was.textContent = `played ${v.videoWidth}x${v.videoHeight}, sound ${v.webkitAudioDecodedByteCount > 0}`;
v.onerror = () => was.textContent = 'failed: ' + v.error.message;
v.muted = true; document.body.append(v);
v.src = URL.createObjectURL(new Blob([Uint8Array.from(atob('DATA'), c => c.charCodeAt(0))], { type: 'video/mp4' })); v.play();
</script>""".replace("DATA", base64.b64encode(file.read_bytes()).decode())
a = Agent(env, "--allow-private")
a.call("read", url=site() + "/clip", live=True)
said = until(lambda: "waiting" not in (s := a.call("read")) and s, 15) or a.call("read")
check("offered to sites", "H.264 true, AAC true" in said, said)
check("plays, with its sound", "played 320x180, sound true" in said, said)
a.end()
check.done()
