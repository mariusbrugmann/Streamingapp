//! Plays torrents: finds the video, stores what is needed of it, and serves it to the player.

mod files;
#[allow(dead_code)] // Used from the next commit on.
mod parts;

pub use files::choose_file;
