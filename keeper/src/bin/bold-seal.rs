//! Our side of an update, not installed anywhere:
//!
//!   bold-seal --key FILE                         makes the key that signs, and prints its public half
//!   bold-seal --list FOLDER VERSION              writes the list of the files of a version, in its folder
//!   bold-seal --release FOLDER VERSION KEY OUT   the same, and in OUT all that a release needs, with the files in OUT/updates

use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::{env, thread};

use ed25519_dalek::{Signer, SigningKey};
use bold_keeper::manifest::{Manifest, copy, from_hex, hex};

type Try<T> = Result<T, Box<dyn std::error::Error>>;

fn release(folder: &Path, version: &str, key: &Path, out: &Path) -> Try<()> {
    let key = SigningKey::from_bytes(&from_hex(&fs::read_to_string(key)?).ok_or("this is not a key")?);
    let (manifest, text) = Manifest::write(folder, version)?;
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
    // Never over another one: whoever has Bold waits for updates signed with it.
    OpenOptions::new().write(true).create_new(true).mode(0o600).open(to)?.write_all(hex(&secret).as_bytes())?;
    println!("{}", hex(SigningKey::from_bytes(&secret).verifying_key().as_bytes()));
    Ok(())
}

fn main() -> Try<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--key", to] => make_key(to),
        ["--list", folder, version] => Ok(Manifest::write(Path::new(folder), version).map(|_| ())?),
        ["--release", folder, version, key, out] => release(Path::new(folder), version, Path::new(key), Path::new(out)),
        _ => Err("bold-seal --key FILE | --list FOLDER VERSION | --release FOLDER VERSION KEY OUT".into()),
    }
}
