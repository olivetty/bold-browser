# Copyright 2026 olivetty (https://github.com/olivetty)
# SPDX-License-Identifier: AGPL-3.0-only
"""What an agent asks of a page through lector's window (docs/CONTROL.md): lector asks
`ask ID TAB WHAT ARGUMENT... LENGTH`, then LENGTH bytes, and this module answers `answer ID KIND LENGTH`, then the
body; KIND is text, png or error.

The elements an agent can act on are numbered by `snapshot`, as Playwright's and Chrome DevTools' MCP servers number
theirs; the numbers are kept in a JavaScript world of lector's own (WebKit's script worlds), which the page's
scripts cannot see, and hold until the next snapshot or the next page. A click is a button press and release given to
the view inside this process, at the element's middle after it was scrolled into view, as a person's click comes to
WebKit; typing goes through the editing command a keyboard's text takes (insertText); keys are key events given to
the view. Nothing reaches the desktop or another program. The console and the network are recorded from the first
time an agent asks, for the pages that load after."""
import io
import json
import os
import subprocess
import time

from gi.repository import Gdk, GLib, Gtk, WebKit2

WORLD = "lector"
# Whether an agent asked for the console or the network once: then every view records them.
recording = {"console": False, "network": False}

SNAPSHOT = r"""(function(){
var sel='a[href],button,input,select,textarea,summary,[role=button],[role=link],[role=checkbox],[role=radio],[role=tab],'+
 '[role=menuitem],[role=option],[role=switch],[role=combobox],[role=textbox],[role=searchbox],[contenteditable=""],'+
 '[contenteditable=true],[onclick]';
var els=document.querySelectorAll(sel), out=[], refs=[null], H=innerHeight;
for (var i=0;i<els.length && refs.length<=400;i++){
 var e=els[i], r=e.getBoundingClientRect();
 if (r.width<=0||r.height<=0) continue;
 var cs=getComputedStyle(e); if (cs.visibility=='hidden'||cs.display=='none') continue;
 var tag=e.tagName.toLowerCase(), role=e.getAttribute('role')||(tag=='a'?'link':tag=='input'?(e.type||'text'):tag);
 var name=(e.getAttribute('aria-label')||e.innerText||(tag=='input'&&e.type!='password'?e.value:'')||e.placeholder||
  e.title||e.getAttribute('alt')||'').replace(/\s+/g,' ').trim().slice(0,80);
 var more='';
 if (tag=='a') more+=' -> '+String(e.href).slice(0,150);
 if ((tag=='input'||tag=='textarea')&&e.type!='password'&&e.value) more+=' value="'+String(e.value).slice(0,60)+'"';
 if (e.checked) more+=' checked';
 if (e.disabled) more+=' disabled';
 if (r.bottom<0||r.top>H) more+=' (out of view)';
 refs.push(e);
 out.push('['+(refs.length-1)+'] '+role+' "'+name+'"'+more);
}
window.__lectorRefs=refs;
return location.href+'\n'+document.title+'\n'+(refs.length-1)+' elements an agent can act on\n'+out.join('\n');
})()"""

# The middle of element N, after it was scrolled into view, in the view's pixels, and what is on top there.
WHERE = r"""(function(n){
var e=(window.__lectorRefs||[])[n];
if (!e||!e.isConnected) return 'stale';
e.scrollIntoView({block:'center',inline:'center'});
var r=e.getBoundingClientRect(), x=r.left+r.width/2, y=r.top+r.height/2, top=document.elementFromPoint(x,y);
var covered=top&&top!==e&&!e.contains(top)&&!top.contains(e);
return JSON.stringify([x,y,covered?(top.tagName.toLowerCase()+' '+(top.innerText||'').replace(/\s+/g,' ').trim().slice(0,60)):'']);
})(%d)"""

TYPE = r"""(function(n,text){
var e=n>0?(window.__lectorRefs||[])[n]:document.activeElement;
if (!e||!e.isConnected) return 'stale';
e.scrollIntoView({block:'center'}); e.focus();
if (e.select) e.select();
else if (e.isContentEditable){var s=getSelection(),r=document.createRange();r.selectNodeContents(e);s.removeAllRanges();s.addRange(r);}
var ok=document.execCommand('insertText',false,text);
if (!ok&&'value' in e){
 var p=Object.getPrototypeOf(e), d=Object.getOwnPropertyDescriptor(p,'value');
 if (d&&d.set) d.set.call(e,text); else e.value=text;
 e.dispatchEvent(new Event('input',{bubbles:true})); e.dispatchEvent(new Event('change',{bubbles:true}));
}
return 'value' in e?String(e.value).slice(0,200):String(e.innerText).slice(0,200);
})(%d,%s)"""

SCROLL = r"""(function(by){
var s=document.scrollingElement||document.documentElement;
if (by=='top') scrollTo(0,0); else if (by=='bottom') scrollTo(0,s.scrollHeight); else scrollBy(0,Number(by)||0);
return 'at '+Math.round(scrollY)+' px of '+Math.max(0,s.scrollHeight-innerHeight);
})(%s)"""

CONSOLE_HOOK = r"""(function(){
if (window.__lectorConsole) return;
var log=[];
Object.defineProperty(window,'__lectorConsole',{value:log,enumerable:false});
function add(level,text){log.push([level,Math.round(performance.now()),String(text).slice(0,500)]);if(log.length>300)log.shift();}
['log','info','warn','error','debug'].forEach(function(k){
 var o=console[k];
 console[k]=function(){
  try{add(k,Array.prototype.map.call(arguments,function(a){try{return typeof a=='string'?a:JSON.stringify(a)}catch(x){return String(a)}}).join(' '));}catch(x){}
  return o.apply(this,arguments);
 };
});
addEventListener('error',function(e){add('error',(e.message||'')+' at '+(e.filename||'')+':'+(e.lineno||0));});
addEventListener('unhandledrejection',function(e){add('error','unhandled rejection: '+String(e.reason));});
})();"""

KEYS = {"enter": "Return", "return": "Return", "escape": "Escape", "esc": "Escape", "tab": "Tab",
        "backspace": "BackSpace", "delete": "Delete", "arrowup": "Up", "arrowdown": "Down", "arrowleft": "Left",
        "arrowright": "Right", "up": "Up", "down": "Down", "left": "Left", "right": "Right", "pageup": "Page_Up",
        "pagedown": "Page_Down", "home": "Home", "end": "End", "space": "space", "insert": "Insert"}
MODIFIERS = {"control": Gdk.ModifierType.CONTROL_MASK, "ctrl": Gdk.ModifierType.CONTROL_MASK,
             "shift": Gdk.ModifierType.SHIFT_MASK, "alt": Gdk.ModifierType.MOD1_MASK,
             "meta": Gdk.ModifierType.SUPER_MASK, "super": Gdk.ModifierType.SUPER_MASK}


def hold(content):
    """Keeps lector's script world for as long as the helper runs: WebKit makes a named world anew for each script
    unless something holds it, and the elements' numbers live there (measured: a value set in one script was gone
    in the next, and kept with this)."""
    content.add_script(WebKit2.UserScript.new_for_world("", WebKit2.UserContentInjectedFrames.TOP_FRAME,
                                                        WebKit2.UserScriptInjectionTime.END, WORLD, None, None))


def reply(win, id, kind, body):
    if isinstance(body, str):
        body = body.encode("utf-8")
    win.send(["answer", id, kind, len(body)], body)


def evaluate(v, script, done, world=WORLD):
    """Runs `script` in the page (in lector's own world unless `world` is None); done(text) or done(None, why)."""
    def finished(view, result, data):
        try:
            done(view.evaluate_javascript_finish(result).to_string())
        except GLib.Error as e:
            done(None, e.message)
    v.evaluate_javascript(script, -1, world, None, None, finished, None)


BUTTONS = {"left": (1, Gdk.ModifierType.BUTTON1_MASK), "middle": (2, Gdk.ModifierType.BUTTON2_MASK),
           "right": (3, Gdk.ModifierType.BUTTON3_MASK)}


def mouse(v, x, y, click=True, button="left"):
    """A click at x, y of the view with `button` (left, middle or right): a move, a press and a release, given to the
    view in this process; only the move without `click`."""
    number, mask = BUTTONS[button]
    window = v.get_window()
    seat = Gdk.Display.get_default().get_default_seat()
    ox, oy = window.get_origin()[1:]
    now = Gtk.get_current_event_time()
    kinds = (Gdk.EventType.MOTION_NOTIFY, Gdk.EventType.BUTTON_PRESS, Gdk.EventType.BUTTON_RELEASE)
    for kind in kinds if click else kinds[:1]:
        e = Gdk.Event.new(kind)
        e.window = window
        e.send_event = 1
        e.time = now
        e.x, e.y = float(x), float(y)
        e.x_root, e.y_root = float(ox + x), float(oy + y)
        if kind != Gdk.EventType.MOTION_NOTIFY:
            e.button = number
            e.state = mask if kind == Gdk.EventType.BUTTON_RELEASE else 0
        e.set_device(seat.get_pointer())
        Gtk.main_do_event(e)


def key(v, name):
    """Presses and releases a key, as "Enter", "a" or "Control+a", in the view. Whether the name was known."""
    parts = name.split("+")
    state = 0
    for m in parts[:-1]:
        if m.lower() not in MODIFIERS:
            return False
        state |= MODIFIERS[m.lower()]
    last = parts[-1]
    if len(last) == 1:
        keyval = Gdk.unicode_to_keyval(ord(last))
    else:
        keyval = Gdk.keyval_from_name(KEYS.get(last.lower(), last))
    if keyval in (0, Gdk.KEY_VoidSymbol):
        return False
    seat = Gdk.Display.get_default().get_default_seat()
    found, entries = Gdk.Keymap.get_for_display(Gdk.Display.get_default()).get_entries_for_keyval(keyval)
    v.grab_focus()
    for kind in (Gdk.EventType.KEY_PRESS, Gdk.EventType.KEY_RELEASE):
        e = Gdk.Event.new(kind)
        e.window = v.get_window()
        e.send_event = 1
        e.time = Gtk.get_current_event_time()
        e.keyval = keyval
        e.state = state
        if found and entries:
            e.hardware_keycode = entries[0].keycode
            e.group = entries[0].group
        e.set_device(seat.get_keyboard())
        Gtk.main_do_event(e)
    return True


def settled(win, tab, v, then, waited=0):
    """Calls then() once the view stopped loading (15 s at most), half a second after, so that lector has the page's
    HTML when the agent reads it."""
    if win.views.get(tab) is not v:
        then()
    elif v.is_loading() and waited < 15000:
        GLib.timeout_add(100, lambda: (settled(win, tab, v, then, waited + 100), False)[1])
    else:
        GLib.timeout_add(500 if waited else 0, lambda: (then(), False)[1])


def where_now(win, tab, v, popups):
    text = "now: %s\ntitle: %s\nloading: %s\n" % (v.get_uri(), v.get_title() or "", "yes" if v.is_loading() else "no")
    if win.popups > popups:
        text += "the page opened a new tab: see window_tabs\n"
    return text


def process_memory(pid):
    """The proportional memory (PSS) of a process, in MB, or None."""
    try:
        for line in open("/proc/%d/smaps_rollup" % pid):
            if line.startswith("Pss:"):
                return int(line.split()[1]) // 1024
    except OSError:
        return None


def children(pid):
    found = []
    for d in os.listdir("/proc"):
        if not d.isdigit():
            continue
        try:
            stat = open("/proc/%s/stat" % d).read()
        except OSError:
            continue
        if int(stat[stat.rindex(")") + 2:].split()[1]) == pid:
            found.append((int(d), stat[stat.index("(") + 1:stat.rindex(")")]))
    return found


def card_memory():
    """MiB of the graphics card that each process holds, from nvidia-smi; None without it."""
    try:
        table = subprocess.run(["nvidia-smi"], capture_output=True, text=True, timeout=3).stdout
    except (OSError, subprocess.SubprocessError):
        return None
    held = {}
    for f in (line.split() for line in table.splitlines()):
        if len(f) > 6 and f[-2].endswith("MiB") and f[4].isdigit():
            held[int(f[4])] = held.get(int(f[4]), 0) + int(f[-2][:-3])
    return held


def resources(win):
    me = os.getpid()
    card = card_memory()
    kids = children(me)
    lines = []
    total = 0
    for pid, name in [(me, "lector-web (the helper)")] + kids:
        mb = process_memory(pid) or 0
        total += mb
        gpu = "" if card is None else ", %d MiB of the graphics card" % card.get(pid, 0)
        lines.append("  %-26s pid %-8d %5d MB%s" % (name, pid, mb, gpu))
    web = sum(1 for _, n in kids if n.startswith("WebKitWebProce"))
    gpu = "" if card is None else "; %d MiB of the graphics card" % sum(card.get(p, 0) for p in [me] + [k for k, _ in kids])
    head = "the helper and its WebKit processes: %d MB (PSS, shared pages counted once)%s; %d web processes\n" % (total, gpu, web)
    tabs = "this window's pages: %d alive (%s), %d asleep (their process freed until shown again); %d windows on this helper\n" % (
        len(win.views), " ".join(sorted(win.views)), len(win.asleep), len(win.helper.windows))
    return head + "\n".join(lines) + "\n" + tabs


def record(win, tab, v):
    """Records the console (through a script in the page's own world) and the network of view v, once asked."""
    if recording["network"] and not getattr(v, "_lector_network", False):
        v._lector_network = True
        log = win.network.setdefault(tab, [])

        def started(view, resource, request):
            entry = {"uri": resource.get_uri(), "method": request.get_http_method() or "GET", "at": time.monotonic(),
                     "status": 0, "mime": "", "size": 0, "ms": 0, "failed": ""}
            log.append(entry)
            if len(log) > 500:
                del log[0]

            def finished(r):
                response = r.get_response()
                if response is not None:
                    entry["status"] = response.get_status_code()
                    entry["mime"] = response.get_mime_type() or ""
                    entry["size"] = response.get_content_length()
                entry["ms"] = int((time.monotonic() - entry["at"]) * 1000)
            resource.connect("finished", finished)
            resource.connect("failed", lambda r, error: entry.update(failed=error.message))

        def changed(view, event):
            if event == WebKit2.LoadEvent.STARTED:
                log.clear()
        v.connect("resource-load-started", started)
        v.connect("load-changed", changed)


def ask(win, id, tab, what, args, body):
    v = win.views.get(tab)
    arg = args[0] if args else ""
    if v is None:
        reply(win, id, "error", "the page of the tab in front is not loaded yet: wait, or select the tab again")
        return
    if what == "resources":
        reply(win, id, "text", resources(win))
    elif what == "snapshot":
        evaluate(v, SNAPSHOT, lambda text, why=None: reply(win, id, "error", why) if text is None else reply(win, id, "text", text))
    elif what == "click":
        popups = win.popups
        button = args[1] if len(args) > 1 and args[1] in BUTTONS else "left"

        def placed(text, why=None):
            if text is None or text == "stale":
                reply(win, id, "error", why or "element %s is no longer on the page: take a new window_snapshot" % arg)
                return
            x, y, covered = json.loads(text)
            mouse(v, x, y, button=button)
            note = "clicked element %s at %d, %d%s\n" % (arg, x, y, "" if button == "left" else " with the %s button" % button)
            if covered:
                note += "something else was on top of it there, and took the click: %s\n" % covered
            GLib.timeout_add(700, lambda: (settled(win, tab, v, lambda: reply(win, id, "text", note + where_now(win, tab, v, popups))), False)[1])
        evaluate(v, WHERE % int(arg or 0), placed)
    elif what == "hover":
        def over(text, why=None):
            if text is None or text == "stale":
                reply(win, id, "error", why or "element %s is no longer on the page: take a new window_snapshot" % arg)
                return
            x, y, covered = json.loads(text)
            mouse(v, x, y, click=False)
            reply(win, id, "text", "the pointer is over element %s, at %d, %d%s\n" % (arg, x, y, "; on top there: " + covered if covered else ""))
        evaluate(v, WHERE % int(arg or 0), over)
    elif what == "type":
        submit = len(args) > 1 and args[1] == "1"
        text = body.decode("utf-8", "replace")

        def typed(value, why=None):
            if value is None or value == "stale":
                reply(win, id, "error", why or "element %s is no longer on the page: take a new window_snapshot" % arg)
                return
            note = "typed into element %s; it holds now: %s\n" % (arg or "with the focus", value)
            if submit:
                key(v, "Enter")
                GLib.timeout_add(700, lambda: (settled(win, tab, v, lambda: reply(win, id, "text", note + "pressed Enter\n" + where_now(win, tab, v, win.popups))), False)[1])
            else:
                reply(win, id, "text", note)
        evaluate(v, TYPE % (int(arg or 0), json.dumps(text)), typed)
    elif what == "press":
        popups = win.popups
        if not key(v, arg):
            reply(win, id, "error", "no such key: %s (keys are as Enter, Escape, Tab, ArrowDown, PageDown, a, Control+a)" % arg)
            return
        GLib.timeout_add(300, lambda: (settled(win, tab, v, lambda: reply(win, id, "text", "pressed %s\n" % arg + where_now(win, tab, v, popups))), False)[1])
    elif what == "scroll":
        evaluate(v, SCROLL % json.dumps(arg), lambda text, why=None: reply(win, id, "error" if text is None else "text", why or text + "\n"), None)
    elif what == "screenshot":
        def shot(view, result, data):
            try:
                surface = view.get_snapshot_finish(result)
            except GLib.Error as e:
                reply(win, id, "error", e.message)
                return
            import cairo
            w, h = surface.get_width(), surface.get_height()
            if w > 1280:
                k = 1280.0 / w
                small = cairo.ImageSurface(cairo.FORMAT_RGB24, 1280, int(h * k))
                c = cairo.Context(small)
                c.scale(k, k)
                c.set_source_surface(surface, 0, 0)
                c.paint()
                surface = small
            out = io.BytesIO()
            surface.write_to_png(out)
            reply(win, id, "png", out.getvalue())
        v.get_snapshot(WebKit2.SnapshotRegion.VISIBLE, WebKit2.SnapshotOptions.NONE, None, shot, None)
    elif what == "eval":
        def ran(view, result, data):
            try:
                value = view.call_async_javascript_function_finish(result)
            except GLib.Error as e:
                reply(win, id, "error", e.message)
                return
            reply(win, id, "text", "undefined" if value.is_undefined() else value.to_json(2) or value.to_string())
        v.call_async_javascript_function(body.decode("utf-8", "replace"), -1, None, None, None, None, ran, None)
    elif what == "console":
        if not recording["console"]:
            recording["console"] = True
            win.helper.content.add_script(WebKit2.UserScript(CONSOLE_HOOK, WebKit2.UserContentInjectedFrames.TOP_FRAME,
                                                              WebKit2.UserScriptInjectionTime.START, None, None))
            evaluate(v, CONSOLE_HOOK, lambda *a: None, None)
            reply(win, id, "text", "the console is recorded from now on, in every page that loads: what came before was not seen\n")
            return

        def listed(text, why=None):
            if text is None:
                reply(win, id, "error", why)
                return
            rows = json.loads(text or "[]")
            out = "%d messages since this page loaded (or since recording began)\n" % len(rows)
            out += "".join("%-5s %7.1f s  %s\n" % (level, ms / 1000.0, msg) for level, ms, msg in rows)
            reply(win, id, "text", out)
        evaluate(v, "JSON.stringify(window.__lectorConsole||[])", listed, None)
    elif what == "network":
        if not recording["network"]:
            recording["network"] = True
            for w in win.helper.windows:
                for t, view in w.views.items():
                    record(w, t, view)
            reply(win, id, "text", "the network is recorded from now on: reload the page to see all its requests\n")
            return
        log = win.network.get(tab, [])
        out = "%d requests since this page began loading\n" % len(log)
        for e in log:
            state = e["failed"] or (str(e["status"]) if e["status"] else "...")
            out += "%-6s %-4s %6d ms %8d B  %-24s %s\n" % (state[:6], e["method"], e["ms"], max(e["size"], 0), e["mime"][:24], e["uri"])
        reply(win, id, "text", out)
    else:
        reply(win, id, "error", "the helper cannot do %s" % what)
