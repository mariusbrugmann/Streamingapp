//! Stremio addon protocol client. Knows nothing about the interface or the player.

pub mod addon_list;
pub mod database;
pub mod history;
pub mod input;
mod json;
pub mod language;
pub mod library;
pub mod manifest;
pub mod model;
pub mod playback;
pub mod player;
pub mod prepare;
pub mod probe;
pub mod profile_file;
pub mod ranking;
pub mod registry;
pub mod router;
#[cfg(windows)]
pub mod secrets_windows;
pub mod stream_text;
pub mod subtitle_file;
pub mod titles;
pub mod transport;
pub mod watching;
