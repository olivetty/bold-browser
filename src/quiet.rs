//! What Chromium tells others by itself, turned off. `tests/quiet.py` watches that it stays so.
//!
//! Two things are left: its updates, which bring the lists of certificates that were revoked, and a dictionary, once.

use cef::*;

use crate::glue::{owned, string};

/// Google's services: the account and its sync, experiments, reports about sites of theirs. And `<a ping>`, which tells a
/// site of a click.
const SWITCHES: [&str; 4] = ["disable-background-networking", "disable-domain-reliability", "disable-sync", "no-pings"];

const FEATURES: [&str; 10] = [
    // Reports that sites ask for: errors, and how the person's network does.
    "Reporting",
    "NetworkErrorLogging",
    // The shape of every form, sent to Google.
    "AutofillServerCommunication",
    // A connection kept open to Google, for a search that may come: it tells when lector is open.
    "PreconnectToSearch",
    // Whether Google's AI mode is allowed here, and what time it is.
    "AimServerRequestOnStartupEnabled",
    "AimServerRequestOnIdentityChangeEnabled",
    "AimUrlNavigationFetchEnabled",
    "NetworkTimeServiceQuerying",
    // Interests for ads, worked out from the history; which ad was seen before a purchase.
    "BrowsingTopics",
    "ConversionMeasurement",
];

/// Before Chromium reads its command line.
pub fn hush(line: &CommandLine) {
    for switch in SWITCHES {
        line.append_switch(Some(&string(switch)));
    }
    line.append_switch_with_value(Some(&string("allow-browser-signin")), Some(&string("false")));
    // All that goes over the network, written to a file: every address, every cookie.
    line.remove_switch(Some(&string("log-net-log")));
    add(line, "disable-features", &FEATURES.join(","));
}

/// Chromium keeps a history of its own, which "Forget" would not reach. Ours is the only one: `history/`.
pub fn keep_no_history() {
    let (Some(all), Some(mut yes)) = (request_context_get_global_context(), value_create()) else { return };
    yes.set_bool(1);
    // Without a string to write an error into, CEF does nothing.
    let mut error = string("-");
    if all.set_preference(Some(&string("history.saving_disabled")), Some(&mut yes), Some(&mut error)) != 1 {
        eprintln!("lector: Chromium keeps a history of its own: {error}");
    }
}

/// Adds to a list on the command line: a second switch of the same name would replace the first, and CEF has its own.
pub fn add(line: &CommandLine, switch: &str, more: &str) {
    let name = string(switch);
    let all = match owned(line.switch_value(Some(&name))) {
        before if before.is_empty() => more.to_string(),
        before => format!("{before},{more}"),
    };
    line.remove_switch(Some(&name));
    line.append_switch_with_value(Some(&name), Some(&string(&all)));
}
