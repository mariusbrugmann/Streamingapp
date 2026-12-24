//! What crosses between the app and its interface.
//!
//! The TypeScript side is generated from this file by `cargo test -p media-app`.

use media_core::{
    database::DatabaseError,
    input::InputError,
    playback::{self, choose},
    ranking,
    registry::{self, RegistryError},
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};
use ts_rs::TS;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct AppError {
    pub code: ErrorCode,
    /// A finished sentence, safe to show.
    pub message: String,
    /// Whether trying the same thing again could help.
    pub retryable: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum ErrorCode {
    BadAddress,
    Unreachable,
    NotAManifest,
    BadJson,
    ManifestHasNoAddress,
    NeedsConfiguration,
    AlreadyInstalled,
    NotFound,
    InvalidValue,
    NothingToPlay,
    Storage,
    Internal,
}

impl AppError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> AppError {
        AppError {
            code,
            message: message.into(),
            retryable: matches!(code, ErrorCode::Unreachable | ErrorCode::Storage),
        }
    }
}

impl From<InputError> for AppError {
    fn from(error: InputError) -> AppError {
        let code = match error {
            InputError::BadJson(_) => ErrorCode::BadJson,
            InputError::ManifestHasNoAddress => ErrorCode::ManifestHasNoAddress,
            InputError::Empty
            | InputError::BadAddress
            | InputError::UnsupportedScheme
            | InputError::InsecurePublicAddress => ErrorCode::BadAddress,
        };
        AppError::new(code, error.to_string())
    }
}

impl From<RegistryError> for AppError {
    fn from(error: RegistryError) -> AppError {
        let code = match error {
            RegistryError::AlreadyInstalled(_) => ErrorCode::AlreadyInstalled,
            RegistryError::NeedsConfiguration => ErrorCode::NeedsConfiguration,
            RegistryError::NotFound => ErrorCode::NotFound,
            RegistryError::BadTimeout => ErrorCode::InvalidValue,
            RegistryError::Secret(_) => ErrorCode::Storage,
            // The database's own message can quote stored values.
            RegistryError::Database(_) => return storage(),
        };
        AppError::new(code, error.to_string())
    }
}

impl From<DatabaseError> for AppError {
    fn from(_: DatabaseError) -> AppError {
        storage()
    }
}

fn storage() -> AppError {
    let message = "The app's saved data could not be read or changed.";
    AppError::new(ErrorCode::Storage, message)
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export_to = "api.ts")]
pub enum Command {
    GetSnapshot,
    /// Shows what an addon offers without saving anything.
    InspectAddon {
        text: String,
    },
    InstallAddon {
        text: String,
    },
    /// An empty change confirms that the user has seen a changed addon.
    UpdateAddon {
        install_id: String,
        patch: AddonChange,
    },
    /// Puts these first, in this order.
    ReorderAddons {
        install_ids: Vec<String>,
    },
    PinMetaAddon {
        install_id: Option<String>,
    },
    OpenConfiguration {
        target: ConfigTarget,
    },
    RefreshAddon {
        install_id: String,
    },
    RemoveAddon {
        install_id: String,
    },
    /// The caller chooses the ID, so that it recognises every event about this request.
    /// Replaces the home request before it.
    GetHome {
        request_id: String,
    },
    GetCatalog {
        install_id: String,
        kind: String,
        id: String,
        genre: Option<String>,
        /// `nextSkip` of the page before, or 0.
        skip: u32,
    },
    /// Replaces the search before it. Empty text only stops that one.
    Search {
        request_id: String,
        text: String,
    },
    RetryRow {
        request_id: String,
        row_id: String,
    },
    GetMeta {
        kind: String,
        id: String,
    },
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export_to = "api.ts")]
pub enum ConfigTarget {
    Installed { install_id: String },
    Text { text: String },
}

/// Anything left out stays as it is.
#[derive(Debug, Clone, Default, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export_to = "api.ts", optional_fields)]
pub struct AddonChange {
    pub enabled: Option<bool>,
    pub tier: Option<Tier>,
    /// From 3000 to 5000.
    pub timeout_ms: Option<u32>,
    pub allow_probe: Option<bool>,
    pub share_playback: Option<bool>,
    pub share_library: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export_to = "api.ts")]
#[allow(clippy::large_enum_variant)] // Each is sent once, never stored in bulk.
pub enum Reply {
    Done,
    Snapshot {
        snapshot: AppSnapshot,
    },
    Inspection {
        inspection: Inspection,
    },
    Addon {
        addon: AddonItem,
    },
    Home {
        rows: Vec<CatalogRow>,
    },
    Catalog {
        /// Without titles that earlier pages held.
        items: Vec<MetaPreview>,
        has_more: bool,
        next_skip: u32,
    },
    Search {
        groups: Vec<CatalogRow>,
    },
    Meta {
        meta: Box<Meta>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export_to = "api.ts")]
#[allow(clippy::large_enum_variant)] // Each is sent once, never stored in bulk.
pub enum AppEvent {
    AddonsChanged {
        addons: Vec<AddonItem>,
        catalogs: Vec<CatalogInfo>,
    },
    PlayerChanged {
        player: PlayerSnapshot,
    },
    CatalogRowChanged {
        request_id: String,
        row: CatalogRow,
    },
    SearchGroupChanged {
        request_id: String,
        group: CatalogRow,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct AppSnapshot {
    pub addons: Vec<AddonItem>,
    pub catalogs: Vec<CatalogInfo>,
    pub player: PlayerSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum Tier {
    Primary,
    Backup,
}

impl From<registry::Tier> for Tier {
    fn from(tier: registry::Tier) -> Tier {
        match tier {
            registry::Tier::Primary => Tier::Primary,
            registry::Tier::Backup => Tier::Backup,
        }
    }
}

impl From<Tier> for registry::Tier {
    fn from(tier: Tier) -> registry::Tier {
        match tier {
            Tier::Primary => registry::Tier::Primary,
            Tier::Backup => registry::Tier::Backup,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum Warning {
    Adult,
    P2p,
    /// Its address is not encrypted.
    Insecure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum Health {
    Ok,
    Unreachable,
    NeedsConfiguration,
    /// A refresh found that it now offers something else.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Inspection {
    pub name: String,
    pub version: String,
    pub description: String,
    pub logo: Option<String>,
    /// Without private parts. Missing for pasted JSON.
    pub display_url: Option<String>,
    pub resources: Vec<String>,
    pub types: Vec<String>,
    pub warnings: Vec<Warning>,
    pub needs_configuration: bool,
    pub installed_as: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct AddonItem {
    pub install_id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub logo: Option<String>,
    /// Without private parts. Missing for pasted JSON.
    pub display_url: Option<String>,
    pub resources: Vec<String>,
    pub types: Vec<String>,
    pub enabled: bool,
    pub tier: Tier,
    pub order: i64,
    pub pinned_for_meta: bool,
    pub configurable: bool,
    pub warnings: Vec<Warning>,
    pub health: Health,
    pub timeout_ms: u32,
    pub allow_probe: bool,
    pub share_playback: bool,
    pub share_library: bool,
}

/// `"auto"`, `"lower"` or the number of lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, TS)]
#[ts(
    export_to = "api.ts",
    type = "\"auto\" | 2160 | 1440 | 1080 | 720 | \"lower\""
)]
pub struct Quality(pub ranking::Quality);

impl Serialize for Quality {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Quality {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Quality, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Written {
            Name(String),
            Lines(u16),
        }
        Ok(Quality(match Written::deserialize(deserializer)? {
            Written::Name(name) if name == "auto" => ranking::Quality::Auto,
            Written::Name(name) if name == "lower" => ranking::Quality::Lower,
            Written::Lines(lines @ (2160 | 1440 | 1080 | 720)) => ranking::Quality::Fixed(lines),
            _ => return Err(D::Error::custom("unknown quality")),
        }))
    }
}

impl From<ranking::Quality> for Quality {
    fn from(quality: ranking::Quality) -> Quality {
        Quality(quality)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum PlayerPhase {
    Idle,
    Choosing,
    Opening,
    /// Trying another source after one failed.
    Fallback,
    /// The source was lost and is being opened again.
    Reconnecting,
    /// Another source was asked for. The old one plays until the new one is ready.
    Switching,
    Playing,
    Paused,
    Buffering,
    Failed,
    Ended,
}

impl From<playback::PlaybackPhase> for PlayerPhase {
    fn from(phase: playback::PlaybackPhase) -> PlayerPhase {
        use playback::PlaybackPhase as From;
        match phase {
            From::Idle => PlayerPhase::Idle,
            From::Choosing => PlayerPhase::Choosing,
            From::Opening => PlayerPhase::Opening,
            From::Fallback => PlayerPhase::Fallback,
            From::Reconnecting => PlayerPhase::Reconnecting,
            From::Switching => PlayerPhase::Switching,
            From::Playing => PlayerPhase::Playing,
            From::Paused => PlayerPhase::Paused,
            From::Buffering => PlayerPhase::Buffering,
            From::Failed => PlayerPhase::Failed,
            From::Ended => PlayerPhase::Ended,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct PlayerSnapshot {
    pub session_id: Option<String>,
    /// A snapshot with a lower number is older.
    pub revision: u64,
    pub phase: PlayerPhase,
    /// Also set while `phase` shows something more pressing, such as a switch.
    pub paused: bool,
    pub stream_id: Option<String>,
    pub attempt: u32,
    pub max_attempts: u32,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    /// The position up to which the video has been downloaded.
    pub buffered_ms: u64,
    pub buffering_percent: Option<u8>,
    pub volume: u8,
    pub muted: bool,
    pub speed: f64,
    pub quality: Quality,
    pub qualities: Vec<QualityOption>,
    pub audio_tracks: Vec<Track>,
    pub subtitle_tracks: Vec<Track>,
    pub next: Option<NextEpisode>,
    /// Every source that failed for this title, in order.
    pub failures: Vec<StreamFailure>,
    /// What `tryNext` would play, after a source the user chose has failed.
    pub offered_stream_id: Option<String>,
    /// Why the last switch did not happen.
    pub notice: Option<String>,
    /// Set while the phase is `failed`.
    pub error: Option<AppError>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Track {
    pub id: i64,
    pub label: String,
    pub language: Option<String>,
    pub selected: bool,
    /// `"file"` for tracks inside the video.
    pub source: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct QualityOption {
    pub value: Quality,
    pub available: bool,
    /// Why it is not available.
    pub reason: Option<String>,
}

impl From<&choose::QualityOption> for QualityOption {
    fn from(option: &choose::QualityOption) -> QualityOption {
        QualityOption {
            value: option.value.into(),
            available: option.available,
            reason: option.reason.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct NextEpisode {
    pub video_id: String,
    pub label: String,
    /// Set while the countdown runs.
    pub starts_in_ms: Option<u64>,
}

impl From<&playback::NextEpisode> for NextEpisode {
    fn from(next: &playback::NextEpisode) -> NextEpisode {
        NextEpisode {
            video_id: next.video_id.clone(),
            label: crate::text::clean(&next.label, 300),
            starts_in_ms: next.starts_in_ms,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct StreamFailure {
    pub stream_id: String,
    pub message: String,
}

impl From<&playback::StreamFailure> for StreamFailure {
    fn from(failure: &playback::StreamFailure) -> StreamFailure {
        StreamFailure {
            stream_id: failure.stream_id.clone(),
            message: failure.message.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum LoadStatus {
    Loading,
    Ready,
    Empty,
    Error,
}

/// One catalog on the home page, or one catalog's search results.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct CatalogRow {
    pub row_id: String,
    pub install_id: String,
    pub addon_name: String,
    pub catalog_name: String,
    pub kind: String,
    pub catalog_id: String,
    pub status: LoadStatus,
    pub items: Vec<MetaPreview>,
    /// What went wrong.
    pub message: Option<String>,
}

/// A catalog that can be browsed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct CatalogInfo {
    pub install_id: String,
    pub addon_name: String,
    pub name: String,
    pub kind: String,
    pub id: String,
    pub genres: Vec<String>,
    /// Without a chosen genre, the first one is used.
    pub needs_genre: bool,
    pub can_skip: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum PosterShape {
    Poster,
    Square,
    Landscape,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct MetaPreview {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    pub poster_shape: PosterShape,
    pub release_info: Option<String>,
    pub imdb_rating: Option<String>,
    pub genres: Vec<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Meta {
    #[serde(flatten)]
    pub preview: MetaPreview,
    pub background: Option<String>,
    pub logo: Option<String>,
    pub runtime: Option<String>,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub country: Option<String>,
    pub language: Option<String>,
    pub awards: Option<String>,
    pub links: Vec<MetaLink>,
    pub trailers: Vec<Trailer>,
    pub videos: Vec<Video>,
    pub default_video_id: Option<String>,
    pub source_addon_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct MetaLink {
    pub name: String,
    pub category: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Trailer {
    pub youtube_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Video {
    pub id: String,
    pub title: String,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    /// As the addon wrote it, usually starting with `YYYY-MM-DD`.
    pub released: Option<String>,
    pub thumbnail: Option<String>,
    pub overview: Option<String>,
}
