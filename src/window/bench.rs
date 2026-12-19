// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! LECTOR_BENCH and its friends: the window driven by itself, with no input faked, and what it measures.
use super::*;

/// LECTOR_BENCH=N: the window scrolls by itself, one wheel notch at a time, waiting for the server after each, then
/// holds the last frame for 3 seconds (to look at it). With LECTOR_BENCH_CLICK, it then follows the first link in
/// view through the same hit test as a click, goes back and forward again. With LECTOR_BENCH_TYPE=TEXT, it then
/// gives the address bar the keyboard, types TEXT through the same calls as the keys, holds 3 seconds, and opens it
/// as Enter does. With LECTOR_BENCH_PASTE, it copies a text into a selection of its own and pastes it into the
/// address bar, through the server. No input is faked: the window's id is printed, for `import -window ID`.
pub(crate) fn bench_run(b: &mut Browser, bench: usize) -> Result<(), String> {
    eprintln!("lector: window 0x{:x}", b.window);
    // The window manager may still resize the new window: take its answer first.
    std::thread::sleep(std::time::Duration::from_millis(500));
    b.c.sync()?;
    while b.c.has_pending() {
        if let Event::Resized(w, h) = b.c.next_event()? {
            if w != b.width {
                b.page.layout(w);
            }
            b.width = w;
            b.height = h;
        }
    }
    b.full()?;
    let t = Instant::now();
    let mut k = 0;
    while k < bench {
        let to = b.scroll + b.page.step();
        b.scroll_to(to)?;
        b.c.sync()?;
        k += 1;
    }
    let each = ms(&t) / bench as f64;
    b.tick()?;
    eprintln!(
        "lector: {} scroll steps of {} px in a {}x{} window, {:.2} ms each with the server's answer; now at {}",
        bench,
        b.page.step(),
        b.width,
        b.height,
        each,
        b.scroll
    );
    std::thread::sleep(std::time::Duration::from_secs(3));
    if std::env::var("LECTOR_BENCH_CLICK").is_ok() {
        let (top, bottom) = (b.scroll, b.scroll + b.view() as i32);
        if let Some((x, y)) = b.page.first_link_between(top, bottom) {
            let n = b.page.link_at(x, y);
            if n > 0 && n <= b.page.urls.len() {
                let url = b.page.urls[n - 1].clone();
                eprintln!("lector: following link {} at ({}, {}): {}", n, x, y - b.scroll, String::from_utf8_lossy(&url));
                let t = Instant::now();
                b.open(url)?;
                b.settle(30.0)?;
                b.c.sync()?;
                eprintln!("lector: the link's page came and was drawn {:.0} ms after the click", ms(&t));
                std::thread::sleep(std::time::Duration::from_secs(3));
                let t = Instant::now();
                b.back()?;
                b.c.sync()?;
                eprintln!("lector: back in {:.1} ms, at {} again; {} page ahead", ms(&t), b.scroll, b.forward.len());
                std::thread::sleep(std::time::Duration::from_secs(2));
                let t = Instant::now();
                b.go_forward()?;
                b.c.sync()?;
                eprintln!(
                    "lector: forward in {:.1} ms, at {}; {} pages behind, {} ahead",
                    ms(&t),
                    String::from_utf8_lossy(&b.address),
                    b.history.len(),
                    b.forward.len()
                );
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
        }
    }
    if std::env::var("LECTOR_BENCH_PASTE").is_ok() {
        // A selection of lector's own, so that the owner's clipboard is not touched: lector owns it and asks for
        // it, and both go through the X server as between two programs.
        let test = b.c.intern_atom(b"LECTOR_TEST_SELECTION")?;
        let stamp = b.c.intern_atom(b"LECTOR_TIME")?;
        let w = b.sel_window;
        b.c.touch_property(w, stamp)?;
        let mut time = 0;
        let waited = Instant::now();
        while time == 0 && waited.elapsed().as_secs_f64() < 2.0 {
            if b.c.has_pending() || b.c.wait(100) {
                if let Event::Property(win, atom, t) = b.c.next_event()? {
                    if win == w && atom == stamp {
                        time = t;
                    }
                }
            }
        }
        let text = "https://ro.wikipedia.org/wiki/Bra\u{219}ov".as_bytes().to_vec();
        b.copy(test, text.clone(), time)?;
        b.edit()?;
        let t = Instant::now();
        b.paste(test, time)?;
        let mut got = false;
        while !got && t.elapsed().as_secs_f64() < 2.0 {
            if b.c.has_pending() || b.c.wait(100) {
                match b.c.next_event()? {
                    Event::SelectionRequest(when, requestor, selection, target, property) => {
                        b.answer(when, requestor, selection, target, property)?
                    }
                    Event::Selection(_, target, property) => {
                        b.pasted(target, property)?;
                        got = true;
                    }
                    _ => {}
                }
            }
        }
        b.c.sync()?;
        let field = match &b.field {
            Some(f) => f.text.clone(),
            None => Vec::new(),
        };
        eprintln!(
            "lector: pasted {:?} through the X server in {:.1} ms (server time {}): {}",
            String::from_utf8_lossy(&field),
            ms(&t),
            time,
            if field == text { "the same text" } else { "NOT the text copied" }
        );
        std::thread::sleep(std::time::Duration::from_secs(3));
        b.field = None;
        b.draw_top()?;
    }
    if let Ok(typed) = std::env::var("LECTOR_BENCH_TYPE") {
        b.edit()?;
        let mut i = 0;
        let bytes = typed.as_bytes();
        while i < bytes.len() {
            let (_, len) = crate::html::utf8(bytes, i, bytes.len());
            let step = if len == 0 { 1 } else { len };
            b.type_text(&bytes[i..i + step])?;
            i += step;
        }
        b.c.sync()?;
        eprintln!("lector: typed {:?} into the address bar", typed);
        std::thread::sleep(std::time::Duration::from_secs(3));
        match b.submit()? {
            Some(address) => {
                b.open(address)?;
                b.settle(30.0)?;
                b.c.sync()?;
                eprintln!("lector: opened {} from the address bar", String::from_utf8_lossy(&b.address));
            }
            None => {
                b.c.sync()?;
                eprintln!("lector: the address bar says {:?}", String::from_utf8_lossy(&b.notice));
            }
        }
        std::thread::sleep(std::time::Duration::from_secs(3));
    }
    if std::env::var("LECTOR_BENCH_MENU").is_ok() {
        menu_bench(b)?;
    }
    if let Ok(list) = std::env::var("LECTOR_BENCH_TABS") {
        tabs_bench(b, &list)?;
    }
    if std::env::var("LECTOR_BENCH_AGENT").is_ok() {
        agent_bench(b)?;
    }
    if std::env::var("LECTOR_BENCH_PANEL").is_ok() {
        panel_bench(b)?;
    }
    Ok(())
}

/// LECTOR_BENCH_AGENT: shows the page as an agent reads it, through the same call as the switch and Ctrl + U, holds
/// it for a picture, and shows it as a person reads it again; it reports how long each took, laid out and drawn.
fn agent_bench(b: &mut Browser) -> Result<(), String> {
    let t = Instant::now();
    b.set_agent(true)?;
    b.c.sync()?;
    eprintln!("lector: the agent's view in {:.1} ms (laid out in {:.1} ms): {} bytes, {} px tall", ms(&t), b.layout_ms, b.page.source().len(), b.page.height);
    eprintln!("lector: holding the agent's view for a picture");
    std::thread::sleep(std::time::Duration::from_secs(3));
    let t = Instant::now();
    b.set_agent(false)?;
    b.c.sync()?;
    eprintln!("lector: the person's view again in {:.1} ms (laid out in {:.1} ms), {} px tall", ms(&t), b.layout_ms, b.page.height);
    Ok(())
}

/// LECTOR_BENCH_PANEL: opens the debug panel as F12 does, shows each section in turn and holds each for a picture,
/// then closes it; it reports how long each took to draw, and each section's first rows.
fn panel_bench(b: &mut Browser) -> Result<(), String> {
    b.bar = true;
    let t = Instant::now();
    b.full()?;
    b.c.sync()?;
    eprintln!("lector: the panel opened in {:.1} ms, {} px tall", ms(&t), b.bar_height());
    let mut k = 0;
    while k < SECTIONS.len() {
        b.panel = k;
        b.panel_scroll = 0;
        let t = Instant::now();
        b.draw_bar()?;
        b.c.sync()?;
        let rows = b.panel_lines();
        let mut first = String::new();
        let mut r = 0;
        while r < rows.len() && r < 3 {
            first.push_str("\n    ");
            first.push_str(&String::from_utf8_lossy(&rows[r]));
            r += 1;
        }
        eprintln!("lector: {} drawn in {:.1} ms, {} rows; holding it for a picture{}", SECTIONS[k], ms(&t), rows.len(), first);
        std::thread::sleep(std::time::Duration::from_secs(2));
        k += 1;
    }
    b.bar = false;
    b.full()?;
    Ok(())
}

/// The labels of the open menu's rows, for the bench's report.
pub(crate) fn menu_rows(b: &Browser) -> String {
    let mut out = String::new();
    if let Some(m) = &b.menu {
        let mut k = 0;
        while k < m.rows.len() {
            if m.rows[k].1 == 0 {
                out.push_str(" |");
            } else {
                out.push(' ');
                out.push_str(&String::from_utf8_lossy(&m.rows[k].0));
                if !m.rows[k].2 {
                    out.push_str(" (grey)");
                }
            }
            k += 1;
        }
    }
    out
}

/// The server's time now: a PropertyNotify's, as ICCCM 2.1 gets one.
pub(crate) fn server_time(b: &mut Browser) -> Result<u32, String> {
    let stamp = b.c.intern_atom(b"LECTOR_TIME")?;
    let w = b.sel_window;
    b.c.touch_property(w, stamp)?;
    let waited = Instant::now();
    while waited.elapsed().as_secs_f64() < 2.0 {
        if b.c.has_pending() || b.c.wait(100) {
            if let Event::Property(win, atom, t) = b.c.next_event()? {
                if win == w && atom == stamp {
                    return Ok(t);
                }
            }
        }
    }
    Ok(0)
}

/// Pastes `selection` into the address bar through the server and waits for it: the text that came.
pub(crate) fn paste_back(b: &mut Browser, selection: u32, time: u32) -> Result<Vec<u8>, String> {
    b.edit()?;
    if let Some(f) = &mut b.field {
        f.select_all();
    }
    b.paste(selection, time)?;
    let t = Instant::now();
    let mut got = false;
    while !got && t.elapsed().as_secs_f64() < 2.0 {
        if b.c.has_pending() || b.c.wait(100) {
            match b.c.next_event()? {
                Event::SelectionRequest(when, requestor, sel, target, property) => b.answer(when, requestor, sel, target, property)?,
                Event::Selection(_, target, property) => {
                    b.pasted(target, property)?;
                    got = true;
                }
                _ => {}
            }
        }
    }
    let text = match &b.field {
        Some(f) => f.text.clone(),
        None => Vec::new(),
    };
    b.field = None;
    b.draw_top()?;
    Ok(text)
}

/// LECTOR_BENCH_MENU: opens the right button's menu on the first link in view through the same call as the
/// button, holds it for a picture, then takes "Open link in new tab" with Down and Enter through the same calls as
/// the keys, and opens the strip's menu on the new tab. "Copy link address" goes to a selection of lector's own
/// (the owner's clipboard is not touched) and comes back by paste through the server.
pub(crate) fn menu_bench(b: &mut Browser) -> Result<(), String> {
    let top = b.top() as i32;
    let (lo, hi) = (b.scroll, b.scroll + b.view() as i32);
    let (x, y) = match b.page.first_link_between(lo, hi) {
        Some(p) => p,
        None => {
            eprintln!("lector: no link in view for the menu");
            return Ok(());
        }
    };
    let wy = y - b.scroll + top + 2;
    let link = b.link_under(x, wy).unwrap_or_default();
    let t = Instant::now();
    b.open_menu(x, wy)?;
    b.c.sync()?;
    eprintln!("lector: the menu for the link at ({}, {}) drawn in {:.1} ms:{}", x, wy, ms(&t), menu_rows(b));
    eprintln!("lector: holding the link's menu for a picture");
    std::thread::sleep(std::time::Duration::from_secs(3));
    let before = b.tabs.len();
    b.menu_key(keys::DOWN, 0)?;
    b.c.sync()?;
    b.menu_key(keys::RETURN, 0)?;
    let t = Instant::now();
    b.settle(30.0)?;
    b.c.sync()?;
    let k = b.current + 1;
    eprintln!(
        "lector: Down, Enter: {} tabs now (was {}); tab {} has {} ({}), loaded behind in {:.0} ms",
        b.tabs.len(),
        before,
        k + 1,
        String::from_utf8_lossy(&b.tabs[k].address),
        String::from_utf8_lossy(&b.tabs[k].title),
        ms(&t)
    );
    let u = 16.0 * b.scale;
    let (x0, w, _) = b.strip_room();
    let sx = x0 + w * ((k - b.first_tab) as f32 + 0.5);
    let sy = (b.strip() / 2) as i32;
    b.open_menu(sx as i32, sy)?;
    b.c.sync()?;
    eprintln!("lector: the strip's menu on tab {}:{}", k + 1, menu_rows(b));
    eprintln!("lector: holding the strip's menu for a picture");
    std::thread::sleep(std::time::Duration::from_secs(3));
    b.close_menu()?;
    let _ = u;

    let test = b.c.intern_atom(b"LECTOR_TEST_SELECTION")?;
    let clipboard = b.clipboard;
    b.clipboard = test;
    let time = server_time(b)?;
    let current = b.current;
    b.act(DO_COPY_LINK, link.clone(), current, time)?;
    let back = paste_back(b, test, time)?;
    b.clipboard = clipboard;
    eprintln!(
        "lector: Copy link address, then paste through the server: {:?}: {}",
        String::from_utf8_lossy(&back),
        if back == link { "the same address" } else { "NOT the address copied" }
    );
    Ok(())
}

/// A value at fraction `q` of a sorted list.
pub(crate) fn at_fraction(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let k = (q * (sorted.len() - 1) as f64 + 0.5) as usize;
    sorted[if k < sorted.len() { k } else { sorted.len() - 1 }]
}

pub(crate) fn sort(v: &mut Vec<f64>) {
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
}

/// LECTOR_BENCH_TABS=LIST: opens every address of LIST in a tab behind at once, as `--tabs` does, and reports
/// while they load and when all have: how long each took, which failed, memory. Then it brings each tab to the
/// front in turn and times that, and closes all but the first. The strip is drawn as pages come, for
/// `import -window` to take its picture.
pub(crate) fn tabs_bench(b: &mut Browser, list: &str) -> Result<(), String> {
    let addresses = read_list(list)?;
    let n = addresses.len();
    let rss_before = memory_kb(b"VmRSS:");
    let t0 = Instant::now();
    for a in addresses {
        b.append_tab(a);
    }
    b.draw_top()?;
    b.c.sync()?;
    eprintln!("lector: {} tabs asked for in {:.1} ms; {} pages load at once; memory {} KB", n, ms(&t0), b.loader.limit, rss_before);
    let mut came: Vec<f64> = Vec::new();
    let mut next_report = 1.0;
    let logged = b.loads_log.len();
    while b.loader.outstanding > 0 && t0.elapsed().as_secs_f64() < 120.0 {
        if unix::readable(b.loader.wake, 100) {
            let before = b.loads_log.len();
            b.take_loads()?;
            let now = ms(&t0);
            let mut k = before;
            while k < b.loads_log.len() {
                came.push(now);
                k += 1;
            }
        }
        while b.c.has_pending() {
            let _ = b.c.next_event()?;
        }
        if t0.elapsed().as_secs_f64() >= next_report {
            let failed = b.loads_log[logged..].iter().filter(|l| l.1).count();
            eprintln!(
                "lector: {:.0} s: {} of {} pages came ({} failed), {} threads loading, memory {} KB",
                next_report,
                b.loads_log.len() - logged,
                n,
                failed,
                b.loader.working(),
                memory_kb(b"VmRSS:")
            );
            next_report += 1.0;
        }
    }
    let total = ms(&t0);
    let log: Vec<(f64, bool, Vec<u8>, String)> = b.loads_log[logged..].to_vec();
    let mut each: Vec<f64> = log.iter().map(|l| l.0).collect();
    sort(&mut each);
    let failed: Vec<&(f64, bool, Vec<u8>, String)> = log.iter().filter(|l| l.1).collect();
    let mut held = 0;
    let mut k = 0;
    while k < b.tabs.len() {
        held += b.tabs[k].source.len();
        k += 1;
    }
    eprintln!(
        "lector: all {} pages came in {:.1} s ({} failed, {} never came); each took {:.0} ms at the median, {:.0} at 90%, {:.0} at most",
        log.len(),
        total / 1000.0,
        failed.len(),
        n - log.len(),
        at_fraction(&each, 0.5),
        at_fraction(&each, 0.9),
        at_fraction(&each, 1.0)
    );
    eprintln!(
        "lector: half the tabs were ready at {:.1} s, 90% at {:.1} s; {} threads started in all",
        at_fraction(&came, 0.5) / 1000.0,
        at_fraction(&came, 0.9) / 1000.0,
        b.loader.threads
    );
    eprintln!(
        "lector: memory {} KB now, {} KB at the peak; the tabs hold {} KB of Markdown",
        memory_kb(b"VmRSS:"),
        memory_kb(b"VmHWM:"),
        held / 1024
    );
    let mut slow: Vec<(f64, Vec<u8>)> = log.iter().filter(|l| !l.1).map(|l| (l.0, l.2.clone())).collect();
    slow.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
    let mut k = 0;
    while k < slow.len() && k < 5 {
        eprintln!("lector:   slow: {:.0} ms {}", slow[k].0, String::from_utf8_lossy(&slow[k].1));
        k += 1;
    }
    let mut k = 0;
    while k < failed.len() {
        let why = failed[k].3.lines().next().unwrap_or("").to_string();
        eprintln!("lector:   failed: {} ({})", String::from_utf8_lossy(&failed[k].2), why);
        k += 1;
    }
    // Pages that came with an error status (lector shows them, with a note at the top).
    let note = b"> The server answered with status ";
    let mut statuses: Vec<String> = Vec::new();
    let mut k = 0;
    while k < b.tabs.len() {
        let src = if k == b.current { b.page.source().to_vec() } else { b.tabs[k].source.clone() };
        if src.starts_with(note) && src.len() >= note.len() + 3 {
            let code = String::from_utf8_lossy(&src[note.len()..note.len() + 3]).to_string();
            statuses.push(format!("{} {}", code, String::from_utf8_lossy(&host_of(&b.tabs[k].asked))));
        }
        k += 1;
    }
    eprintln!("lector: {} pages came with an error status: {}", statuses.len(), statuses.join(", "));
    eprintln!("lector: holding the strip for a picture");
    std::thread::sleep(std::time::Duration::from_secs(3));

    // Every tab to the front in turn.
    let mut switches: Vec<f64> = Vec::new();
    let mut worst = (0.0, Vec::new());
    let mut k = 0;
    while k < b.tabs.len() {
        let t = Instant::now();
        b.switch(k)?;
        b.c.sync()?;
        let took = ms(&t);
        if took > worst.0 {
            worst = (took, b.address.clone());
        }
        switches.push(took);
        while b.c.has_pending() {
            let _ = b.c.next_event()?;
        }
        k += 1;
    }
    sort(&mut switches);
    eprintln!(
        "lector: brought each of {} tabs to the front (laid out, drawn, on the server) in {:.1} ms at the median, {:.1} at 90%, {:.1} at most ({})",
        switches.len(),
        at_fraction(&switches, 0.5),
        at_fraction(&switches, 0.9),
        worst.0,
        String::from_utf8_lossy(&worst.1)
    );
    let mid = b.tabs.len() / 2;
    b.switch(mid)?;
    b.c.sync()?;
    eprintln!("lector: showing tab {} of {}", mid + 1, b.tabs.len());
    std::thread::sleep(std::time::Duration::from_secs(3));
    let t = Instant::now();
    b.close_many(0, true)?;
    b.c.sync()?;
    eprintln!(
        "lector: closed all tabs but the first in {:.1} ms; memory {} KB now",
        ms(&t),
        memory_kb(b"VmRSS:")
    );
    Ok(())
}
