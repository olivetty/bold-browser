//! Until December 2026 the name was lector. What a person had under that name is moved once, before anything else is asked of `paths`,
//! which would make the new folders empty.

use std::env;
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::PathBuf;

use crate::paths;

/// Moves it, if it is there and was not moved. An error: that lector still runs, and its files are in use.
pub fn take() -> Result<(), String> {
    if env::var_os("BOLD_HOME").is_some() { return Ok(()) }
    take_over(&paths::places("lector"), &paths::places("bold"))
}

fn take_over(old: &[PathBuf; 3], new: &[PathBuf; 3]) -> Result<(), String> {
    let left: Vec<_> = old.iter().zip(new).filter(|(old, new)| old.is_dir() && !new.exists()).collect();
    if left.is_empty() { return Ok(()) }
    if File::open(old[0].join("lock")).is_ok_and(|lock| lock.try_lock().is_err()) {
        return Err("lector, as Bold was called before, still runs: quit it, then start Bold again".into());
    }
    for (old, new) in left {
        match fs::rename(old, new) {
            // Two of them may be one folder, and two of us may start at once.
            Err(e) if e.kind() == ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("{} was not moved to {}: {e}", old.display(), new.display())),
            Ok(()) => {}
        }
        let _ = fs::remove_file(new.join("lector.sock"));
        // An address of ours has the name in it.
        let session = new.join("session.json");
        if let Ok(said) = fs::read_to_string(&session) {
            paths::write(&session, said.replace("\"lector:history\"", "\"bold:history\"").as_bytes());
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_lector_had_is_moved_once() {
        let all = env::temp_dir().join(format!("bold-legacy-{}", std::process::id()));
        // As on a Mac: the data and the state in one folder.
        let places = |name: &str| ["data", "data", "cache"].map(|kind| all.join(kind).join(name));
        let (old, new) = (places("lector"), places("bold"));
        fs::create_dir_all(&old[0]).unwrap();
        fs::create_dir_all(&old[2]).unwrap();
        fs::write(old[0].join("session.json"), r#"{"tabs":[{"url":"lector:history"},{"url":"https://example.com/lector"}]}"#).unwrap();
        fs::write(old[0].join("history"), "kept").unwrap();

        let lock = File::create(old[0].join("lock")).unwrap();
        lock.lock().unwrap();
        assert!(take_over(&old, &new).is_err());
        assert!(old[0].exists() && !new[0].exists());
        drop(lock);

        take_over(&old, &new).unwrap();
        assert!(new[2].is_dir() && !old[0].exists() && !old[2].exists());
        assert_eq!(fs::read_to_string(new[0].join("history")).unwrap(), "kept");
        assert_eq!(fs::read_to_string(new[0].join("session.json")).unwrap(), r#"{"tabs":[{"url":"bold:history"},{"url":"https://example.com/lector"}]}"#);

        // An old folder that comes again does not go over the new one.
        fs::create_dir_all(&old[0]).unwrap();
        fs::write(old[0].join("history"), "another").unwrap();
        take_over(&old, &new).unwrap();
        assert_eq!(fs::read_to_string(new[0].join("history")).unwrap(), "kept");
        fs::remove_dir_all(all).unwrap();
    }
}
