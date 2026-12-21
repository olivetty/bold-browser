// Copyright 2026 olivetty (https://github.com/olivetty)
// SPDX-License-Identifier: AGPL-3.0-only
//! LECTOR_BENCH_WEB=LIST: the Human view through lector-web, driven by itself. Each address of the file LIST (as
//! LECTOR_BENCH_TABS reads it) is opened through the same call as the address bar; for each, the bench reports when
//! WebKit's page came back converted, how large its Markdown is (what the Agent view shows) at first and after the
//! helper looked again, and how large lector's own fetch makes the same page, then holds 2 s for a picture. No
//! input is faked.
use super::*;

/// One turn of the window's loop with no input: waits up to `wait` ms for the helper, a load or the server, and
/// takes what came. Events that are not the helper's are passed over.
fn turn(b: &mut Browser, wait: u32) -> Result<(), String> {
    let wake = b.loader.wake;
    let (ready, woken) = b.c.wait_either(wake, wait);
    if woken {
        b.take_web()?;
        b.take_loads()?;
    }
    if ready {
        while b.c.wait(0) {
            let e = b.c.next_event()?;
            // The window's own new size and exposures are drawn, so that a person who resizes it sees it follow.
            match b.web_filter(e)? {
                Event::Resized(w, h) => {
                    if w != b.width {
                        b.page.layout(w);
                    }
                    b.width = w;
                    b.height = h;
                    b.full()?;
                }
                Event::Expose(..) => b.full()?,
                _ => {}
            }
        }
    }
    b.web_place()
}

pub(crate) fn web_bench(b: &mut Browser, list: &str) -> Result<(), String> {
    if b.web.link.is_none() {
        eprintln!("lector: LECTOR_BENCH_WEB: no lector-web listens, so there is nothing to measure");
        return Ok(());
    }
    let addresses = read_list(list)?;
    let t = Instant::now();
    while !b.web.showing() && t.elapsed().as_secs_f64() < 10.0 {
        turn(b, 50)?;
    }
    eprintln!("lector: lector-web's view came {:.0} ms after connecting", b.web.embedded_ms);
    eprintln!("lector: web    came at   Markdown (bytes)   later   looks   own fetch (bytes)   address");
    for address in addresses {
        let grabs = b.web.html_count;
        let t = Instant::now();
        b.open(address.clone())?;
        let mut first_ms = -1.0;
        let mut first = 0;
        while t.elapsed().as_secs_f64() < 30.0 {
            turn(b, 50)?;
            if b.web.html_count > grabs && b.tabs[b.current].loading == 0 {
                first_ms = ms(&t);
                first = b.page.source().len();
                break;
            }
        }
        // The helper looks at the page again 1.5 s and 5 s after it finished loading.
        let settle = Instant::now();
        while settle.elapsed().as_secs_f64() < 6.0 {
            turn(b, 50)?;
        }
        let last = b.page.source().len();
        let looks = b.web.html_count - grabs;
        let o = Instant::now();
        let own = match crate::load(&address) {
            Ok((md, _)) => md.len(),
            Err(_) => 0,
        };
        let own_ms = ms(&o);
        b.full()?;
        b.c.sync()?;
        eprintln!(
            "lector: web {:>7.0} ms {:>9} {:>9} {:>5} {:>9} {:>5.0} ms  {}",
            first_ms,
            first,
            last,
            looks,
            own,
            own_ms,
            String::from_utf8_lossy(&address)
        );
        std::thread::sleep(std::time::Duration::from_secs(2));
    }
    Ok(())
}

/// Waits up to 30 s for the front tab's page from the helper (its HTML, converted), taking what comes: the
/// milliseconds it took, or -1.
fn page_came(b: &mut Browser, grabs: usize, t: &Instant) -> Result<f64, String> {
    while t.elapsed().as_secs_f64() < 30.0 {
        turn(b, 50)?;
        if b.web.html_count > grabs && b.tabs[b.current].loading == 0 {
            return Ok(ms(t));
        }
    }
    Ok(-1.0)
}

/// Lets the window run for `seconds`, taking what comes, as a person who looks at the page.
fn hold(b: &mut Browser, seconds: f64) -> Result<(), String> {
    let t = Instant::now();
    while t.elapsed().as_secs_f64() < seconds {
        turn(b, 50)?;
    }
    b.full()?;
    b.c.sync()
}

/// LECTOR_BENCH_WEB_TABS=LIST: many tabs in the Human view through lector-web. Each address of LIST opens in a new
/// tab in front, through the same call as a link opened in a new tab; the bench waits for the helper's page (30 s at
/// most) and looks at it for 4 s. Then it comes back to every fifth tab through the same call as a click on the
/// strip, and times how long that page takes to come again. No input is faked. The memory of the helper and its
/// web processes is measured from outside, by the time of each line.
pub(crate) fn web_tabs_bench(b: &mut Browser, list: &str) -> Result<(), String> {
    if b.web.link.is_none() {
        eprintln!("lector: LECTOR_BENCH_WEB_TABS: no lector-web listens, so there is nothing to measure");
        return Ok(());
    }
    let addresses = read_list(list)?;
    let start = Instant::now();
    let first = b.tabs.len();
    eprintln!("lector: {} tabs to open, after the {} there", addresses.len(), first);
    for address in addresses {
        let grabs = b.web.html_count;
        let t = Instant::now();
        b.open_tab(address.clone(), true)?;
        let came = page_came(b, grabs, &t)?;
        let size = b.page.source().len();
        hold(b, 4.0)?;
        eprintln!(
            "lector: opened tab {:>3} at {:>6.1} s: page {:>6.0} ms, Markdown {:>8} bytes, lector {} KB  {}",
            b.current + 1,
            start.elapsed().as_secs_f64(),
            came,
            size,
            memory_kb(b"VmRSS:"),
            String::from_utf8_lossy(&address)
        );
    }
    let mut k = first;
    while k < b.tabs.len() {
        let grabs = b.web.html_count;
        let t = Instant::now();
        b.switch(k)?;
        let came = page_came(b, grabs, &t)?;
        let size = b.page.source().len();
        hold(b, 3.0)?;
        eprintln!(
            "lector: back to tab {:>3} at {:>6.1} s: page {:>6.0} ms, Markdown {:>8} bytes  {}",
            k + 1,
            start.elapsed().as_secs_f64(),
            came,
            size,
            String::from_utf8_lossy(&b.address)
        );
        k += 5;
    }
    eprintln!(
        "lector: {} tabs; lector {} KB now, {} KB at the peak; {:.0} s in all",
        b.tabs.len(),
        memory_kb(b"VmRSS:"),
        memory_kb(b"VmHWM:"),
        start.elapsed().as_secs_f64()
    );
    hold(b, 5.0)
}
