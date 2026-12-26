//! Starts the best source and keeps it playing.
//!
//! One task owns all playback state, so commands, player events, link tests and time
//! limits can never act on different versions of it.

pub mod choose;
pub mod credits;
mod worker;

use std::{sync::Arc, time::Duration};

use choose::QualityOption;
use serde::{Deserialize, Serialize};
use tokio::sync::{mpsc, watch};

use crate::{
    history::{StartHistory, StartTiming},
    model::Video,
    player::{
        FailReason, Player, PlayerEvent, SubtitleFile, SubtitleStyle, TorrentActivity,
        TorrentSource, Track, TrackKind,
    },
    prepare::Preparer,
    ranking::{Filters, Quality, RankContext},
    router::StreamSession,
};

/// A title whose sources are being collected.
pub struct OpenTitle {
    pub session: Arc<StreamSession>,
    pub preparer: Preparer,
    pub runtime: Option<Duration>,
    pub context: RankContext,
    /// Where to start when it follows another episode, in seconds.
    pub resume_at: f64,
}

/// Lets the engine collect sources for the next episode, which only the app can do.
pub trait TitleOpener: Send + Sync {
    /// The preparer must be a [`Preparer::new`]; the engine begins its tests when the
    /// current episode is nearly over.
    fn open(&self, video_id: &str, context: RankContext) -> OpenTitle;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NextEpisode {
    pub video_id: String,
    pub label: String,
    /// Whether the credits run, so that it is worth offering over the picture.
    pub offered: bool,
    /// Set while the countdown runs.
    pub starts_in_ms: Option<u64>,
}

/// When the next episode starts by itself, the least first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Autoplay {
    Never,
    AtTheEnd,
    DuringCredits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum PlaybackPhase {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamFailure {
    pub stream_id: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PlaybackSnapshot {
    pub session_id: Option<String>,
    pub revision: u64,
    pub phase: PlaybackPhase,
    /// Also set while `phase` shows something more pressing, such as a switch.
    pub paused: bool,
    pub stream_id: Option<String>,
    pub attempt: u32,
    pub max_attempts: u32,
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    /// The position up to which the video has been downloaded.
    pub buffered_ms: u64,
    /// Only while the phase is `Buffering`.
    pub buffering_percent: Option<u8>,
    pub volume: u8,
    pub muted: bool,
    pub speed: f64,
    /// In seconds.
    pub subtitle_delay: f64,
    pub subtitle_scale: f64,
    pub tracks: Vec<Track>,
    /// What the user picked in this title or an episode before it, instead of what
    /// [`Engine::prefer`] says.
    #[serde(skip)]
    pub chosen_subtitles: Option<TrackPreference>,
    /// Every source that failed for this title, in order.
    pub failures: Vec<StreamFailure>,
    /// What [`Engine::try_next`] would play.
    pub offered_stream_id: Option<String>,
    /// Whether the user picked the source, not the app.
    pub chosen_by_user: bool,
    pub timing: Option<StartTiming>,
    pub quality: Quality,
    pub qualities: Vec<QualityOption>,
    /// Why the last switch did not happen.
    pub notice: Option<String>,
    pub next: Option<NextEpisode>,
    /// While a torrent opens or plays. Zeros until others were found.
    pub torrent: Option<TorrentActivity>,
    /// Set while the user must say whether torrents may be used.
    pub torrent_notice: Option<TorrentNotice>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TorrentNotice {
    /// What the user picked. `None` when there is nothing but torrents to choose from.
    pub stream_id: Option<String>,
}

/// What the user said about torrents.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TorrentUse {
    /// Nothing yet, so ask before the first one.
    Ask,
    On,
    #[default]
    Off,
}

/// What to select in a file, by language, because track numbers differ between files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrackPreference {
    Off,
    /// The first one the file has. Without any, the file's own choice stays.
    Languages(Vec<String>),
}

impl TrackPreference {
    pub fn language(language: String) -> TrackPreference {
        TrackPreference::Languages(vec![language])
    }
}

struct Series {
    videos: Vec<Video>,
    opener: Arc<dyn TitleOpener>,
    today: String,
}

#[derive(Clone, Default)]
struct ChosenTracks {
    audio: Option<TrackPreference>,
    subtitle: Option<TrackPreference>,
}

enum Command {
    Play {
        title: Box<OpenTitle>,
        /// Set when the user picked this source.
        stream_id: Option<String>,
        start_seconds: f64,
        /// Speed and chosen languages carry over.
        same_series: bool,
    },
    TryNext,
    Stop,
    SetPaused(bool),
    SeekTo(f64),
    SetVolume(u8),
    SetMuted(bool),
    SetSpeed(f64),
    SelectTrack(TrackKind, Option<i64>),
    /// And whether the user picked it.
    SelectSubtitleFile(SubtitleFile, bool),
    SetSubtitleDelay(f64),
    SetSubtitleScale(f64),
    Prefer(ChosenTracks),
    SetAutoplay(Autoplay),
    SetHardwareDecoding(bool),
    SetSubtitleStyle(SubtitleStyle),
    SetQuality(Quality),
    SetFilters(Filters),
    SwitchStream(String),
    SetSeries(Series),
    PlayNext,
    CancelNext,
    SetTorrentUse(TorrentUse),
    EndTorrent(FailReason),
    DismissTorrentNotice,
}

/// Dropping it stops the player.
pub struct Engine {
    commands: mpsc::UnboundedSender<Command>,
    updates: watch::Receiver<PlaybackSnapshot>,
}

impl Engine {
    /// `events` must deliver everything `player` reports. Without `torrents`, torrent
    /// sources are never started. Must be called inside a Tokio runtime.
    pub fn new(
        player: Arc<dyn Player>,
        events: mpsc::UnboundedReceiver<PlayerEvent>,
        torrents: Option<Arc<dyn TorrentSource>>,
        history: StartHistory,
    ) -> Engine {
        let (commands, commands_out) = mpsc::unbounded_channel();
        let updates = worker::spawn(player, events, torrents, history, commands_out);
        Engine { commands, updates }
    }

    pub fn updates(&self) -> watch::Receiver<PlaybackSnapshot> {
        self.updates.clone()
    }

    /// Starts the best source, moving to the next one when it fails.
    pub fn play_best(&self, title: OpenTitle, start_seconds: f64) {
        self.play(title, None, start_seconds);
    }

    /// Like [`Engine::play_best`], for another episode of the series that is playing: speed
    /// and chosen languages stay.
    pub fn play_episode(&self, title: OpenTitle) {
        self.send(Command::Play {
            stream_id: None,
            start_seconds: title.resume_at,
            title: Box::new(title),
            same_series: true,
        });
    }

    /// Starts this source only. If it fails, another is offered rather than started.
    pub fn play_stream(&self, title: OpenTitle, stream_id: &str, start_seconds: f64) {
        self.play(title, Some(stream_id.to_owned()), start_seconds);
    }

    /// Accepts the offered source after a failure.
    pub fn try_next(&self) {
        self.send(Command::TryNext);
    }

    /// Also cancels a start.
    pub fn stop(&self) {
        self.send(Command::Stop);
    }

    pub fn set_paused(&self, paused: bool) {
        self.send(Command::SetPaused(paused));
    }

    pub fn seek_to(&self, seconds: f64) {
        self.send(Command::SeekTo(seconds));
    }

    /// Limited to 100.
    pub fn set_volume(&self, percent: u8) {
        self.send(Command::SetVolume(percent.min(100)));
    }

    pub fn set_muted(&self, muted: bool) {
        self.send(Command::SetMuted(muted));
    }

    /// Limited to between 0.25 and 4. Lasts for the title and the episodes after it.
    pub fn set_speed(&self, speed: f64) {
        let speed = if speed.is_nan() { 1.0 } else { speed };
        self.send(Command::SetSpeed(speed.clamp(0.25, 4.0)));
    }

    /// `None` turns this kind off. The language is kept when the source changes, and for
    /// the episodes after this one.
    pub fn select_track(&self, kind: TrackKind, id: Option<i64>) {
        self.send(Command::SelectTrack(kind, id));
    }

    /// Shows this file. It stays when the source changes, but not for the next episode,
    /// which gets a track in the same language if it has one.
    pub fn select_subtitle_file(&self, file: SubtitleFile) {
        self.show_subtitle_file(file, true);
    }

    /// Like [`Engine::select_subtitle_file`]. Unless the user picked it, it says nothing
    /// about the next episode.
    pub fn show_subtitle_file(&self, file: SubtitleFile, picked: bool) {
        self.send(Command::SelectSubtitleFile(file, picked));
    }

    /// Limited to a minute either way. Lasts for this video.
    pub fn set_subtitle_delay(&self, seconds: f64) {
        let seconds = if seconds.is_nan() { 0.0 } else { seconds };
        self.send(Command::SetSubtitleDelay(seconds.clamp(-60.0, 60.0)));
    }

    /// Limited to between 0.5 and 3. Lasts for every title.
    pub fn set_subtitle_scale(&self, scale: f64) {
        let scale = if scale.is_nan() { 1.0 } else { scale };
        self.send(Command::SetSubtitleScale(scale.clamp(0.5, 3.0)));
    }

    /// Used for every title from now on, unless the user picks something else in it.
    pub fn prefer(&self, audio: Option<TrackPreference>, subtitle: Option<TrackPreference>) {
        self.send(Command::Prefer(ChosenTracks { audio, subtitle }));
    }

    /// When the next episode starts by itself: during the credits, until this is called.
    /// Asking for less stops a countdown; asking for more starts none.
    pub fn set_autoplay(&self, autoplay: Autoplay) {
        self.send(Command::SetAutoplay(autoplay));
    }

    pub fn set_hardware_decoding(&self, on: bool) {
        self.send(Command::SetHardwareDecoding(on));
    }

    pub fn set_subtitle_style(&self, style: SubtitleStyle) {
        self.send(Command::SetSubtitleStyle(style));
    }

    /// Moves to the best source at this quality, at the same position. Applies to the
    /// current title only.
    pub fn set_quality(&self, quality: Quality) {
        self.send(Command::SetQuality(quality));
    }

    /// Changes what may be chosen from now on, also for the episodes after this one. What
    /// plays goes on.
    pub fn set_filters(&self, filters: Filters) {
        self.send(Command::SetFilters(filters));
    }

    /// Moves to this source, at the same position.
    pub fn switch_stream(&self, stream_id: &str) {
        self.send(Command::SwitchStream(stream_id.to_owned()));
    }

    /// Tells the engine which episodes surround the current title. It keeps them while it
    /// moves from episode to episode. `today` is written `YYYY-MM-DD`.
    pub fn set_series(&self, videos: Vec<Video>, opener: Arc<dyn TitleOpener>, today: &str) {
        self.send(Command::SetSeries(Series {
            videos,
            opener,
            today: today.to_owned(),
        }));
    }

    /// Starts the next episode now.
    pub fn play_next(&self) {
        self.send(Command::PlayNext);
    }

    /// Stops the countdown. The next episode stays on offer.
    pub fn cancel_next(&self) {
        self.send(Command::CancelNext);
    }

    /// Off until this is called. Answers the notice: what waited for it starts, or is given
    /// up. Turning torrents off also stops one that plays.
    pub fn set_torrent_use(&self, torrents: TorrentUse) {
        self.send(Command::SetTorrentUse(torrents));
    }

    /// Ends a torrent that plays or starts, for this reason. Anything else goes on.
    pub fn end_torrent(&self, reason: FailReason) {
        self.send(Command::EndTorrent(reason));
    }

    /// Closes the notice without an answer. What plays goes on; a start is cancelled.
    pub fn dismiss_torrent_notice(&self) {
        self.send(Command::DismissTorrentNotice);
    }

    fn play(&self, title: OpenTitle, stream_id: Option<String>, start_seconds: f64) {
        self.send(Command::Play {
            title: Box::new(title),
            stream_id,
            start_seconds,
            same_series: false,
        });
    }

    fn send(&self, command: Command) {
        // The worker outlives the engine, so this fails only while shutting down.
        let _ = self.commands.send(command);
    }
}
