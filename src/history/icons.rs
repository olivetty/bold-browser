//! The icon of each site in the history, kept as a small picture: a list of pages must not ask the sites for theirs.

use std::collections::HashSet;
use std::time::Duration;
use std::{fs, path::PathBuf};

use cef::*;

use crate::glue::string;
use crate::paths;

const SIZE: u32 = 32;
/// Sites change their icons now and then.
const FRESH: Duration = Duration::from_secs(14 * 86400);
const LARGEST: usize = 16 << 10;

fn file(host: &str) -> Option<PathBuf> {
    let plain = !host.is_empty() && host.len() < 200 && !host.starts_with('.') && host.bytes().all(|b| b.is_ascii_alphanumeric() || b"-._:".contains(&b));
    plain.then(|| paths::icons().join(format!("{host}.png")))
}

/// The icon of a site, ready to be shown.
pub fn icon(host: &str) -> Option<String> {
    let bytes = fs::read(file(host)?).ok()?;
    Some(format!("data:image/png;base64,{}", CefString::from(&base64_encode(Some(&bytes)))))
}

wrap_download_image_callback! {
    struct Got { to: PathBuf }
    impl DownloadImageCallback {
        fn on_download_image_finished(&self, _url: Option<&CefString>, _status: i32, image: Option<&mut Image>) {
            let Some(image) = image else { return };
            let (mut width, mut height) = (0, 0);
            let Some(png) = image.as_png(1.0, 1, Some(&mut width), Some(&mut height)) else { return };
            let mut bytes = vec![0; png.size()];
            png.data(Some(&mut bytes), 0);
            if !bytes.is_empty() && bytes.len() <= LARGEST { paths::write_own(&self.to, &bytes) }
        }
    }
}

/// Keeps the icon that a page of `host` has shown.
pub fn keep_icon(browser: &Browser, host: &str, url: &str) {
    let Some(to) = file(host) else { return };
    let fresh = fs::metadata(&to).and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e < FRESH));
    if fresh || url.is_empty() { return }
    if let Some(host) = browser.host() {
        host.download_image(Some(&string(url)), 1, SIZE, 0, Some(&mut Got::new(to)));
    }
}

pub fn keep_only(hosts: HashSet<&str>) {
    for entry in fs::read_dir(paths::icons()).into_iter().flatten().flatten() {
        let name = entry.file_name();
        let host = name.to_str().and_then(|n| n.strip_suffix(".png"));
        if host.is_none_or(|h| !hosts.contains(h)) { let _ = fs::remove_file(entry.path()); }
    }
}
