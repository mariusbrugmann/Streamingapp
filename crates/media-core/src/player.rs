//! What the playback engine needs from a video player, and what the player reports.

use std::{fmt, path::PathBuf, sync::Arc};

use async_trait::async_trait;
use serde::{Serialize, Serializer};
use url::Url;

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("Only http and https addresses can be played.")]
    UnsupportedAddress,
    #[error("The player reported a problem: {0}")]
    Internal(String),
}

pub trait Player: Send + Sync {
    /// Replaces whatever is playing. The returned ID appears in later events.
    fn load(&self, request: &LoadRequest) -> Result<u64, PlayerError>;
    fn set_paused(&self, paused: bool) -> Result<(), PlayerError>;
    fn seek_to(&self, seconds: f64) -> Result<(), PlayerError>;
    fn stop(&self) -> Result<(), PlayerError>;
    /// From 0 to 100.
    fn set_volume(&self, percent: u8) -> Result<(), PlayerError>;
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError>;
    fn set_speed(&self, speed: f64) -> Result<(), PlayerError>;
    /// Applies to the current file only. `None` turns this kind off.
    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), PlayerError>;
    /// Adds a local file to the current video and shows it.
    fn add_subtitle(&self, file: &SubtitleFile) -> Result<(), PlayerError>;
    /// Later when above zero. Stays for the files after this one.
    fn set_subtitle_delay(&self, seconds: f64) -> Result<(), PlayerError>;
    /// 1 is the normal size. Stays for the files after this one.
    fn set_subtitle_scale(&self, scale: f64) -> Result<(), PlayerError>;
    /// Whether the graphics card may decode video, also for the files after this one.
    fn set_hardware_decoding(&self, on: bool) -> Result<(), PlayerError>;
    /// Stays for the files after this one. Subtitles with a style of their own keep it.
    fn set_subtitle_style(&self, style: SubtitleStyle) -> Result<(), PlayerError>;
}

/// White without a box unless said otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SubtitleStyle {
    pub yellow: bool,
    /// Dark, behind the text.
    pub boxed: bool,
}

/// Must hold recognised subtitles, see [`crate::subtitle_file`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubtitleFile {
    pub path: PathBuf,
    pub label: String,
    pub language: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Audio,
    Subtitle,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// Unique within its kind.
    pub id: i64,
    pub kind: TrackKind,
    /// The file's own text, which is untrusted.
    pub label: String,
    pub language: Option<String>,
    pub selected: bool,
    /// Where it came from, if it was added with [`Player::add_subtitle`].
    #[serde(skip)]
    pub file: Option<PathBuf>,
}

#[derive(Clone, PartialEq)]
pub struct LoadRequest {
    pub url: Url,
    /// Sent with this file's requests only.
    pub headers: Vec<(String, String)>,
    pub start_seconds: f64,
    /// Waits longer for data, because the people who share a torrent come and go.
    pub patient: bool,
}

impl LoadRequest {
    pub fn parse(address: &str) -> Result<LoadRequest, PlayerError> {
        let url = Url::parse(address.trim()).map_err(|_| PlayerError::UnsupportedAddress)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(PlayerError::UnsupportedAddress);
        }
        Ok(LoadRequest {
            url,
            headers: Vec::new(),
            start_seconds: 0.0,
            patient: false,
        })
    }
}

/// Addresses and headers can carry private keys, so only the host is printed.
impl fmt::Debug for LoadRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "LoadRequest({}, {} headers, from {} s)",
            self.url.host_str().unwrap_or(""),
            self.headers.len(),
            self.start_seconds
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlayerEvent {
    Opened {
        load_id: u64,
    },
    FirstFrame {
        load_id: u64,
    },
    Position {
        load_id: u64,
        seconds: f64,
    },
    Duration {
        load_id: u64,
        seconds: f64,
    },
    Paused {
        paused: bool,
    },
    Buffering {
        load_id: u64,
        buffering: bool,
    },
    /// It looks for the place that was asked for, and shows no new picture until it has it.
    Seeking {
        load_id: u64,
        seeking: bool,
    },
    /// How much of the pause for loading is over, from 0 to 100.
    BufferingPercent {
        load_id: u64,
        percent: u8,
    },
    /// The position up to which the file has been downloaded.
    Buffered {
        load_id: u64,
        until_seconds: f64,
    },
    Tracks {
        load_id: u64,
        tracks: Vec<Track>,
    },
    /// In the order of the file.
    Chapters {
        load_id: u64,
        chapters: Vec<Chapter>,
    },
    Volume {
        percent: u8,
    },
    Muted {
        muted: bool,
    },
    Speed {
        speed: f64,
    },
    Ended {
        load_id: u64,
    },
    Failed {
        load_id: u64,
        reason: FailReason,
    },
}

/// A part of the video, from here to the next one.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Chapter {
    /// Empty if the file gives it none.
    pub title: String,
    pub seconds: f64,
}

/// A SOCKS5 server that all torrent traffic goes through.
#[derive(Clone, PartialEq, Eq)]
pub struct Proxy {
    pub host: String,
    pub port: u16,
    /// Name and password.
    pub login: Option<(String, String)>,
}

impl fmt::Debug for Proxy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Proxy")
    }
}

/// How torrents reach others.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum TorrentRoute {
    #[default]
    Direct,
    Proxy(Proxy),
    /// Not at all, because the proxy that was set cannot be read.
    Blocked,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TorrentStatus {
    pub engine: EngineState,
    pub proxy: ProxyState,
}

/// Whether the app takes part in torrents.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum EngineState {
    #[default]
    Off,
    Starting,
    Running,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProxyState {
    #[default]
    Off,
    /// It is set, but nobody has asked it yet.
    Unknown,
    Checking,
    Works,
    Fails,
}

/// Which video of which torrent.
#[derive(Clone, PartialEq, Eq)]
pub struct TorrentRequest {
    pub info_hash: String,
    /// The number of the file. Without it, `filename` decides, or else the size.
    pub file_idx: Option<u32>,
    pub filename: Option<String>,
    pub trackers: Vec<String>,
}

/// Says what someone watches, so nothing of it is printed.
impl fmt::Debug for TorrentRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TorrentRequest")
    }
}

/// Speeds are in bytes per second.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentActivity {
    pub peers: u32,
    pub download_bps: u64,
    pub upload_bps: u64,
}

/// Provides torrents as addresses the player can open.
#[async_trait]
pub trait TorrentSource: Send + Sync {
    /// Can wait for ever for others who have it. Dropping the future gives up.
    async fn open(&self, request: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason>;

    /// How a torrent does that is being opened. `None` until its list of files arrived.
    fn progress(&self, info_hash: &str) -> Option<TorrentActivity>;
}

/// Dropping it stops the traffic.
pub trait OpenTorrent: Send + Sync {
    fn url(&self) -> Url;
    fn activity(&self) -> TorrentActivity;
    /// Whether it can still be read. Another way to the network ends it.
    fn is_alive(&self) -> bool;
}

/// Why a source did not play. Never holds an address, so it is safe to show and log.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FailReason {
    #[error("The server replied with error {0}.")]
    HttpStatus(u16),
    #[error("The server refused the connection.")]
    Refused,
    #[error("The server's name was not found.")]
    HostNotFound,
    #[error("The server did not respond in time.")]
    TimedOut,
    #[error("The link did not contain a video.")]
    NotVideo,
    #[error("This source is a short placeholder, not the title.")]
    Placeholder,
    #[error("This version is shorter, and ends before your place in it.")]
    TooShort,
    #[error("The connection was lost.")]
    ConnectionLost,
    #[error("No more of the video arrived.")]
    Stalled,
    #[error("The torrent could not be opened.")]
    TorrentUnavailable,
    #[error("There is not enough free disk space for this torrent.")]
    DiskFull,
    #[error("The torrent could not be saved to the disk.")]
    DiskFault,
    #[error("Torrents are turned off.")]
    TorrentsOff,
    /// Torrents then wait: they never go around it.
    #[error("The proxy for torrents could not be used.")]
    ProxyFailed,
    #[error("The proxy for torrents was changed.")]
    ProxyChanged,
    /// It names no tracker that can be reached over the web.
    #[error("Behind the proxy, this torrent has no way to find others.")]
    NoWayBehindProxy,
    #[error("This source could not be played.")]
    Unknown,
}

/// The interface receives the finished sentence.
impl Serialize for FailReason {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn printing_a_request_hides_private_parts() {
        let mut request = LoadRequest::parse("https://a.example/SECRET?k=SECRET").unwrap();
        request.headers = vec![("Authorization".into(), "SECRET".into())];
        assert_eq!(
            format!("{request:?}"),
            "LoadRequest(a.example, 1 headers, from 0 s)"
        );
    }

    #[test]
    fn events_carry_readable_reasons() {
        let event = PlayerEvent::Failed {
            load_id: 7,
            reason: FailReason::HttpStatus(403),
        };
        assert_eq!(
            serde_json::to_value(event).unwrap(),
            serde_json::json!({
                "type": "failed", "loadId": 7, "reason": "The server replied with error 403."
            })
        );
    }
}
