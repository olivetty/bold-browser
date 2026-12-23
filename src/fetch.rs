//! A page fetched through Chromium's own network stack, without opening a browser for it: the same TLS and HTTP/2 as
//! Chrome, the agent's cookies, and nothing rendered.

use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use cef::*;
use encoding_rs::Encoding;
use url::Url;

use crate::glue::{ask, owned, string};
use crate::{address, app};

/// Whose cookies and cache a request uses.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Who {
    Person,
    Agent,
}

pub struct Fetched {
    pub status: i32,
    /// Where it ended, after redirects.
    pub url: String,
    pub mime: String,
    charset: String,
    pub body: Vec<u8>,
}

const LARGEST: usize = 32 << 20;
const STOP_ON_REDIRECT: i32 = 1 << 7;
const ALLOW_STORED_CREDENTIALS: i32 = 1 << 3;

/// What Chrome sends when a person opens a page. Chromium adds the rest (User-Agent, Accept-Encoding, cookies).
/// It also writes the `Sec-Fetch` headers itself, as for a request that a page makes, not as for a page opened: a site that
/// minds answers 403, and then the page is opened in a browser.
/// The brands are those of the CEF build in use; `tests/agent.py` compares them with a real page's.
const HEADERS: [(&str, &str); 5] = [
    ("sec-ch-ua", r#""Not.A/Brand";v="24", "Chromium";v="158""#),
    ("sec-ch-ua-mobile", "?0"),
    ("sec-ch-ua-platform", r#""Linux""#),
    ("Upgrade-Insecure-Requests", "1"),
    ("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/jxl,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7"),
];

struct Got {
    status: i32,
    mime: String,
    charset: String,
    location: String,
    error: Option<String>,
    body: Vec<u8>,
}

type Body = Arc<Mutex<Vec<u8>>>;
type Done = Arc<Mutex<Option<mpsc::Sender<Got>>>>;

wrap_urlrequest_client! {
    struct Receiver {
        body: Body,
        done: Done,
    }
    impl UrlrequestClient {
        fn on_download_data(&self, request: Option<&mut Urlrequest>, data: *const u8, length: usize) {
            let mut body = self.body.lock().unwrap();
            // SAFETY: CEF lends `length` bytes at `data` for this call.
            body.extend_from_slice(unsafe { std::slice::from_raw_parts(data, length) });
            if body.len() > LARGEST && let Some(request) = request { request.cancel() }
        }
        fn on_request_complete(&self, request: Option<&mut Urlrequest>) {
            let Some(done) = self.done.lock().unwrap().take() else { return };
            let body = std::mem::take(&mut *self.body.lock().unwrap());
            let mut got = Got { status: 0, mime: String::new(), charset: String::new(), location: String::new(), error: None, body };
            if let Some(request) = request {
                if let Some(answer) = request.response() {
                    got.status = answer.status();
                    got.mime = owned(answer.mime_type());
                    got.charset = owned(answer.charset());
                    got.location = owned(answer.header_by_name(Some(&string("Location"))));
                }
                if got.status == 0 || got.body.len() > LARGEST { got.error = Some(format!("{:?}", request.request_error())) }
            }
            let _ = done.send(got);
        }
    }
}

/// Fetches `url`, following redirects by hand so that each step is checked as the first was. Not from the UI thread.
pub fn get(url: &str, who: Who, allow_private: bool) -> Result<Fetched, String> {
    let mut url = address::allowed(url, allow_private)?;
    for _ in 0..12 {
        let got = once(&url, who)?;
        if got.body.len() > LARGEST {
            return Err(format!("{url} is larger than {} MB", LARGEST >> 20));
        }
        if (300..400).contains(&got.status) && !got.location.is_empty() {
            let next = Url::parse(&url).and_then(|u| u.join(&got.location)).map_err(|_| format!("{url} leads nowhere"))?;
            url = address::allowed(next.as_str(), allow_private)?;
            continue;
        }
        if let Some(error) = got.error {
            return Err(format!("{url} did not answer: {}", error.trim_start_matches("Errorcode(").trim_end_matches(')')));
        }
        return Ok(Fetched { status: got.status, url, mime: got.mime, charset: got.charset, body: got.body });
    }
    Err(format!("{url} redirects without end"))
}

/// Asks without a name: no cookies go, none are kept. Soon, or not at all.
pub fn unnamed(url: &str) -> Option<Vec<u8>> {
    let got = send(url, Who::Person, STOP_ON_REDIRECT, &[], Duration::from_secs(1)).ok()?;
    (got.status == 200).then_some(got.body)
}

fn once(url: &str, who: Who) -> Result<Got, String> {
    send(url, who, ALLOW_STORED_CREDENTIALS | STOP_ON_REDIRECT, &HEADERS, Duration::from_secs(30))
}

fn send(url: &str, who: Who, flags: i32, headers: &'static [(&str, &str)], wait: Duration) -> Result<Got, String> {
    let (send, receive) = mpsc::channel();
    let address = url.to_string();
    let request = ask(move || {
        let mut request = request_create()?;
        request.set_url(Some(&string(&address)));
        request.set_flags(flags);
        for (name, value) in headers {
            request.set_header_by_name(Some(&string(name)), Some(&string(value)), 1);
        }
        let mut client = Receiver::new(Body::default(), Arc::new(Mutex::new(Some(send))));
        urlrequest_create(Some(&mut request), Some(&mut client), app::context(who).as_mut())
    })?
    .ok_or("the request could not start")?;
    receive.recv_timeout(wait).map_err(|_| {
        request.cancel();
        format!("{url} did not answer in {} s", wait.as_secs())
    })
}

impl Fetched {
    pub fn is_html(&self) -> bool {
        matches!(self.mime.as_str(), "text/html" | "application/xhtml+xml") || (self.mime.is_empty() && self.body.trim_ascii_start().starts_with(b"<"))
    }

    pub fn is_text(&self) -> bool {
        self.mime.starts_with("text/") || ["json", "xml", "javascript", "yaml"].iter().any(|kind| self.mime.contains(kind))
    }

    /// The body as text: by its byte order mark, the server's word, the page's own `<meta>`, or else UTF-8 when it is
    /// that, and what browsers assume when it isn't.
    pub fn text(&self) -> String {
        let named = Encoding::for_label(self.charset.as_bytes()).or_else(|| in_meta(&self.body));
        let guess = || if std::str::from_utf8(&self.body).is_ok() { encoding_rs::UTF_8 } else { encoding_rs::WINDOWS_1252 };
        named.unwrap_or_else(guess).decode(&self.body).0.into_owned()
    }
}

fn in_meta(body: &[u8]) -> Option<&'static Encoding> {
    let head = String::from_utf8_lossy(&body[..body.len().min(1024)]).to_ascii_lowercase();
    let after = head.split("<meta").skip(1).find_map(|m| m.split('>').next()?.split("charset=").nth(1))?;
    let label: String = after.trim_start_matches(['"', '\'']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_:".contains(*c)).collect();
    let found = Encoding::for_label(label.as_bytes())?;
    // A page read this far as ASCII is not UTF-16, whatever it says.
    Some(if found == encoding_rs::UTF_16LE || found == encoding_rs::UTF_16BE { encoding_rs::UTF_8 } else { found })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(charset: &str, body: &[u8]) -> String {
        Fetched { status: 200, url: String::new(), mime: "text/html".into(), charset: charset.into(), body: body.into() }.text()
    }

    #[test]
    fn letters_come_out_whatever_the_page_is_written_in() {
        assert_eq!(page("iso-8859-2", b"\xbaapte"), "şapte");
        assert_eq!(page("", b"<meta charset='iso-8859-2'>\xba"), "<meta charset='iso-8859-2'>ş");
        assert_eq!(page("", "ș".as_bytes()), "ș");
        assert_eq!(page("", b"caf\xe9"), "café");
        assert_eq!(page("", "<meta charset=utf-16>ț".as_bytes()), "<meta charset=utf-16>ț");
    }
}
