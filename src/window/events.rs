// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! The window's run: opening it, then the loop that reads the server's events and the loader's pages.
use super::*;

pub fn run(address: Vec<u8>, preloaded: Option<Vec<u8>>, into: Option<String>, mut more: Vec<Vec<u8>>) -> Result<(), String> {
    let started = Instant::now();
    let mut c = Connection::open()?;
    let connect_ms = ms(&started);
    let scale = screen_scale(&mut c)?;
    let fonts = text::load_fonts()?;

    // In development, the holder's window.
    let mut adopted: Option<u32> = None;
    if let Some(dir) = &into {
        let id = std::fs::read(format!("{}/window", dir)).unwrap_or_default();
        let n = number(&id);
        if n <= 0 || n > u32::MAX as i64 {
            return Err(format!("no window to draw into: {}/window does not name one (is `lector --hold` running?)", dir));
        }
        adopted = Some(n as u32);
    }
    // What the last run left (session.rs): with no address asked for, its page, place and tabs come back; with
    // one, its tabs come back behind the new page. A bench keeps nothing, unless LECTOR_STATE names a place.
    let keep = match &into {
        Some(dir) => Some(dir.clone()),
        None => {
            if std::env::var("LECTOR_BENCH").is_ok() && std::env::var("LECTOR_STATE").is_err() {
                None
            } else {
                state_dir()
            }
        }
    };
    let fresh = !address.is_empty() || !more.is_empty();
    let (resume, mut left) = read_session(&keep, fresh, &mut more);
    let kept_tabs = left.len() + more.len();

    let mut source = WELCOME.as_bytes().to_vec();
    let mut at = address.clone();
    let mut fetch_ms = 0.0;
    let mut scroll = 0;
    let resume_front = resume.is_some();
    if let Some((md, place, from)) = resume {
        source = md;
        scroll = place;
        at = from;
    } else if let Some(p) = preloaded {
        source = p;
    } else if !address.is_empty() {
        let t = Instant::now();
        match crate::load(&address) {
            Ok((s, a)) => {
                source = s;
                at = a;
            }
            Err(e) => source = format!("# Cannot open this page\n\n{}\n", e).into_bytes(),
        }
        fetch_ms = ms(&t);
    }

    let events = x11::KEY_PRESS | x11::KEY_RELEASE | x11::BUTTON_PRESS | x11::POINTER_MOTION | x11::EXPOSURE | x11::STRUCTURE_NOTIFY;
    let (window, width, height) = match adopted {
        Some(w) => {
            let (ww, hh) = c.size(w)?;
            c.select_input(w, events)?;
            (w, ww, hh)
        }
        None => {
            let ww = (720.0 * scale) as usize;
            let hh = (900.0 * scale) as usize;
            let paper = ((text::PAPER[0] as u32) << 16) | ((text::PAPER[1] as u32) << 8) | (text::PAPER[2] as u32);
            let w = c.create_window(ww, hh, paper, events)?;
            name_window(&mut c, w)?;
            (w, ww, hh)
        }
    };
    let lay = Instant::now();
    let page = Page::new(fonts, source, width, scale);
    let layout_ms = ms(&lay);
    let utf8 = c.intern_atom(b"UTF8_STRING")?;
    let net_name = c.intern_atom(b"_NET_WM_NAME")?;
    let clipboard = c.intern_atom(b"CLIPBOARD")?;
    let paste_property = c.intern_atom(b"LECTOR_PASTE")?;
    let targets = c.intern_atom(b"TARGETS")?;
    let sel_window = c.create_window(1, 1, 0, x11::PROPERTY_CHANGE)?;
    // How many pages load at once: Chrome caps its sockets too (256 a profile, 6 a host).
    let limit = match std::env::var("LECTOR_LOADS") {
        Ok(v) => v.parse::<usize>().unwrap_or(32),
        Err(_) => 32,
    };
    let loader = Loader::new(limit)?;
    let keymap = read_keymap(&mut c)?;
    let gc = c.create_gc(window, true)?;
    if adopted.is_none() {
        c.map_window(window)?;
    }

    let bar = std::env::var("LECTOR_DEBUG").is_ok();
    let mut b = Browser {
        c,
        window,
        gc,
        net_name,
        utf8,
        width,
        height,
        scale,
        frame: Vec::new(),
        page,
        address: at,
        scroll,
        history: Vec::new(),
        forward: Vec::new(),
        keymap,
        field: None,
        notice: Vec::new(),
        clipboard,
        paste_property,
        targets,
        sel_window,
        owned: Vec::new(),
        paste_from: (0, 0),
        tabs: vec![Tab::new()],
        current: 0,
        first_tab: 0,
        opened: 0,
        closed: Vec::new(),
        loader,
        blank: false,
        menu: None,
        web: Web::none(),
        control: Controlled::none(),
        paste_go: false,
        loads_log: Vec::new(),
        net: Vec::new(),
        console: Vec::new(),
        panel: 0,
        panel_scroll: 0,
        born: Instant::now(),
        keep: keep.clone(),
        saved_tabs: Vec::new(),
        tabs_back: false,
        bar,
        dev: into,
        status: Vec::new(),
        message: Vec::new(),
        saved: (-1, Vec::new()),
        started_ms: 0.0,
        fetch_ms,
        layout_ms,
        full_frames: 0,
        full_ms: 0.0,
        last_full_ms: 0.0,
        scrolls: 0,
        scroll_ms: 0.0,
        last_step_ms: 0.0,
        steps: (0.0, 0, 0.0),
        shown_steps: (0.0, 0.0),
        scroll_bytes: 0,
        lost: 0,
        shown: 0,
        shown_rate: 0.0,
        tick: Instant::now(),
    };
    b.tabs[0].title = title_of(b.page.source(), &b.address);
    let back = kept_tabs + if resume_front { 1 } else { 0 };
    if let (Some(dir), true) = (&keep, back > 0) {
        b.say(format!("session: {} tabs came back from {}", back, dir));
        eprintln!("lector: {} tabs came back from {}", back, dir);
    }
    b.web_start()?;
    b.control_start();
    b.show_title()?;
    if b.dev.is_some() {
        b.tick()?;
    }

    let mut target = b.scroll;
    let mut damage: Option<(usize, usize)> = None;
    let mut redraw = true;
    let mut first = true;
    // A key that went down while the window was open, not one held from before: a held key repeats as a release
    // and a press with the same time, and that press must not count.
    let mut armed: u8 = 0;
    let mut last_release: (u8, u32) = (0, 0);
    let mut quit_destroys = false;

    loop {
        if !first {
            let wake = b.loader.wake;
            let (ready, woken) = b.c.wait_either(wake, 250);
            if woken && b.take_web()? {
                target = b.scroll;
            }
            if woken && b.take_loads()? {
                target = b.scroll;
                damage = None;
            }
            if woken && b.take_control()? {
                target = b.scroll;
            }
            b.control_tick();
            if !ready {
                if !woken {
                    b.tick()?;
                }
                continue;
            }
        }
        let mut go: Option<Vec<u8>> = None;
        let mut back = false;
        let mut ahead = false;
        let mut again = false;
        let mut moved = false;
        let mut agent_to: Option<bool> = None;
        if !first || b.c.has_pending() {
            let event = b.c.next_event()?;
            match b.web_filter(event)? {
                Event::Expose(_, y, _, h, _) => {
                    let (a, z) = (y, y + h);
                    damage = Some(match damage {
                        Some((p, q)) => (if a < p { a } else { p }, if z > q { z } else { q }),
                        None => (a, z),
                    });
                }
                Event::Lost(_, _, _, _, _) => {
                    b.lost += 1;
                    redraw = true;
                }
                Event::Resized(w, h) => {
                    if w != b.width || h != b.height {
                        if w != b.width {
                            let lay = Instant::now();
                            b.page.layout(w);
                            b.layout_ms = ms(&lay);
                        }
                        b.width = w;
                        b.height = h;
                        b.menu = None;
                        b.reveal();
                        redraw = true;
                    }
                }
                Event::Key(code, down, time, state) => {
                    let page = b.view() as i32 - 2 * b.page.step() / 3;
                    let sym = b.keymap.keysym(code, state);
                    let ctrl = state & keys::CONTROL != 0;
                    let alt = state & keys::MOD1 != 0;
                    let shift = state & keys::SHIFT != 0;
                    let letter = if sym < 0x80 { (sym as u8).to_ascii_lowercase() } else { 0 };
                    let paging = sym == keys::PAGE_UP || sym == keys::PAGE_DOWN || sym == keys::KP_PAGE_UP || sym == keys::KP_PAGE_DOWN;
                    let tab_key = ctrl
                        && (sym == keys::TAB
                            || sym == keys::ISO_LEFT_TAB
                            || paging
                            || letter == b't'
                            || letter == b'w'
                            || sym == keys::F4
                            || (letter >= b'1' && letter <= b'9'));
                    if down {
                        let repeat = last_release.0 == code && last_release.1 == time;
                        armed = 0;
                        if b.menu.is_some() {
                            moved = b.menu_key(sym, time)?;
                        } else if tab_key {
                            if letter == b't' && shift {
                                if !repeat {
                                    b.reopen()?;
                                }
                            } else if letter == b't' {
                                if !repeat {
                                    b.new_tab()?;
                                }
                            } else if letter == b'w' || sym == keys::F4 {
                                if !repeat {
                                    let k = b.current;
                                    b.close_tab(k)?;
                                }
                            } else if letter >= b'1' && letter <= b'8' {
                                b.switch((letter - b'1') as usize)?;
                            } else if letter == b'9' {
                                let last = b.tabs.len() - 1;
                                b.switch(last)?;
                            } else if sym == keys::PAGE_UP || sym == keys::KP_PAGE_UP || sym == keys::ISO_LEFT_TAB || shift {
                                b.step_tab(-1)?;
                            } else {
                                b.step_tab(1)?;
                            }
                            moved = true;
                        } else if b.field.is_some() && alt && (sym == keys::RETURN || sym == keys::KP_ENTER) {
                            // Alt + Enter opens the address in a new tab, in front.
                            if let Some(address) = b.submit()? {
                                b.open_tab(address, true)?;
                                moved = true;
                            }
                        } else if b.field.is_some() {
                            go = b.edit_key(sym, state, time)?;
                        } else if sym == keys::UP || sym == keys::KP_UP {
                            target -= b.page.step();
                        } else if sym == keys::DOWN || sym == keys::KP_DOWN {
                            target += b.page.step();
                        } else if sym == keys::PAGE_UP || sym == keys::KP_PAGE_UP || (sym == 0x20 && shift) {
                            target -= page;
                        } else if sym == keys::PAGE_DOWN || sym == keys::KP_PAGE_DOWN || sym == 0x20 {
                            target += page;
                        } else if (sym == keys::HOME || sym == keys::KP_HOME) && !alt {
                            target = 0;
                        } else if sym == keys::END || sym == keys::KP_END {
                            target = b.max_scroll();
                        } else if (sym == keys::LEFT && alt) || (sym == keys::BACKSPACE && !repeat) {
                            back = true;
                        } else if sym == keys::RIGHT && alt {
                            ahead = true;
                        } else if sym == keys::F5 || (ctrl && letter == b'r') {
                            again = !repeat;
                        } else if sym == keys::F6 || (ctrl && letter == b'l') || (alt && letter == b'd') {
                            b.edit()?;
                        } else if ctrl && letter == b'v' {
                            // Nothing on the page takes text: paste into the address bar, over the address.
                            b.edit()?;
                            let clipboard = b.clipboard;
                            b.paste(clipboard, time)?;
                        } else if sym == keys::F12 || (ctrl && shift && letter == b'i') {
                            if !repeat {
                                b.bar = !b.bar;
                                redraw = true;
                            }
                        } else if ctrl && letter == b'u' {
                            if !repeat {
                                agent_to = Some(!b.page.raw);
                            }
                        } else if sym == keys::ESCAPE && !repeat {
                            // Escape stops a load, as in Chrome; it does not close the window.
                            if b.tabs[b.current].loading != 0 {
                                b.stop()?;
                            }
                        } else if ctrl && letter == b'q' && !alt && !repeat {
                            // Ctrl + Q (with Shift too) closes the window when the key comes up, as in most programs.
                            armed = code;
                        }
                    } else {
                        last_release = (code, time);
                        if armed != 0 && code == armed {
                            quit_destroys = b.dev.is_some();
                            break;
                        }
                    }
                }
                Event::Motion(x, y) => {
                    if b.menu.is_some() {
                        b.menu_hover(x, y)?;
                    }
                }
                Event::Button(button, x, y, time, state) => {
                    let top = b.top() as i32;
                    let s = b.strip() as i32;
                    let ctrl = state & keys::CONTROL != 0;
                    if b.menu.is_some() {
                        if button == 1 || button == 3 {
                            moved = b.menu_click(x, y, time)?;
                        } else if button != 4 && button != 5 {
                            b.close_menu()?;
                        }
                    } else if button == 3 {
                        target = b.scroll;
                        b.open_menu(x, y)?;
                    } else if y < s {
                        match b.strip_at(x) {
                            (1, k) => {
                                if button == 1 {
                                    b.switch(k)?;
                                    moved = true;
                                } else if button == 2 {
                                    b.close_tab(k)?;
                                    moved = true;
                                }
                            }
                            (2, _) => {
                                if button == 1 {
                                    b.new_tab()?;
                                    moved = true;
                                }
                            }
                            _ => {}
                        }
                        if button == 4 || button == 5 {
                            b.scroll_strip(if button == 4 { -1 } else { 1 })?;
                        }
                    } else if y < top && (button == 1 || button == 2) {
                        match b.tool_at(x) {
                            1 => back = button == 1,
                            2 => ahead = button == 1,
                            3 => {
                                if button == 1 {
                                    if b.tabs[b.current].loading != 0 {
                                        b.stop()?;
                                    } else {
                                        again = true;
                                    }
                                }
                            }
                            4 => {
                                b.edit()?;
                                if button == 2 {
                                    b.paste(PRIMARY, time)?;
                                }
                            }
                            5 => {
                                if button == 1 {
                                    agent_to = Some(false);
                                }
                            }
                            6 => {
                                if button == 1 {
                                    agent_to = Some(true);
                                }
                            }
                            _ => {}
                        }
                    } else if b.bar && y >= (b.height - b.bar_height()) as i32 {
                        // The debug panel: the wheel scrolls it, and a click on a section's name shows that section.
                        match button {
                            4 => b.scroll_panel(-3)?,
                            5 => b.scroll_panel(3)?,
                            1 => b.panel_click(x, y)?,
                            _ => {}
                        }
                    } else {
                        match button {
                            4 => target -= b.page.step(),
                            5 => target += b.page.step(),
                            8 => back = true,
                            9 => ahead = true,
                            1 | 2 => {
                                if b.field.is_some() {
                                    b.field = None;
                                    b.notice.clear();
                                    b.draw_top()?;
                                }
                                if let Some(url) = b.link_under(x, y) {
                                    if button == 2 || ctrl {
                                        b.open_tab(url, false)?;
                                    } else {
                                        go = Some(url);
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                }
                Event::Selection(_, target_atom, property) => b.pasted(target_atom, property)?,
                Event::SelectionRequest(time, requestor, selection, target_atom, property) => {
                    b.answer(time, requestor, selection, target_atom, property)?
                }
                Event::SelectionClear(selection) => b.owned.retain(|o| o.0 != selection),
                Event::Mapping => b.keymap = read_keymap(&mut b.c)?,
                Event::Close => break,
                Event::Destroyed(w) => {
                    if w == b.window {
                        break;
                    }
                }
                Event::Error(code, request) => eprintln!("lector: the X server reported error {} for request {}", code, request),
                _ => {}
            }
        }
        b.web_place()?;
        if let Some(address) = go {
            b.open(address)?;
            damage = None;
            continue;
        }
        if let Some(agent) = agent_to {
            b.set_agent(agent)?;
            target = b.scroll;
            damage = None;
            continue;
        }
        if back || ahead || again {
            if back {
                b.back()?;
            } else if ahead {
                b.go_forward()?;
            } else {
                b.reload()?;
            }
            target = b.scroll;
            damage = None;
            continue;
        }
        if moved {
            target = b.scroll;
            damage = None;
        }
        if b.c.has_pending() {
            continue;
        }
        let max = b.max_scroll();
        if target < 0 {
            target = 0;
        }
        if target > max {
            target = max;
        }
        if redraw {
            if b.scroll > max {
                b.scroll = max;
            }
            b.full()?;
            redraw = false;
            damage = None;
            if first {
                b.c.sync()?;
                b.started_ms = ms(&started);
                b.draw_bar()?;
                eprintln!(
                    "lector: connected in {:.1} ms; page fetched in {:.0} ms and laid out in {:.1} ms ({} px tall, scale {}); first frame on the server at {:.1} ms",
                    connect_ms, fetch_ms, layout_ms, b.page.height, scale, b.started_ms
                );
                b.keep_page();
                first = false;
                if !more.is_empty() || !left.is_empty() {
                    let n = more.len() + left.len();
                    let mut k = 0;
                    for a in std::mem::replace(&mut left, Vec::new()) {
                        b.add_tab(k, a);
                        k += 1;
                    }
                    for a in std::mem::replace(&mut more, Vec::new()) {
                        b.append_tab(a);
                    }
                    b.reveal();
                    b.draw_top()?;
                    eprintln!("lector: {} tabs asked for; {} pages load at once", n, b.loader.limit);
                }
                b.tabs_back = true;
                b.keep_tabs();
                let bench = match std::env::var("LECTOR_BENCH") {
                    Ok(v) => v.parse::<usize>().unwrap_or(0),
                    Err(_) => 0,
                };
                if bench > 0 {
                    bench_run(&mut b, bench)?;
                    break;
                }
            }
        }
        if target != b.scroll {
            b.scroll_to(target)?;
        }
        if let Some((y0, y1)) = damage {
            let bottom = if y1 < b.height { y1 } else { b.height };
            b.put_rows(y0, bottom)?;
            damage = None;
        }
        if b.tick.elapsed().as_secs_f64() >= 0.5 {
            b.tick()?;
        }
    }

    b.control_end();
    if quit_destroys {
        // Escape or Q ends the development session too: the holder sees its window go and stops.
        let w = b.window;
        b.c.destroy_window(w)?;
        b.c.sync()?;
    }
    eprintln!(
        "lector: {} full frames of {}x{}, {:.2} ms each to draw and send",
        b.full_frames,
        b.width,
        b.height,
        if b.full_frames > 0 { b.full_ms / b.full_frames as f64 } else { 0.0 }
    );
    if b.scrolls > 0 {
        eprintln!(
            "lector: {} scroll steps, {:.2} ms each to copy, draw and send the new strip ({} KB each on average)",
            b.scrolls,
            b.scroll_ms / b.scrolls as f64,
            b.scroll_bytes / b.scrolls / 1024
        );
    }
    eprintln!(
        "lector: {} different letters drawn; {} rectangles the server could not copy; peak memory {} KB",
        b.page.cached_glyphs(),
        b.lost,
        memory_kb(b"VmHWM:")
    );
    Ok(())
}
