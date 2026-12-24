//! The versions of Bold on a computer: which one to start, and how a new one comes.
//!
//! Each version is a folder of its own, never changed once it is there. The person's are in `~/.local/lib/bold`; the one
//! that the package installed is next to `bold-start`, belongs to root, and is what is left when all others fail. On a Mac see `mac.rs`.

#[cfg(target_os = "macos")]
pub mod mac;
pub mod manifest;
#[cfg(target_os = "linux")]
pub mod start;
pub mod update;
pub mod versions;
