//! The versions of lector on a computer: which one to start, and how a new one comes.
//!
//! Each version is a folder of its own, never changed once it is there. The person's are in `~/.local/lib/lector`; the one
//! that the package installed is next to `lector-start`, belongs to root, and is what is left when all others fail.

pub mod manifest;
pub mod start;
pub mod update;
pub mod versions;
