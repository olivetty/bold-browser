//! Our side of an update, not installed anywhere:
//!
//!   lector-seal --key FILE                         makes the key that signs, and prints its public half
//!   lector-seal --list FOLDER VERSION              writes the list of the files of a version, in its folder
//!   lector-seal --release FOLDER VERSION KEY OUT   the same, and in OUT all that a release needs, with the files in OUT/updates

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::Path;
use std::{env, thread};

use ed25519_dalek::{Signer, SigningKey};
use lector_keeper::manifest::{Item, Manifest, copy, from_hex, hex};
use lector_keeper::versions::Version;

type Try<T> = Result<T, Box<dyn std::error::Error>>;

fn files(folder: &Path, under: &str, all: &mut Vec<Item>) -> Try<()> {
    let mut entries: Vec<_> = fs::read_dir(folder.join(under))?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let name = entry.file_name().into_string().map_err(|n| format!("{n:?}"))?;
        let path = if under.is_empty() { name } else { format!("{under}/{name}") };
        let about = entry.metadata()?;
        if about.is_dir() {
            files(folder, &path, all)?;
        } else if about.is_file() && path != "manifest.json" {
            let (size, sha256) = copy(File::open(entry.path())?, io::sink())?;
            all.push(Item { path, size, sha256, run: about.permissions().mode() & 0o111 != 0 });
        } else if !about.is_file() {
            return Err(format!("{path} is neither a file nor a folder").into());
        }
    }
    Ok(())
}

fn list(folder: &Path, version: &str) -> Try<(Manifest, Vec<u8>)> {
    Version::read(version).ok_or("a version is like 1.2.3")?;
    let mut all = Vec::new();
    files(folder, "", &mut all)?;
    let manifest = Manifest { version: version.into(), files: all };
    let text = serde_json::to_vec_pretty(&manifest)?;
    fs::write(folder.join("manifest.json"), &text)?;
    Ok((manifest, text))
}

fn release(folder: &Path, version: &str, key: &Path, out: &Path) -> Try<()> {
    let key = SigningKey::from_bytes(&from_hex(&fs::read_to_string(key)?).ok_or("this is not a key")?);
    let (manifest, text) = list(folder, version)?;
    let updates = out.join("updates");
    fs::create_dir_all(&updates)?;
    let threads = thread::available_parallelism().map_or(1, |n| n.get() as u32 / 2).max(1);
    for file in &manifest.files {
        let to = updates.join(format!("{}.zst", file.sha256));
        if to.exists() { continue }
        let new = to.with_extension("new");
        let mut pack = zstd::Encoder::new(File::create(&new)?, 19)?;
        pack.multithread(threads)?;
        copy(File::open(folder.join(&file.path))?, &mut pack)?;
        pack.finish()?;
        fs::rename(new, to)?;
    }
    fs::write(out.join("manifest.json"), &text)?;
    fs::write(out.join("manifest.sig"), hex(&key.sign(&text).to_bytes()))?;
    // As those who update will read it.
    Manifest::signed(&text, &fs::read_to_string(out.join("manifest.sig"))?)?;
    Ok(())
}

fn make_key(to: &str) -> Try<()> {
    let mut secret = [0; 32];
    File::open("/dev/urandom")?.read_exact(&mut secret)?;
    // Never over another one: whoever has lector waits for updates signed with it.
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?.write_all(hex(&secret).as_bytes())?;
    println!("{}", hex(SigningKey::from_bytes(&secret).verifying_key().as_bytes()));
    Ok(())
}

fn main() -> Try<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--key", to] => make_key(to),
        ["--list", folder, version] => list(Path::new(folder), version).map(|_| ()),
        ["--release", folder, version, key, out] => release(Path::new(folder), version, Path::new(key), Path::new(out)),
        _ => Err("lector-seal --key FILE | --list FOLDER VERSION | --release FOLDER VERSION KEY OUT".into()),
    }
}
