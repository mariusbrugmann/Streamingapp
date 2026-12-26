//! What crosses between the app and its interface.
//!
//! The TypeScript side is generated from this file by `cargo test -p media-app`.

use std::collections::BTreeMap;

use media_core::{
    database::DatabaseError,
    history,
    input::InputError,
    language::code,
    playback::{self, choose},
    player,
    profile_file::ProfileFileError,
    ranking,
    registry::{self, RegistryError},
    router,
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
            RegistryError::NotFound | RegistryError::NoSuchProfile => ErrorCode::NotFound,
            RegistryError::BadTimeout
            | RegistryError::BadName
            | RegistryError::NameTaken
            | RegistryError::TooManyProfiles
            | RegistryError::LastProfile => ErrorCode::InvalidValue,
            RegistryError::Secret(_) => ErrorCode::Storage,
            // The database's own message can quote stored values.
            RegistryError::Database(_) => return storage(),
        };
        AppError::new(code, error.to_string())
    }
}

impl From<ProfileFileError> for AppError {
    fn from(error: ProfileFileError) -> AppError {
        AppError::new(ErrorCode::InvalidValue, error.to_string())
    }
}

impl From<DatabaseError> for AppError {
    fn from(error: DatabaseError) -> AppError {
        match error {
            DatabaseError::Newer => AppError::new(ErrorCode::Storage, error.to_string()),
            DatabaseError::Sqlite(_) => storage(),
        }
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
        target: AddonTarget,
    },
    InstallAddon {
        target: AddonTarget,
    },
    /// Asks an addon for one of the lists in [`AddonItem::lists`].
    GetAddonList {
        install_id: String,
        kind: String,
        id: String,
    },
    /// This and the next three switch to the profile that they make or name.
    CreateProfile {
        name: String,
    },
    DuplicateProfile {
        profile_id: String,
        name: String,
    },
    ImportProfile {
        text: String,
        name: String,
    },
    SwitchProfile {
        profile_id: String,
    },
    RenameProfile {
        profile_id: String,
        name: String,
    },
    /// Also deletes the links that no other profile uses.
    DeleteProfile {
        profile_id: String,
    },
    /// Saves a file in the Downloads folder. Links often hold private keys.
    ExportProfile {
        profile_id: String,
        with_links: bool,
    },
    /// Shows what a profile file holds without saving anything.
    InspectImport {
        text: String,
    },
    /// Stops the active profile from waiting for an addon.
    ForgetMissing {
        addon_id: String,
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
    /// Opens a page in the browser. Its address stays on this side.
    OpenLink {
        target: LinkTarget,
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
    /// Searches what the app has read of the addons' lists. Asks nobody.
    SearchLists {
        text: String,
    },
    /// Asks the addons that can search. Leaves out what `SearchLists` finds. Replaces the search
    /// before it. Empty text only stops that one.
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
    /// Whether a title is in the library, and what was watched of it.
    GetTitleState {
        meta_kind: String,
        meta_id: String,
    },
    SetInLibrary {
        meta_kind: String,
        meta_id: String,
        /// Used when no addon has details.
        name: String,
        in_library: bool,
    },
    /// Marks episodes, or a film by its own ID. Unmarking also forgets the position.
    SetWatched {
        meta_kind: String,
        meta_id: String,
        /// Used when no addon has details.
        name: String,
        video_ids: Vec<String>,
        watched: bool,
    },
    /// Until the title is watched again.
    RemoveFromContinue {
        meta_kind: String,
        meta_id: String,
    },
    /// Applies at once, but never stops what plays.
    SetFilters {
        filters: Filters,
    },
    /// Applies at once. Turning torrents off also stops one that plays.
    UpdateSettings {
        settings: Settings,
    },
    /// Saved, so it is asked only once. What waited for it starts or is given up.
    AnswerTorrentNotice {
        accept: bool,
    },
    /// Closes the notice without an answer. A video that plays goes on; a start is cancelled.
    DismissTorrentNotice,
    /// Stops playback, then forgets positions and watched marks. The library stays.
    ClearHistory,
    /// Sends all torrent traffic through this SOCKS5 server from now on, and asks it at once.
    SetTorrentProxy {
        host: String,
        port: u16,
        user: Option<String>,
        /// `null` keeps the saved one.
        password: Option<String>,
    },
    RemoveTorrentProxy,
    /// Asks the proxy again. [`AppEvent::TorrentStateChanged`] tells what comes of it.
    TestTorrentProxy,
    /// Forgets how long sources took to start.
    ClearTimings,
    /// The latest, newest first.
    GetRecentStarts,
    /// Stops playback and leaves the app as it was at its first start. Files that were
    /// exported stay.
    DeleteAllData,
    /// Saves what happened lately in the Downloads folder.
    ExportLog,
    /// The user has seen the link that arrived from the browser.
    DismissLink,
    /// Asks for a newer version of the app. The answer is in the state when this is done.
    CheckForUpdate,
    /// Downloads and verifies the version that is available. Nothing is installed.
    DownloadUpdate,
    /// Stops playback, saves the place and closes the app, which then installs what is ready and
    /// starts again.
    InstallUpdate,
    /// The user does not want it now.
    DismissUpdate,
    /// The licences of everything the app contains.
    GetNotices,
    /// Starts collecting sources.
    OpenStreamSession {
        meta_kind: String,
        meta_id: String,
        /// Left out, the addon's suggestion or the first released episode is used.
        video_id: Option<String>,
        /// Shown when no addon has details.
        name: String,
    },
    /// Asks the addons that were skipped because enough was found.
    LoadRemaining {
        session_id: String,
    },
    RetryAddon {
        session_id: String,
        install_id: String,
    },
    /// Says that the title's page was left. A title that is playing goes on.
    CloseStreamSession {
        session_id: String,
    },
    PlayBest {
        session_id: String,
        /// Left out, the best quality for this screen is used.
        quality: Option<Quality>,
        /// Otherwise a video that was partly watched goes on where it was left.
        #[serde(default)]
        from_start: bool,
    },
    /// Changes the source when this title is already playing.
    PlayStream {
        session_id: String,
        stream_id: String,
    },
    /// Tests a source now. The session tells what comes of it.
    TestSource {
        session_id: String,
        stream_id: String,
    },
    /// Accepts the offered source.
    TryNext,
    /// Also cancels a start.
    Stop,
    PlayNext,
    PlayPrevious,
    CancelNext,
    SetPaused {
        paused: bool,
    },
    Seek {
        position_ms: u64,
    },
    SetQuality {
        quality: Quality,
    },
    SetVolume {
        /// From 0 to 100.
        percent: u8,
    },
    SetMuted {
        muted: bool,
    },
    SetSpeed {
        /// From 0.25 to 4.
        speed: f64,
    },
    SelectAudio {
        track_id: String,
    },
    SelectSubtitle {
        /// `null` turns subtitles off.
        track_id: Option<String>,
    },
    /// Shows the user's own file.
    AddSubtitleFile {
        name: String,
        /// The file itself, in base64.
        content: String,
    },
    SetSubtitleDelay {
        /// Up to a minute either way. Subtitles come later when it is above zero.
        delay_ms: i32,
    },
    SetSubtitleSize {
        /// From 50 to 300.
        percent: u16,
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
    Listed { list_id: String, index: u32 },
}

/// An addon that is not installed yet.
#[derive(Debug, Clone, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export_to = "api.ts")]
pub enum AddonTarget {
    /// What the user pasted.
    Text { text: String },
    /// Its place in the answer to `getAddonList`.
    Listed { list_id: String, index: u32 },
}

#[derive(Debug, Clone, Deserialize, TS)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export_to = "api.ts")]
pub enum LinkTarget {
    /// A source of kind `external`.
    Stream {
        session_id: String,
        stream_id: String,
    },
    /// One of the links in a title's details.
    Details {
        meta_kind: String,
        meta_id: String,
        index: usize,
    },
    Youtube {
        id: String,
    },
    /// Where this app is made.
    SourceCode,
    /// The newest version of the app on GitHub.
    ReleasePage,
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
    SearchLists {
        result: ListResults,
    },
    Meta {
        meta: Box<Meta>,
    },
    Session {
        session: StreamSessionView,
    },
    TitleState {
        state: TitleState,
    },
    AddonList {
        /// Only the last few lists are known, and only until the app closes.
        list_id: String,
        items: Vec<ListedItem>,
    },
    Notices {
        items: Vec<Notice>,
    },
    /// The name of the file in the Downloads folder.
    SavedFile {
        name: String,
    },
    ImportPreview {
        name: String,
        addons: Vec<ImportedAddon>,
    },
    RecentStarts {
        starts: Vec<RecentStart>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct RecentStart {
    pub addon_name: String,
    pub host: String,
    /// Milliseconds since 1970.
    pub at_ms: i64,
    /// From **Play** until the first picture, if there was one.
    pub first_frame_ms: Option<u32>,
    pub attempts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct ImportedAddon {
    pub name: String,
    /// Otherwise it must be added again with its own link.
    pub included: bool,
}

/// One addon setup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct ProfileItem {
    pub id: String,
    pub name: String,
    pub addon_count: u32,
    pub active: bool,
    /// Names of the addons that no other profile uses. Their links go when it is deleted.
    pub only_here: Vec<String>,
    /// Addons whose links did not come with the profile.
    pub missing: Vec<MissingItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct MissingItem {
    pub addon_id: String,
    pub name: String,
}

impl From<registry::Profile> for ProfileItem {
    fn from(profile: registry::Profile) -> ProfileItem {
        let clean = |name: &str| crate::text::clean(name, 200);
        ProfileItem {
            id: profile.id.to_string(),
            name: clean(&profile.name),
            addon_count: profile.addon_count,
            active: profile.active,
            only_here: profile.only_here.iter().map(|name| clean(name)).collect(),
            missing: profile
                .missing
                .iter()
                .map(|addon| MissingItem {
                    name: clean(&addon.name),
                    addon_id: addon.addon_id.clone(),
                })
                .collect(),
        }
    }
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
    /// A link to an addon was opened in the browser.
    LinkReceived {
        text: String,
    },
    /// All data was deleted. Everything known before is outdated.
    Reset {
        snapshot: AppSnapshot,
    },
    ProfilesChanged {
        profiles: Vec<ProfileItem>,
    },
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
    StreamSessionChanged {
        session: StreamSessionView,
    },
    SearchGroupChanged {
        request_id: String,
        group: CatalogRow,
    },
    /// `SearchLists` can find something else now.
    ListsChanged,
    /// Not sent for every saved position, only when a video is left or something is marked.
    LibraryChanged {
        library: Vec<LibraryItem>,
        continue_watching: Vec<WatchItem>,
    },
    TitleStateChanged {
        state: TitleState,
    },
    FiltersChanged {
        filters: Filters,
    },
    SettingsChanged {
        settings: Settings,
    },
    UpdateChanged {
        state: UpdateState,
    },
    TorrentStateChanged {
        state: TorrentState,
    },
}

/// How the app takes part in torrents now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct TorrentState {
    pub engine: TorrentEngineState,
    pub proxy: TorrentProxyState,
    /// `null` without a proxy, and when the saved one cannot be read. Torrents then wait.
    pub proxy_host: Option<String>,
    pub proxy_port: Option<u16>,
    pub proxy_user: Option<String>,
    pub has_password: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum TorrentEngineState {
    Off,
    Starting,
    Running,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum TorrentProxyState {
    Off,
    /// Set, but not asked since the app started.
    NotTested,
    Checking,
    Works,
    /// Torrents wait. They never go around it.
    Fails,
}

/// What is known about new versions of the app.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct UpdateState {
    pub status: UpdateStatus,
    pub current_version: String,
    /// Known once the app got an answer.
    pub latest_version: Option<String>,
    /// `null` while the size is unknown.
    pub download_percent: Option<u8>,
    /// Milliseconds since 1970. Failed attempts do not count.
    pub last_checked_ms: Option<i64>,
    /// What is new, as plain text.
    pub notes: Option<String>,
    /// What went wrong, and what to do about it.
    pub message: Option<String>,
    /// Only Settings should show this: the user put it off, or it is a check that failed.
    pub hidden: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available,
    Downloading,
    /// Downloaded and verified. Waits for `InstallUpdate`.
    Ready,
    /// The app is about to close.
    Installing,
    Error,
    /// This copy has no key to verify updates with, so it never asks.
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct AppSnapshot {
    pub addons: Vec<AddonItem>,
    pub catalogs: Vec<CatalogInfo>,
    pub player: PlayerSnapshot,
    pub library: Vec<LibraryItem>,
    /// Newest first.
    pub continue_watching: Vec<WatchItem>,
    pub filters: Filters,
    pub settings: Settings,
    /// By name.
    pub profiles: Vec<ProfileItem>,
    pub about: About,
    /// A link to an addon that was opened in the browser, until it is dismissed.
    pub received_link: Option<String>,
    pub update: UpdateState,
    pub torrents: TorrentState,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct About {
    pub version: String,
    pub player_version: String,
    pub torrent_engine_version: String,
}

/// One part of the app that others made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Notice {
    pub name: String,
    pub version: String,
    pub licence: String,
    pub address: String,
    /// All that has to be passed on with it.
    pub text: String,
}

/// What the user set for the whole app, whatever the profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export_to = "api.ts")]
pub struct Settings {
    pub playback: PlaybackSettings,
    pub languages: LanguageSettings,
    pub subtitle_style: SubtitleStyle,
    pub torrents: TorrentSettings,
    /// Whether `stremio://` links in the browser open this app.
    pub open_stremio_links: bool,
    /// Whether the app asks for new versions of itself once a day.
    pub look_for_updates: bool,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            playback: PlaybackSettings::default(),
            languages: LanguageSettings::default(),
            subtitle_style: SubtitleStyle::default(),
            torrents: TorrentSettings::default(),
            open_stremio_links: false,
            look_for_updates: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export_to = "api.ts")]
pub struct PlaybackSettings {
    /// For titles in which the user chooses no other.
    pub quality: Quality,
    /// Whether the next episode starts by itself.
    pub autoplay_next: bool,
    /// Whether it does so during the credits. Otherwise only at the very end.
    pub next_during_credits: bool,
    /// Whether the best sources of an open title are tested before Play is pressed.
    pub test_links: bool,
    /// Whether the graphics card may decode video.
    pub hardware_decoding: bool,
}

impl Default for PlaybackSettings {
    fn default() -> PlaybackSettings {
        PlaybackSettings {
            quality: Quality(ranking::Quality::Auto),
            autoplay_next: true,
            next_during_credits: true,
            test_links: true,
            hardware_decoding: true,
        }
    }
}

/// Codes such as `"eng"`, the best first, at most 10. An empty list has no wishes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export_to = "api.ts")]
pub struct LanguageSettings {
    pub audio: Vec<String>,
    pub show_subtitles: bool,
    pub subtitles: Vec<String>,
}

impl Default for LanguageSettings {
    fn default() -> LanguageSettings {
        LanguageSettings {
            audio: Vec::new(),
            show_subtitles: true,
            subtitles: Vec::new(),
        }
    }
}

/// For subtitles without a style of their own. White without a box unless set otherwise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export_to = "api.ts")]
pub struct SubtitleStyle {
    pub yellow: bool,
    /// Dark, behind the text.
    pub boxed: bool,
}

impl From<SubtitleStyle> for player::SubtitleStyle {
    fn from(SubtitleStyle { yellow, boxed }: SubtitleStyle) -> player::SubtitleStyle {
        player::SubtitleStyle { yellow, boxed }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct TorrentSettings {
    pub use_torrents: TorrentUse,
    /// In kB per second, from 64 to 100000. `null` sets no limit.
    pub upload_limit_kb: Option<u32>,
    /// How much a torrent that plays may take, from 1 to 500. It is deleted afterwards.
    pub disk_limit_gb: u32,
}

impl Default for TorrentSettings {
    fn default() -> TorrentSettings {
        TorrentSettings {
            use_torrents: TorrentUse::Ask,
            upload_limit_kb: Some(1000),
            disk_limit_gb: 10,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum TorrentUse {
    /// The user has not answered yet, and is asked before the first one.
    Ask,
    On,
    Off,
}

/// Which sources are hidden. Anything left out sets no limit.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase", default)]
#[ts(export_to = "api.ts")]
pub struct Filters {
    /// In lines, such as 1080.
    pub min_resolution: Option<u16>,
    pub max_resolution: Option<u16>,
    pub max_size_bytes: Option<u64>,
    pub min_mbps: Option<f64>,
    pub max_mbps: Option<f64>,
    /// Codes such as `"eng"`. Sources in these come first; others are not hidden.
    pub languages: Vec<String>,
    pub hdr: HdrRule,
    /// Such as `"AV1"`.
    pub blocked_codecs: Vec<String>,
    pub blocked_releases: Vec<ReleaseType>,
    pub blocked_words: Vec<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum HdrRule {
    #[default]
    Any,
    Only,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum ReleaseType {
    Cam,
    Telesync,
    Telecine,
    Screener,
    WebRip,
    WebDl,
    BluRay,
    Remux,
}

/// Both sides use the same names, which a test checks.
macro_rules! same_names {
    ($name:ident, $core:path, $($variant:ident),+) => {
        impl From<$core> for $name {
            fn from(value: $core) -> $name {
                use $core as Core;
                match value { $(Core::$variant => $name::$variant),+ }
            }
        }
        impl From<$name> for $core {
            fn from(value: $name) -> $core {
                use $core as Core;
                match value { $($name::$variant => Core::$variant),+ }
            }
        }
    };
}
same_names!(HdrRule, ranking::HdrRule, Any, Only, Never);
same_names!(TorrentUse, playback::TorrentUse, Ask, On, Off);
same_names!(
    ReleaseType,
    media_core::stream_text::ReleaseType,
    Cam,
    Telesync,
    Telecine,
    Screener,
    WebRip,
    WebDl,
    BluRay,
    Remux
);

impl From<ranking::Filters> for Filters {
    fn from(f: ranking::Filters) -> Filters {
        Filters {
            min_resolution: f.min_resolution,
            max_resolution: f.max_resolution,
            max_size_bytes: f.max_size_bytes,
            min_mbps: f.min_mbps,
            max_mbps: f.max_mbps,
            languages: f.languages,
            hdr: f.hdr.into(),
            blocked_codecs: f.blocked_codecs,
            blocked_releases: f.blocked_releases.into_iter().map(Into::into).collect(),
            blocked_words: f.blocked_words,
        }
    }
}

impl Filters {
    /// Tidies lists, and refuses limits that nothing or everything could meet.
    pub fn check(self) -> Result<ranking::Filters, AppError> {
        let invalid = |message: &str| Err(AppError::new(ErrorCode::InvalidValue, message));
        let rates = [self.min_mbps, self.max_mbps];
        if rates.iter().flatten().any(|n| !n.is_finite() || *n <= 0.0)
            || self.max_size_bytes == Some(0)
        {
            return invalid("Limits must be above zero.");
        }
        let above = |low: Option<f64>, high: Option<f64>| low.zip(high).is_some_and(|(l, h)| l > h);
        let lines = [self.min_resolution, self.max_resolution].map(|n| n.map(f64::from));
        if above(lines[0], lines[1]) || above(self.min_mbps, self.max_mbps) {
            return invalid("The lowest value allowed is above the highest.");
        }
        let languages: Vec<String> = self.languages.iter().filter_map(|l| code(l)).collect();
        Ok(ranking::Filters {
            min_resolution: self.min_resolution,
            max_resolution: self.max_resolution,
            max_size_bytes: self.max_size_bytes,
            min_mbps: self.min_mbps,
            max_mbps: self.max_mbps,
            languages: tidy(&languages),
            hdr: self.hdr.into(),
            blocked_codecs: tidy(&self.blocked_codecs),
            blocked_releases: self.blocked_releases.into_iter().map(Into::into).collect(),
            blocked_words: tidy(&self.blocked_words),
            // Decided by the settings.
            allow_torrents: false,
        })
    }
}

/// Short, not empty, each only once, and not too many.
fn tidy(words: &[String]) -> Vec<String> {
    let mut tidied: Vec<String> = Vec::new();
    for word in words {
        let word: String = word.trim().chars().take(50).collect();
        let known = |old: &String| old.to_lowercase() == word.to_lowercase();
        if !word.is_empty() && tidied.len() < 100 && !tidied.iter().any(known) {
            tidied.push(word);
        }
    }
    tidied
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct WatchState {
    /// Zero when there is nothing to resume.
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub watched: bool,
    /// Milliseconds since 1970.
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct TitleState {
    pub meta_kind: String,
    pub meta_id: String,
    pub in_library: bool,
    /// By video ID. Videos that were never watched are missing.
    pub videos: BTreeMap<String, WatchState>,
}

/// A video to go on with.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct WatchItem {
    pub meta: MetaPreview,
    pub video_id: String,
    /// The episode, for example `S2 E4 · Title`.
    pub label: Option<String>,
    /// Missing for an episode that was not started yet.
    pub watch: Option<WatchState>,
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct LibraryItem {
    pub meta: MetaPreview,
    /// Milliseconds since 1970.
    pub added_at: i64,
    pub watched_at: Option<i64>,
    pub progress: Progress,
    /// The episode or film to play next, if one is left.
    pub next_video_id: Option<String>,
    pub next_label: Option<String>,
    /// How far the next one was watched.
    pub watch: Option<WatchState>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum Progress {
    New,
    InProgress,
    /// Every released episode, apart from specials.
    Watched,
}

impl From<media_core::watching::Progress> for Progress {
    fn from(progress: media_core::watching::Progress) -> Progress {
        match progress {
            media_core::watching::Progress::New => Progress::New,
            media_core::watching::Progress::InProgress => Progress::InProgress,
            media_core::watching::Progress::Watched => Progress::Watched,
        }
    }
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
    /// Lists of other addons that it supplies.
    pub lists: Vec<AddonListInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct AddonListInfo {
    pub kind: String,
    pub id: String,
    pub name: String,
}

/// An addon as another addon describes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct ListedItem {
    pub name: String,
    pub version: String,
    pub description: String,
    pub display_url: String,
    pub resources: Vec<String>,
    pub types: Vec<String>,
    pub warnings: Vec<Warning>,
    /// Its place in the user's addons, when it is one of them.
    pub installed_as: Option<String>,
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
    /// Later when above zero.
    pub subtitle_delay_ms: i32,
    /// In percent.
    pub subtitle_size: u16,
    pub quality: Quality,
    pub qualities: Vec<QualityOption>,
    pub audio_tracks: Vec<Track>,
    pub subtitle_tracks: Vec<Track>,
    pub title: Option<PlayingTitle>,
    pub next: Option<NextEpisode>,
    pub previous: Option<NextEpisode>,
    pub timing: Option<StartTiming>,
    /// Every source that failed for this title, in order.
    pub failures: Vec<StreamFailure>,
    /// What `tryNext` would play, after a source the user chose has failed.
    pub offered_stream_id: Option<String>,
    /// Whether the user picked the source, not the app.
    pub chosen_by_user: bool,
    /// Why the last switch did not happen.
    pub notice: Option<String>,
    /// While a torrent opens or plays. Zeros until someone who has it was found.
    pub torrent: Option<TorrentActivity>,
    /// Set while the user must say whether torrents may be used.
    pub torrent_notice: Option<TorrentNotice>,
    /// Set while the phase is `failed`.
    pub error: Option<AppError>,
}

/// Speeds are in bytes per second.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct TorrentActivity {
    pub peers: u32,
    pub download_bps: u64,
    pub upload_bps: u64,
}

impl From<player::TorrentActivity> for TorrentActivity {
    fn from(activity: player::TorrentActivity) -> TorrentActivity {
        TorrentActivity {
            peers: activity.peers,
            download_bps: activity.download_bps,
            upload_bps: activity.upload_bps,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct TorrentNotice {
    /// What the user picked. `null` when Play found nothing but torrents.
    pub stream_id: Option<String>,
}

impl From<&playback::TorrentNotice> for TorrentNotice {
    fn from(notice: &playback::TorrentNotice) -> TorrentNotice {
        TorrentNotice {
            stream_id: notice.stream_id.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct Track {
    pub id: String,
    /// Can be empty. Then the language says enough.
    pub label: String,
    pub language: Option<String>,
    pub selected: bool,
    /// `"file"` for tracks inside the video, `"yours"` for the user's own files, or else the
    /// name of an addon.
    pub source: String,
    pub state: TrackState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum TrackState {
    Ready,
    Loading,
    /// It could not be fetched. Picking it again is a new try.
    Failed,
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
    /// Whether the credits run, so that it is worth offering over the picture.
    pub offered: bool,
    /// Set while the countdown runs.
    pub starts_in_ms: Option<u64>,
}

impl From<&playback::NextEpisode> for NextEpisode {
    fn from(next: &playback::NextEpisode) -> NextEpisode {
        NextEpisode {
            video_id: next.video_id.clone(),
            label: crate::text::clean(&next.label, 300),
            offered: next.offered,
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

impl From<media_core::model::PosterShape> for PosterShape {
    fn from(shape: media_core::model::PosterShape) -> PosterShape {
        match shape {
            media_core::model::PosterShape::Poster => PosterShape::Poster,
            media_core::model::PosterShape::Square => PosterShape::Square,
            media_core::model::PosterShape::Landscape => PosterShape::Landscape,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct MetaPreview {
    pub id: String,
    pub kind: String,
    pub name: String,
    pub poster: Option<String>,
    /// In case the first one does not load.
    pub other_poster: Option<String>,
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
    /// No addon has details about this title. This is what a list says about it.
    pub from_list: bool,
    /// With `from_list`: an addon that may have details could not be asked now.
    pub incomplete: bool,
}

/// What the lists of the enabled addons have for a search, best first.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct ListResults {
    pub state: ListsState,
    pub items: Vec<MetaPreview>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum ListsState {
    /// No addon has a list or can search.
    Empty,
    /// Some lists were never read to the end, so more may be found.
    Reading,
    Ready,
}

/// Without its address, which can contain the full address of an addon.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct MetaLink {
    pub name: String,
    pub category: String,
    /// The site it opens. Without one it cannot be opened.
    pub destination: Option<String>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct PlayingTitle {
    pub meta_id: String,
    pub meta_kind: String,
    pub video_id: String,
    pub name: String,
    /// The episode, for example `S2 E4 · Title`.
    pub label: Option<String>,
    pub artwork: Option<String>,
}

/// Milliseconds since Play was pressed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct StartTiming {
    pub chosen_ms: u32,
    pub load_sent_ms: u32,
    pub opened_ms: Option<u32>,
    pub first_frame_ms: Option<u32>,
    pub attempts: u32,
}

impl From<&history::StartTiming> for StartTiming {
    fn from(timing: &history::StartTiming) -> StartTiming {
        StartTiming {
            chosen_ms: timing.chosen_ms,
            load_sent_ms: timing.load_sent_ms,
            opened_ms: timing.opened_ms,
            first_frame_ms: timing.first_frame_ms,
            attempts: timing.attempts,
        }
    }
}

/// The sources for one video.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts", rename = "StreamSession")]
pub struct StreamSessionView {
    pub session_id: String,
    /// A view with a lower number is older.
    pub revision: u64,
    pub video_id: String,
    pub phase: StreamPhase,
    pub addons: Vec<AddonProgress>,
    /// Best first, with hidden sources at the end.
    pub streams: Vec<StreamItem>,
    pub hidden_count: u32,
    /// What Play would start.
    pub picked_stream_id: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum StreamPhase {
    Fetching,
    /// Good sources are ready; some addons are still working or were skipped.
    Enough,
    Complete,
}

impl From<router::Phase> for StreamPhase {
    fn from(phase: router::Phase) -> StreamPhase {
        match phase {
            router::Phase::Fetching => StreamPhase::Fetching,
            router::Phase::Enough => StreamPhase::Enough,
            router::Phase::Complete => StreamPhase::Complete,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct AddonProgress {
    pub install_id: String,
    pub name: String,
    pub status: AddonStatus,
    pub count: u32,
    pub elapsed_ms: Option<u64>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum AddonStatus {
    Waiting,
    Done,
    Empty,
    Timeout,
    Error,
    /// Not needed, because faster addons already found enough.
    Skipped,
    /// The addon does not cover this title.
    Unsupported,
}

impl From<router::AddonStatus> for AddonStatus {
    fn from(status: router::AddonStatus) -> AddonStatus {
        match status {
            router::AddonStatus::Waiting => AddonStatus::Waiting,
            router::AddonStatus::Done => AddonStatus::Done,
            router::AddonStatus::Empty => AddonStatus::Empty,
            router::AddonStatus::Timeout => AddonStatus::Timeout,
            router::AddonStatus::Error => AddonStatus::Error,
            router::AddonStatus::Skipped => AddonStatus::Skipped,
            router::AddonStatus::Unsupported => AddonStatus::Unsupported,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum StreamKind {
    Direct,
    Torrent,
    Youtube,
    External,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub enum SourceStatus {
    NotTested,
    Testing,
    /// Expected to start within 2.5 s.
    Fast,
    Slow,
    /// Nothing came in time. It may still play.
    NoAnswer,
    Dead,
}

/// One source. Links in addon text are replaced, because they can be private.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export_to = "api.ts")]
pub struct StreamItem {
    pub stream_id: String,
    /// Every addon that offered this source.
    pub addon_names: Vec<String>,
    pub kind: StreamKind,
    pub name: Option<String>,
    pub description: Option<String>,
    pub filename: Option<String>,
    /// The number of lines, for example 1080.
    pub resolution: Option<u16>,
    pub hdr: Option<String>,
    pub video_codec: Option<String>,
    pub audio: Option<String>,
    /// ISO 639-2 codes.
    pub languages: Vec<String>,
    pub size_bytes: Option<u64>,
    pub bitrate_mbps: Option<f64>,
    pub seeders: Option<u32>,
    /// Whether the addon says a debrid service already has it.
    pub labelled_cached: Option<bool>,
    pub status: SourceStatus,
    /// How many people a test of the torrent found.
    pub peers: Option<u32>,
    /// How long a test of the torrent took until the video began to arrive.
    pub first_piece_ms: Option<u32>,
    /// Why it stands where it stands.
    pub reasons: Vec<String>,
    /// The filter that hides it.
    pub hidden_by: Option<String>,
    /// Set when nothing can be done with it.
    pub unsupported_reason: Option<String>,
    /// Set for kind `youtube`, which plays on YouTube's own page.
    pub youtube_id: Option<String>,
    /// Set for kind `external`: the site it opens in the browser.
    pub destination: Option<String>,
}
