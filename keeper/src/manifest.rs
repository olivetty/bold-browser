//! The list of a version's files, with the SHA-256 of each. For a version that is downloaded it is signed: whoever has the
//! server, or the way to it, still cannot give out a Bold that is not ours.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Component, Path};

use ed25519_dalek::{Signature, VerifyingKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::versions::{PROGRAM, Version};

/// The public half of the key that signs, in hexadecimal. Tests build with their own.
const KEY: &str = match option_env!("BOLD_KEY") { Some(key) => key, None => OURS };
#[cfg(not(target_os = "macos"))]
const OURS: &str = include_str!("../key.pub");
#[cfg(target_os = "macos")]
const OURS: &str = include_str!("../key-mac.pub");

const MOST_FILES: usize = 4000;
const MOST_BYTES: u64 = 4 << 30;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    /// A program.
    #[serde(default)]
    pub run: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    pub files: Vec<Item>,
}

pub fn from_hex<const N: usize>(text: &str) -> Option<[u8; N]> {
    let text = text.trim();
    if text.len() != 2 * N || !text.is_ascii() { return None }
    let mut bytes = [0; N];
    for (i, byte) in bytes.iter_mut().enumerate() { *byte = u8::from_str_radix(&text[2 * i..2 * i + 2], 16).ok()? }
    Some(bytes)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

impl Manifest {
    /// The list, if it was signed with our key and could not write outside of its own folder.
    pub fn signed(text: &[u8], signature: &str) -> Result<Manifest, String> {
        Manifest::signed_by(KEY, text, signature)
    }

    fn signed_by(key: &str, text: &[u8], signature: &str) -> Result<Manifest, String> {
        let key = from_hex(key).and_then(|k| VerifyingKey::from_bytes(&k).ok()).ok_or("no key to check with")?;
        let signature = Signature::from_bytes(&from_hex(signature).ok_or("the signature is not one")?);
        key.verify_strict(text, &signature).map_err(|_| "the list is not signed by us")?;
        let manifest: Manifest = serde_json::from_slice(text).map_err(|e| e.to_string())?;
        manifest.check()?;
        Ok(manifest)
    }

    fn check(&self) -> Result<(), String> {
        Version::read(&self.version).ok_or("a version without a number")?;
        let whole = self.files.iter().fold(0u64, |sum, f| sum.saturating_add(f.size));
        if self.files.len() > MOST_FILES || whole > MOST_BYTES { return Err("too large to be Bold".into()) }
        for file in &self.files {
            let inside = !file.path.is_empty() && !file.path.contains('\0') && Path::new(&file.path).components().all(|c| matches!(c, Component::Normal(_)));
            if !inside || file.path == "manifest.json" { return Err(format!("a file may not be at {:?}", file.path)) }
            if from_hex::<32>(&file.sha256).is_none() || file.sha256.bytes().any(|b| b.is_ascii_uppercase()) { return Err(format!("{} has no SHA-256", file.path)) }
        }
        if !self.files.iter().any(|f| f.path == PROGRAM && f.run) { return Err("there is no Bold in it".into()) }
        Ok(())
    }

    /// Lists what is in the folder of a version, and leaves the list there.
    pub fn write(folder: &Path, version: &str) -> io::Result<(Manifest, Vec<u8>)> {
        Version::read(version).ok_or_else(|| io::Error::other("a version is like 1.2.3"))?;
        let mut all = Vec::new();
        files(folder, "", &mut all)?;
        let manifest = Manifest { version: version.into(), files: all };
        let text = serde_json::to_vec_pretty(&manifest)?;
        fs::write(folder.join("manifest.json"), &text)?;
        Ok((manifest, text))
    }

    pub fn of(folder: &Path) -> Option<Manifest> {
        serde_json::from_slice(&fs::read(folder.join("manifest.json")).ok()?).ok()
    }
}

fn files(folder: &Path, under: &str, all: &mut Vec<Item>) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(folder.join(under))?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().into_string().map_err(|n| io::Error::other(format!("{n:?}")))?;
        let path = if under.is_empty() { name } else { format!("{under}/{name}") };
        let about = entry.metadata()?;
        if about.is_dir() {
            files(folder, &path, all)?;
        } else if about.is_file() && path != "manifest.json" {
            let (size, sha256) = copy(File::open(entry.path())?, io::sink())?;
            all.push(Item { path, size, sha256, run: about.permissions().mode() & 0o111 != 0 });
        } else if !about.is_file() {
            return Err(io::Error::other(format!("{path} is neither a file nor a folder")));
        }
    }
    Ok(())
}

/// Copies what `from` holds, and says how much it was and its SHA-256.
pub fn copy(mut from: impl Read, mut to: impl Write) -> io::Result<(u64, String)> {
    let (mut sum, mut size, mut part) = (Sha256::new(), 0, vec![0; 1 << 17]);
    loop {
        let n = match from.read(&mut part) {
            Ok(0) => return Ok((size, hex(&sum.finalize()))),
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            n => n?,
        };
        sum.update(&part[..n]);
        to.write_all(&part[..n])?;
        size += n as u64;
    }
}

pub fn is(path: &Path, item: &Item) -> bool {
    path.symlink_metadata().is_ok_and(|m| m.is_file() && m.len() == item.size) && File::open(path).and_then(|f| copy(f, io::sink())).is_ok_and(|(_, sum)| sum == item.sha256)
}

#[cfg(test)]
mod tests {
    use ed25519_dalek::{Signer, SigningKey};

    use super::*;

    #[test]
    fn only_what_we_signed_and_only_inside_its_folder() {
        let key = SigningKey::from_bytes(&[7; 32]);
        let ours = hex(key.verifying_key().as_bytes());
        let read = |text: &str, key: &SigningKey| Manifest::signed_by(&ours, text.as_bytes(), &hex(&key.sign(text.as_bytes()).to_bytes())).map(|m| m.version);
        let sum = "a".repeat(64);
        let list = |path: &str| format!(r#"{{"version":"1.0.0","files":[{{"path":"{PROGRAM}","size":1,"sha256":"{sum}","run":true}},{{"path":"{path}","size":1,"sha256":"{sum}"}}]}}"#);
        assert_eq!(read(&list("locales/ro.pak"), &key), Ok("1.0.0".into()));
        assert!(read(&list("ok"), &SigningKey::from_bytes(&[8; 32])).is_err());
        let good = list("ok");
        assert!(Manifest::signed_by(&ours, good.replace("ok", "ko").as_bytes(), &hex(&key.sign(good.as_bytes()).to_bytes())).is_err());
        for wrong in ["../x", "/etc/x", "a/../../x", "", "./x", "manifest.json"] { assert!(read(&list(wrong), &key).is_err(), "{wrong}") }
        assert!(read(&list("x").replace("1.0.0", "../../x"), &key).is_err());
    }
}
