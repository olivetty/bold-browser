//! The folders of versions, and what is known of each.

use std::path::{Path, PathBuf};
use std::{env, fs};

/// What is started, in the folder of a version. On a Mac that holds the application, whole.
pub const PROGRAM: &str = if cfg!(target_os = "macos") { "The Bold Browser.app/Contents/MacOS/bold" } else { "bold" };
#[cfg(target_os = "macos")]
pub const APP: &str = "The Bold Browser.app";
/// Neither seen to work nor to fail, this many times: it hangs.
const TRIES: u64 = 3;

/// `0.3.1`, or `0.3.1+2` for the second one built on this computer after it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version([u32; 4]);

impl Version {
    pub fn read(text: &str) -> Option<Version> {
        let (main, local) = text.split_once('+').unwrap_or((text, "0"));
        let mut parts = main.split('.').map(|p| if p.bytes().all(|b| b.is_ascii_digit()) { p.parse().ok() } else { None });
        let version = Version([parts.next()??, parts.next()??, parts.next()??, local.parse().ok()?]);
        // Only as we write it: it becomes the name of a folder.
        (parts.next().is_none() && version.to_string() == text).then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [a, b, c, local] = self.0;
        write!(f, "{a}.{b}.{c}")?;
        if local > 0 { write!(f, "+{local}")? }
        Ok(())
    }
}

/// How a version did when it was started.
#[derive(Clone, Copy)]
pub enum Mark {
    /// Its window was there, and stayed.
    Good,
    /// It ended by itself before that, and an older one did not.
    Bad,
    /// How many times it was started and neither is known: as many bytes.
    Tried,
}

pub struct Versions {
    /// The person's own, where new ones come.
    pub own: PathBuf,
    base: Option<PathBuf>,
}

impl Versions {
    pub fn here() -> Versions {
        let own = env::var_os("BOLD_APP").map(PathBuf::from).unwrap_or_else(|| PathBuf::from(env::var_os("HOME").unwrap_or_default()).join(if cfg!(target_os = "macos") { "Library/Application Support/bold/app" } else { ".local/lib/bold" }));
        // Each version brings its own way to update: that one is told where the package's is.
        let start = env::var_os("BOLD_START").map(PathBuf::from).filter(|p| p.is_file()).or_else(|| env::current_exe().ok());
        let base = start.and_then(|p| p.parent().map(Path::to_path_buf)).filter(|b| *b != own);
        Versions { own, base }
    }

    pub fn folder(&self) -> PathBuf {
        self.own.join("versions")
    }

    /// All that are whole, the newest first.
    pub fn all(&self) -> Vec<(Version, PathBuf)> {
        let mut all: Vec<(Version, PathBuf)> = [Some(&self.own), self.base.as_ref()].into_iter().flatten()
            .filter_map(|r| fs::read_dir(r.join("versions")).ok()).flatten().flatten()
            .filter_map(|e| Some((Version::read(e.file_name().to_str()?)?, e.path())))
            .filter(|(_, path)| path.join("manifest.json").is_file() && path.join(PROGRAM).is_file())
            .collect();
        all.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
        all.dedup_by_key(|(version, _)| *version);
        all
    }

    pub fn mark(&self, version: Version, mark: Mark) -> PathBuf {
        let name = match mark { Mark::Good => "good", Mark::Bad => "bad", Mark::Tried => "tried" };
        self.own.join("state").join(format!("{name}-{version}"))
    }

    pub fn is(&self, version: Version, mark: Mark) -> bool {
        self.mark(version, mark).exists()
    }

    pub fn set(&self, version: Version, mark: Mark, what: &str) -> Result<(), String> {
        let path = self.mark(version, mark);
        fs::create_dir_all(self.own.join("state")).and_then(|()| fs::write(&path, what)).map_err(|e| format!("{}: {e}", path.display()))
    }

    pub fn tries(&self, version: Version) -> u64 {
        fs::metadata(self.mark(version, Mark::Tried)).map_or(0, |m| m.len())
    }

    /// Not to be started, while there is another.
    pub fn hopeless(&self, version: Version) -> bool {
        self.is(version, Mark::Bad) || (!self.is(version, Mark::Good) && self.tries(version) >= TRIES)
    }

    /// The versions that run now: their files are still needed. On a Mac it is a copy that runs.
    pub fn running(&self) -> Vec<PathBuf> {
        let exes = fs::read_dir("/proc").into_iter().flatten().flatten().filter_map(|p| fs::read_link(p.path().join("exe")).ok());
        exes.filter_map(|exe| exe.parent().map(Path::to_path_buf)).filter(|folder| folder.starts_with(self.folder())).collect()
    }

    /// Takes away what will not be started again. The newest, and the newest that did well, stay.
    pub fn prune(&self) {
        let all = self.all();
        let keep: Vec<Version> = all.iter().filter(|(v, _)| !self.is(*v, Mark::Bad)).take(1).chain(all.iter().filter(|(v, _)| self.is(*v, Mark::Good)).take(1)).map(|(v, _)| *v).collect();
        let running = self.running();
        for entry in fs::read_dir(self.folder()).into_iter().flatten().flatten() {
            let version = entry.file_name().to_str().and_then(Version::read);
            if version.is_some_and(|v| !keep.contains(&v)) && !running.contains(&entry.path()) {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
        // What is known of versions long gone. That one was bad stays known: it could be offered again.
        for entry in fs::read_dir(self.own.join("state")).into_iter().flatten().flatten() {
            let name = entry.file_name();
            let gone = name.to_str().and_then(|n| n.strip_prefix("good-").or(n.strip_prefix("tried-"))).and_then(Version::read).is_some_and(|v| !self.all().iter().any(|(there, _)| *there == v));
            if gone { let _ = fs::remove_file(entry.path()); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::Version;

    #[test]
    fn versions_are_read_and_ordered() {
        let read = |t| Version::read(t);
        assert!(read("0.10.0") > read("0.9.9") && read("0.3.0+1") > read("0.3.0") && read("0.3.1") > read("0.3.0+7"));
        for wrong in ["", "1.2", "1.2.3.4", "1.2.x", "../1.2.3", "01.2.3", "1.2.3+0", "1.2.3+", "+1.2.3", "1.2.3/", "1.2.99999999999"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }
}
