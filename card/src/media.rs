//! What plays, in the same words for every system: `player.rs` asks Chromium's own media controls for it.

pub const SECOND: i64 = 1_000_000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Now {
    pub playing: bool,
    pub title: String,
    pub artist: String,
    /// Its picture: the file, or on a Mac the picture itself (base64).
    pub art: String,
    pub track: String,
    /// In microseconds, as all times here; none for a live stream.
    pub length: Option<i64>,
    pub previous: bool,
    pub next: bool,
}

pub enum Do {
    PlayPause,
    Pause,
    Previous,
    Next,
    Seek(i64),
    /// In this track: MPRIS wants its name.
    To(#[cfg_attr(target_os = "macos", allow(dead_code))] String, i64),
    Where,
}
