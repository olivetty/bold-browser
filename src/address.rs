//! Addresses: what a person types, and where an agent may go.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, ToSocketAddrs};

use url::{Host, Url};

/// What was typed in the address bar, as an address: a site, or else a search.
pub fn typed(text: &str) -> String {
    let text = text.trim();
    let web = |url: &Url| matches!(url.scheme(), "http" | "https" | "file" | "about" | "chrome" | "view-source" | "lector");
    if let Ok(url) = Url::parse(text)
        && web(&url)
    {
        return url.into();
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    let local = name == "localhost" || name.parse::<Ipv4Addr>().is_ok();
    if !text.contains(char::is_whitespace) && (local || (name.contains('.') && !name.starts_with('.') && !name.ends_with('.'))) {
        let scheme = if local { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{text}")) {
            return url.into();
        }
    }
    search(text)
}

/// The page of results for some words.
pub fn search(words: &str) -> String {
    Url::parse_with_params("https://www.google.com/search", [("q", words)]).map(String::from).unwrap_or_default()
}

/// What was searched for, if the address is such a page.
pub fn searched(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://www.google.")?;
    if !rest.split_once('/')?.1.starts_with("search?") { return None }
    Url::parse(url).ok()?.query_pairs().find(|(name, words)| name == "q" && !words.trim().is_empty()).map(|(_, words)| words.trim().into())
}

/// An address this computer or its network answers, not the web.
pub fn private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => private4(ip),
        IpAddr::V6(ip) => {
            let s = ip.segments();
            match ip.to_ipv4_mapped() {
                Some(v4) => private4(v4),
                None => {
                    ip.is_loopback() || ip.is_unspecified() || ip.is_multicast() || (s[0] & 0xfe00) == 0xfc00 || (s[0] & 0xffc0) == 0xfe80
                        // 6to4 and NAT64 carry an IPv4 address inside.
                        || (s[0] == 0x2002 && private4(inner(s[1], s[2])))
                        || (ip.octets().starts_with(&Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0).octets()[..12]) && private4(inner(s[6], s[7])))
                }
            }
        }
    }
}

fn inner(a: u16, b: u16) -> Ipv4Addr {
    Ipv4Addr::from((u32::from(a) << 16) | u32::from(b))
}

fn private4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() || a == 0 || a >= 240
        || (a == 100 && (64..128).contains(&b)) // carrier NAT
        || (a == 192 && b == 0 && c == 0)
        || (a == 198 && (18..20).contains(&b))
}

/// Whether an address names a private host by itself, without asking DNS. For each request of an agent's page.
pub fn names_private(url: &str) -> bool {
    match Url::parse(url).ok().as_ref().and_then(Url::host) {
        Some(Host::Ipv4(ip)) => private(ip.into()),
        Some(Host::Ipv6(ip)) => private(ip.into()),
        Some(Host::Domain(name)) => {
            let name = name.trim_end_matches('.');
            name == "localhost" || name.ends_with(".localhost") || name.ends_with(".local") || name.ends_with(".internal")
        }
        None => false,
    }
}

/// Whether an agent may open `url`: the web, and not this computer or its network unless `allow_private`.
/// A name is looked up here and again by Chromium, so one that changes its answer in between is not caught.
pub fn allowed(url: &str, allow_private: bool) -> Result<String, String> {
    let parsed = Url::parse(url.trim()).map_err(|_| format!("\"{url}\" is not an address: give one that starts with https://"))?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err(format!("only http and https addresses can be opened, not {}:", parsed.scheme()));
    }
    let host = parsed.host_str().unwrap_or_default().trim_matches(['[', ']']).to_string();
    if !allow_private {
        let port = parsed.port_or_known_default().unwrap_or(443);
        let resolves_private = || (host.as_str(), port).to_socket_addrs().is_ok_and(|mut all| all.any(|a| private(a.ip())));
        if names_private(parsed.as_str()) || resolves_private() {
            return Err(format!("{host} is on this computer or its network; lector --mcp --allow-private lets an agent open it"));
        }
    }
    Ok(parsed.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typed_text_is_a_site_or_a_search() {
        assert_eq!(typed("example.com/a b"), "https://www.google.com/search?q=example.com%2Fa+b");
        assert_eq!(typed(" example.com/a "), "https://example.com/a");
        assert_eq!(typed("localhost:8080/x"), "http://localhost:8080/x");
        assert_eq!(typed("https://x.ro"), "https://x.ro/");
        assert_eq!(typed("ce faci?"), "https://www.google.com/search?q=ce+faci%3F");
        assert_eq!(typed("rust"), "https://www.google.com/search?q=rust");
        assert!(typed("javascript:alert(1)").starts_with("https://www.google.com/"));
        assert!(typed("data:text/html,x").starts_with("https://www.google.com/"));
    }

    #[test]
    fn an_agent_stays_on_the_web() {
        for url in [
            "http://127.0.0.1/", "http://2130706433/", "http://0x7f.1/", "http://[::1]/", "http://[::ffff:10.0.0.1]/", "http://[2002:7f00:1::]/", "http://[64:ff9b::a00:1]/",
            "http://10.1.2.3/", "http://169.254.169.254/latest", "http://100.64.0.1/", "http://localhost:3000", "http://a.localhost/", "http://printer.local/", "file:///etc/passwd", "chrome://version",
        ] {
            assert!(allowed(url, false).is_err(), "{url}");
        }
        assert!(allowed("http://localhost:3000", true).is_ok() && allowed("file:///etc/passwd", true).is_err());
        assert!(allowed("https://1.1.1.1/", false).is_ok());
    }
}
