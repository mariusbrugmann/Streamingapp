//! The task that owns playback state.

use std::{collections::HashSet, future::pending, sync::Arc, time::Duration};

use tokio::{
    sync::{mpsc, watch},
    task::{AbortHandle, JoinSet},
    time::{Instant, sleep, sleep_until, timeout},
};
use url::Url;

use super::{
    Autoplay, ChosenTracks, Command, NextEpisode, OpenTitle, PlaybackPhase, PlaybackSnapshot,
    Series, StreamFailure, TorrentNotice, TorrentUse, TrackPreference,
    choose::{
        acceptable, has_player, next_candidate, next_video, quality_options, startable, video_label,
    },
    credits::credits_at,
};
use crate::{
    history::{self, StartHistory, StartRecord, StartTiming},
    language::same,
    model::{StreamSource, Video},
    player::{
        Chapter, FailReason, LoadRequest, OpenTorrent, Player, PlayerEvent, SubtitleFile,
        TorrentActivity, TorrentSource, Track, TrackKind,
    },
    prepare::torrent_request,
    ranking::{Candidate, Filters, Follow, Quality, RankContext, Ranked},
    router::{AddonStatus, SessionSnapshot},
};

const WAIT_FOR_BETTER: Duration = Duration::from_millis(1500);
const PREPARE_NEXT_AFTER: Duration = Duration::from_secs(3);
const DIRECT_LIMIT: Duration = Duration::from_secs(6);
const TORRENT_LIMIT: Duration = Duration::from_secs(20);
/// Gives a server that just dropped the connection a moment.
const REOPEN_AFTER: Duration = Duration::from_millis(500);
/// A video that waits this long without receiving anything counts as lost.
const STALL_LIMIT: Duration = Duration::from_secs(15);
/// A jump that takes longer is shown as waiting.
const LONG_SEEK: Duration = Duration::from_millis(500);
const MAX_ATTEMPTS: u32 = 4;
const PLACEHOLDER_UNDER: f64 = 180.0;
const PLACEHOLDER_IF_RUNTIME_OVER: Duration = Duration::from_secs(15 * 60);
/// An end with more than this left is a dropped connection, not the end of the film.
const END_TOLERANCE: f64 = 30.0;
/// Playing this long earns another chance to reconnect to the same source.
const RECOVERED_AFTER: Duration = Duration::from_secs(60);
/// Two ends this close together are the same end.
const SAME_PLACE: f64 = 10.0;
/// A source that is lost this soon after a jump never got there. mpv then goes to the end of what
/// it has, and says that it is there.
const JUMP_FAILED_WITHIN: Duration = Duration::from_secs(2);
const MAX_SWITCH_TESTS: usize = 4;
const LOAD_NEXT_BEFORE_END: f64 = 300.0;
/// Seconds before the credits.
const TEST_NEXT_BEFORE: f64 = 60.0;
const COUNTDOWN: Duration = Duration::from_secs(10);
const COUNTDOWN_STEP: Duration = Duration::from_secs(1);
const NOT_LISTED: &str = "That source is no longer listed.";
const SAMPLE_EVERY: Duration = Duration::from_secs(1);
const POSITION_EVERY: Duration = Duration::from_millis(250);

pub(super) fn spawn(
    player: Arc<dyn Player>,
    events: mpsc::UnboundedReceiver<PlayerEvent>,
    torrents: Option<Arc<dyn TorrentSource>>,
    history: StartHistory,
    commands: mpsc::UnboundedReceiver<Command>,
) -> watch::Receiver<PlaybackSnapshot> {
    let worker = Worker {
        player,
        torrents,
        torrent_use: TorrentUse::default(),
        history,
        current: None,
        paused: false,
        volume: 100,
        muted: false,
        speed: 1.0,
        subtitle_delay: 0.0,
        subtitle_scale: 1.0,
        preferred: ChosenTracks::default(),
        autoplay: Autoplay::DuringCredits,
        revision: 0,
    };
    let (updates_in, updates) = watch::channel(worker.snapshot());
    tokio::spawn(worker.run(commands, events, updates_in));
    updates
}

struct Worker {
    player: Arc<dyn Player>,
    torrents: Option<Arc<dyn TorrentSource>>,
    torrent_use: TorrentUse,
    history: StartHistory,
    current: Option<Current>,
    paused: bool,
    volume: u8,
    muted: bool,
    speed: f64,
    subtitle_delay: f64,
    subtitle_scale: f64,
    /// For titles in which the user picked nothing.
    preferred: ChosenTracks,
    autoplay: Autoplay,
    revision: u64,
}

struct Jump {
    to: f64,
    /// Not known while it is under way.
    over_at: Option<Instant>,
}

/// The title being started or played. Dropping it cancels its tests and requests.
struct Current {
    title: OpenTitle,
    session_id: String,
    sources: watch::Receiver<SessionSnapshot>,
    tasks: JoinSet<Done>,
    /// Whether the user picked the source, so it must not be replaced unasked.
    chosen: bool,
    pressed: Instant,
    timing: StartTiming,
    stage: Stage,
    source: Option<Source>,
    tried: HashSet<String>,
    failures: Vec<StreamFailure>,
    attempt: u32,
    /// Where the current source was asked to begin.
    began_at: f64,
    /// Where playback is, or where the next source must start.
    position: f64,
    /// The last jump in the current source.
    jump: Option<Jump>,
    /// A seek made before the first picture.
    seek_when_shown: Option<f64>,
    duration: Option<f64>,
    buffering: bool,
    /// Until the picture from the place that was asked for is there.
    seeking: bool,
    /// When to say so. Usual jumps are over before.
    show_seek_at: Option<Instant>,
    /// When waiting for more of the video ends. Set only while it waits.
    lost_at: Option<Instant>,
    /// What the interface shows until the next picture.
    starting_as: PlaybackPhase,
    playing_since: Option<Instant>,
    /// The current source was already reopened after a loss.
    reopened: bool,
    /// Where it stopped, if that was near its stated end.
    stopped_near_end_at: Option<f64>,
    /// A switch that has not reached the player yet.
    switch: Option<Switch>,
    /// What to return to if the new source shows no picture.
    previous: Option<Previous>,
    notice: Option<String>,
    series: Option<Series>,
    next: Option<Next>,
    chapters: Vec<Chapter>,
    tracks: Vec<Track>,
    chosen_tracks: ChosenTracks,
    /// Picked by the user, and shown instead of a track of the video.
    subtitle_file: Option<SubtitleFile>,
    /// Whether the chosen languages and the file were applied to the current file.
    tracks_applied: bool,
    buffered_until: f64,
    buffering_percent: Option<u8>,
    /// Waits for the user to accept or refuse torrents.
    asking: Option<Asking>,
    activity: TorrentActivity,
    /// When to look at the torrent's activity again.
    sample_at: Option<Instant>,
}

enum Asking {
    /// The user picked this torrent.
    Picked(Box<Candidate>),
    /// There is nothing else to start.
    OnlyTorrents,
}

impl ChosenTracks {
    fn slot(&mut self, kind: TrackKind) -> &mut Option<TrackPreference> {
        match kind {
            TrackKind::Audio => &mut self.audio,
            TrackKind::Subtitle => &mut self.subtitle,
        }
    }
}

struct Next {
    video: Video,
    /// Its sources, once this episode is nearly over.
    title: Option<OpenTitle>,
    /// Whether the credits run.
    in_credits: bool,
    /// The user wants to see them.
    refused: bool,
    countdown: Option<Countdown>,
}

struct Countdown {
    play_at: Instant,
    /// When to tell the interface about the time left.
    step_at: Instant,
    /// The time left, while it does not run.
    held: Option<Duration>,
}

impl Countdown {
    fn new(left: Duration) -> Countdown {
        let now = Instant::now();
        Countdown {
            play_at: now + left,
            step_at: now + COUNTDOWN_STEP,
            held: None,
        }
    }

    fn left(&self) -> Duration {
        let running = self.play_at.saturating_duration_since(Instant::now());
        self.held.unwrap_or(running)
    }
}

struct Switch {
    target: Target,
    old_quality: Quality,
    tried: HashSet<String>,
    testing: Option<Candidate>,
    task: Option<AbortOnDrop>,
}

/// Stops getting a source ready when the user wants another.
struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

enum Target {
    Quality,
    Stream,
}

struct Previous {
    candidate: Candidate,
    quality: Quality,
    chosen: bool,
}

enum Stage {
    /// Waiting for a source. Until the time given, only an acceptable one will do.
    Choosing {
        settle_for_less_at: Option<Instant>,
    },
    /// A source was picked and has not shown a picture yet.
    Starting {
        give_up_at: Instant,
        prepare_next_at: Option<Instant>,
    },
    Playing,
    Failed,
    Ended,
}

/// The source being started or played.
struct Source {
    candidate: Candidate,
    /// `None` while a torrent is being opened.
    load_id: Option<u64>,
    /// The address came from a link test and may have expired since.
    from_probe: bool,
    torrent: Option<Arc<dyn OpenTorrent>>,
}

fn is_torrent(candidate: &Candidate) -> bool {
    matches!(candidate.stream.source, StreamSource::Torrent { .. })
}

type OpenedTorrent = Result<Arc<dyn OpenTorrent>, FailReason>;

enum Done {
    TorrentReady(OpenedTorrent),
    Tested,
    ReopenNow,
    /// The stream ID, and the torrent if it is one.
    SwitchReady(String, Result<Option<Arc<dyn OpenTorrent>>, FailReason>),
}

enum Input {
    Command(Command),
    Event(PlayerEvent),
    Task(Done),
    SourcesChanged,
    TimeUp,
    SampleDue,
    PublishDue,
}

/// Whether a change is worth telling the interface about right now.
#[derive(PartialEq)]
enum Publish {
    Now,
    /// Something that changes many times a second, such as the position.
    Soon,
    No,
}

impl Worker {
    async fn run(
        mut self,
        mut commands: mpsc::UnboundedReceiver<Command>,
        mut events: mpsc::UnboundedReceiver<PlayerEvent>,
        updates: watch::Sender<PlaybackSnapshot>,
    ) {
        let mut published = Instant::now();
        // Set while a change waits, so that the last one is never lost.
        let mut publish_at = None;
        loop {
            self.watch_waiting();
            self.hold_countdown();
            let deadline = self.current.as_ref().and_then(Current::deadline);
            let sample_at = self.current.as_ref().and_then(|c| c.sample_at);
            let (tasks, sources) = match &mut self.current {
                Some(current) => (Some(&mut current.tasks), Some(&mut current.sources)),
                None => (None, None),
            };
            let input = tokio::select! {
                biased;
                command = commands.recv() => match command {
                    Some(command) => Input::Command(command),
                    None => break,
                },
                Some(event) = events.recv() => Input::Event(event),
                done = next_done(tasks) => Input::Task(done),
                () = changed(sources) => Input::SourcesChanged,
                () = reached(deadline) => Input::TimeUp,
                () = reached(sample_at) => Input::SampleDue,
                () = reached(publish_at) => Input::PublishDue,
            };
            let publish = match input {
                Input::Command(command) => self.obey(command),
                Input::Event(event) => self.react(event),
                Input::Task(done) => self.finish_task(done),
                Input::SourcesChanged => {
                    self.choose();
                    self.advance_switch();
                    Publish::Now
                }
                Input::TimeUp => self.time_up(),
                Input::SampleDue => self.sample_activity(),
                Input::PublishDue => Publish::Now,
            };
            if publish == Publish::Soon {
                publish_at = Some(published + POSITION_EVERY);
            }
            if publish == Publish::Now || publish_at.is_some_and(|at| at <= Instant::now()) {
                published = Instant::now();
                publish_at = None;
                self.revision += 1;
                updates.send_replace(self.snapshot());
            }
        }
        // An error here only means that the player is already gone.
        let _ = self.player.stop();
    }

    fn obey(&mut self, command: Command) -> Publish {
        match command {
            Command::Play {
                title,
                stream_id,
                start_seconds,
                same_series,
            } => {
                let mut kept = ChosenTracks::default();
                if same_series {
                    if let Some(current) = &self.current {
                        kept = current.chosen_tracks.clone();
                    }
                } else if self.speed != 1.0 {
                    self.set_speed(1.0);
                }
                let publish = self.play(*title, stream_id, start_seconds);
                if let Some(current) = &mut self.current {
                    current.chosen_tracks = kept;
                }
                return publish;
            }
            Command::SetVolume(percent) => {
                // The player reports what it did, so a failure shows as no change.
                if self.player.set_volume(percent).is_ok() {
                    self.volume = percent;
                }
            }
            Command::SetMuted(muted) => {
                if self.player.set_muted(muted).is_ok() {
                    self.muted = muted;
                }
            }
            Command::SetSpeed(speed) => self.set_speed(speed),
            Command::SelectTrack(kind, id) => self.select_track(kind, id),
            Command::SelectSubtitleFile(file, picked) => self.select_subtitle_file(file, picked),
            Command::SetSubtitleDelay(seconds) => self.set_subtitle_delay(seconds),
            Command::SetSubtitleScale(scale) => {
                if self.player.set_subtitle_scale(scale).is_ok() {
                    self.subtitle_scale = scale;
                }
            }
            Command::Prefer(preferred) => {
                self.preferred = preferred;
                return Publish::No;
            }
            Command::SetAutoplay(autoplay) => {
                let less = autoplay < self.autoplay;
                self.autoplay = autoplay;
                if !less {
                    return Publish::No;
                }
                self.cancel_next();
            }
            // The player goes on as before when it cannot.
            Command::SetHardwareDecoding(on) => {
                let _ = self.player.set_hardware_decoding(on);
                return Publish::No;
            }
            Command::SetSubtitleStyle(style) => {
                let _ = self.player.set_subtitle_style(style);
                return Publish::No;
            }
            Command::TryNext => return self.try_next(),
            Command::Stop => self.stop(),
            Command::SetPaused(paused) => self.set_paused(paused),
            Command::SeekTo(seconds) => return self.seek_to(seconds.max(0.0)),
            Command::SetQuality(quality) => return self.set_quality(quality),
            Command::SetFilters(filters) => {
                if let Some(current) = &mut self.current {
                    current.title.set_filters(filters.clone());
                    let next = current.next.as_mut().and_then(|next| next.title.as_mut());
                    if let Some(title) = next {
                        title.set_filters(filters);
                    }
                }
            }
            Command::SwitchStream(stream_id) => return self.switch_stream(&stream_id),
            Command::SetSeries(series) => {
                if let Some(current) = &mut self.current {
                    current.set_series(series);
                }
            }
            Command::PlayNext => return self.play_next(),
            Command::CancelNext => self.cancel_next(),
            Command::SetTorrentUse(torrents) => return self.set_torrent_use(torrents),
            Command::EndTorrent(reason) => self.end_torrent(reason),
            Command::DismissTorrentNotice => {
                let Some(current) = &mut self.current else {
                    return Publish::No;
                };
                let waiting = matches!(current.stage, Stage::Choosing { .. });
                match current.asking.take() {
                    // What played was lost behind the notice, so another may take over.
                    Some(Asking::Picked(_)) if waiting && !current.chosen => {
                        self.choose();
                    }
                    Some(_) if waiting => self.stop(),
                    _ => {}
                }
            }
        }
        Publish::Now
    }

    fn plays_torrents(&self) -> bool {
        self.torrents.is_some() && self.torrent_use == TorrentUse::On
    }

    fn must_ask(&self) -> bool {
        self.torrents.is_some() && self.torrent_use == TorrentUse::Ask
    }

    fn set_torrent_use(&mut self, torrents: TorrentUse) -> Publish {
        self.torrent_use = torrents;
        let on = self.plays_torrents();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let next = current.next.as_mut().and_then(|next| next.title.as_mut());
        for title in [Some(&mut current.title), next].into_iter().flatten() {
            title.context.plays.torrents = on;
            title.context.filters.allow_torrents = torrents != TorrentUse::Off;
            title.session.set_context(title.context.clone());
        }
        if torrents == TorrentUse::Ask {
            self.stop_search();
            return Publish::Now;
        }
        let asking = current.asking.take();
        if !on {
            self.stop_search();
            self.end_torrent(FailReason::TorrentsOff);
        }
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let waiting = matches!(current.stage, Stage::Choosing { .. });
        let only_torrents = matches!(asking, Some(Asking::OnlyTorrents));
        match asking {
            Some(Asking::Picked(candidate)) if on => self.switch_to(*candidate),
            // Fails with the reason, and offers another.
            Some(Asking::Picked(candidate)) if waiting && current.chosen => {
                self.start(*candidate, None)
            }
            Some(Asking::OnlyTorrents) if on => {
                current.pressed = Instant::now();
                self.choose()
            }
            _ => {
                self.choose();
                if let Some(current) = &mut self.current
                    && only_torrents
                    && matches!(current.stage, Stage::Failed)
                {
                    current.notice = Some(FailReason::TorrentsOff.to_string());
                }
                Publish::Now
            }
        }
    }

    /// Ends a change to a torrent that is being looked for. What plays goes on.
    fn stop_search(&mut self) {
        let must_ask = self.must_ask();
        let Some(current) = &mut self.current else {
            return;
        };
        let testing = current
            .switch
            .as_mut()
            .and_then(|s| s.testing.take_if(|c| is_torrent(c)));
        if let Some(candidate) = testing
            && let Some(mut switch) = current.switch.take()
        {
            switch.task = None;
            match switch.target {
                Target::Stream if must_ask => {
                    current.asking = Some(Asking::Picked(Box::new(candidate)));
                }
                Target::Stream => current.notice = Some(FailReason::TorrentsOff.to_string()),
                Target::Quality => {
                    current.switch = Some(switch);
                    self.advance_switch();
                }
            }
        }
    }

    /// Ends what the user no longer wants. The place in the film stays.
    fn end_torrent(&mut self, reason: FailReason) {
        let Some(current) = &mut self.current else {
            return;
        };
        let source = current.source.as_ref();
        if !source.is_some_and(|source| is_torrent(&source.candidate)) {
            return;
        }
        match current.stage {
            Stage::Playing if current.switch.is_some() => {
                self.lost(reason);
            }
            Stage::Playing | Stage::Starting { .. } => {
                self.source_failed(reason);
            }
            _ => {}
        }
    }

    fn sample_activity(&mut self) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        if !current.uses_torrent() {
            current.sample_at = None;
            return Publish::No;
        }
        current.sample_at = Some(Instant::now() + SAMPLE_EVERY);
        let source = current.source.as_ref();
        let torrent = source.and_then(|source| source.torrent.as_ref());
        let now = torrent
            .map(|torrent| torrent.activity())
            .unwrap_or_default();
        if now.download_bps > 0 {
            current.lost_at = None;
        }
        match std::mem::replace(&mut current.activity, now) == now {
            true => Publish::No,
            false => Publish::Now,
        }
    }

    fn play(&mut self, title: OpenTitle, stream_id: Option<String>, start_seconds: f64) -> Publish {
        self.stop();
        if self.paused {
            self.set_paused(false);
        }
        if self.subtitle_delay != 0.0 {
            self.set_subtitle_delay(0.0);
        }
        let now = Instant::now();
        let mut sources = title.session.updates();
        let picked = {
            let snapshot = sources.borrow_and_update();
            let picked = stream_id
                .as_ref()
                .and_then(|id| find(&snapshot.streams, id).cloned());
            (snapshot.session_id.clone(), picked)
        };
        let (session_id, picked) = picked;
        self.current = Some(Current {
            title,
            session_id,
            sources,
            tasks: JoinSet::new(),
            chosen: stream_id.is_some(),
            pressed: now,
            timing: StartTiming::default(),
            stage: Stage::Choosing {
                settle_for_less_at: Some(now + WAIT_FOR_BETTER),
            },
            source: None,
            tried: HashSet::new(),
            failures: Vec::new(),
            attempt: 0,
            began_at: start_seconds.max(0.0),
            position: start_seconds.max(0.0),
            jump: None,
            seek_when_shown: None,
            duration: None,
            buffering: false,
            seeking: false,
            show_seek_at: None,
            lost_at: None,
            starting_as: PlaybackPhase::Opening,
            playing_since: None,
            reopened: false,
            stopped_near_end_at: None,
            switch: None,
            previous: None,
            notice: None,
            series: None,
            next: None,
            chapters: Vec::new(),
            tracks: Vec::new(),
            chosen_tracks: ChosenTracks::default(),
            subtitle_file: None,
            tracks_applied: false,
            buffered_until: 0.0,
            buffering_percent: None,
            asking: None,
            activity: TorrentActivity::default(),
            sample_at: None,
        });
        match (stream_id, picked) {
            (None, _) => self.choose(),
            (Some(_), Some(candidate)) => self.start(candidate, None),
            (Some(_), None) => {
                if let Some(current) = &mut self.current {
                    current.notice = Some(NOT_LISTED.to_owned());
                }
                self.give_up()
            }
        }
    }

    fn play_next(&mut self) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.open_next();
        let context = current.next_context();
        let chosen_tracks = current.chosen_tracks.clone();
        let (Some(series), Some(mut title)) = (
            current.series.take(),
            current.next.take().and_then(|next| next.title),
        ) else {
            return Publish::No;
        };
        // The quality or source may have changed since the sources were collected.
        if title.context.quality != context.quality || title.context.follow != context.follow {
            title.context.quality = context.quality;
            title.context.follow = context.follow;
            title.session.set_context(title.context.clone());
        }
        let start_seconds = title.resume_at;
        self.play(title, None, start_seconds);
        if let Some(current) = &mut self.current {
            current.set_series(series);
            current.chosen_tracks = chosen_tracks;
        }
        Publish::Now
    }

    fn try_next(&mut self) -> Publish {
        let torrents = self.plays_torrents();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        if !matches!(current.stage, Stage::Failed) {
            return Publish::No;
        }
        let Some(next) = current.offered(torrents) else {
            return Publish::No;
        };
        if current.tried.contains(&next.stream_id) {
            current.tried.clear();
        }
        current.chosen = false;
        current.attempt = 0;
        current.pressed = Instant::now();
        current.starting_as = PlaybackPhase::Opening;
        self.start(next, None)
    }

    fn stop(&mut self) {
        let loaded = self
            .current
            .take()
            .and_then(|current| current.source)
            .is_some_and(|source| source.load_id.is_some());
        if loaded {
            let _ = self.player.stop();
        }
    }

    fn set_paused(&mut self, paused: bool) {
        if self.player.set_paused(paused).is_ok() {
            self.paused = paused;
        }
    }

    fn seek_to(&mut self, seconds: f64) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.position = seconds;
        // Other parts are asked for now, and they get their own time.
        current.lost_at = None;
        if matches!(current.stage, Stage::Ended)
            && let Some(source) = current.source.take()
        {
            // The player has closed the file, so watching again means opening it again.
            current.attempt = 0;
            current.pressed = Instant::now();
            current.starting_as = PlaybackPhase::Opening;
            let context = &current.title.context;
            let still_wanted = context.quality == Quality::Auto
                || context
                    .quality
                    .is_met_by(source.candidate.facts.resolution, context.display_height);
            if current.chosen || still_wanted {
                return self.start(source.candidate, None);
            }
            // Another quality was chosen after the end.
            current.tried.clear();
            current.stage = Stage::Choosing {
                settle_for_less_at: Some(Instant::now() + WAIT_FOR_BETTER),
            };
            return self.choose();
        }
        if matches!(current.stage, Stage::Starting { .. }) {
            current.seek_when_shown = Some(seconds);
            current.began_at = seconds;
        } else {
            current.jump = Some(Jump {
                to: seconds,
                over_at: None,
            });
            // If this fails, the next position event corrects the interface.
            let _ = self.player.seek_to(seconds);
        }
        Publish::Now
    }

    fn set_speed(&mut self, speed: f64) {
        if self.player.set_speed(speed).is_ok() {
            self.speed = speed;
        }
    }

    fn cancel_next(&mut self) {
        if let Some(next) = self.current.as_mut().and_then(|c| c.next.as_mut()) {
            next.countdown = None;
            next.refused = next.in_credits;
        }
    }

    fn select_track(&mut self, kind: TrackKind, id: Option<i64>) {
        let Some(current) = &mut self.current else {
            return;
        };
        let mut tracks = current.tracks.iter();
        let track = tracks.find(|track| track.kind == kind && Some(track.id) == id);
        let language = track.and_then(|track| track.language.clone());
        *current.chosen_tracks.slot(kind) = match id {
            None => Some(TrackPreference::Off),
            Some(_) => language.clone().map(TrackPreference::language),
        };
        if kind == TrackKind::Subtitle {
            current.subtitle_file = track.and_then(|track| {
                Some(SubtitleFile {
                    path: track.file.clone()?,
                    label: track.label.clone(),
                    language,
                })
            });
        }
        // The player reports the new track list.
        let _ = self.player.select_track(kind, id);
    }

    fn select_subtitle_file(&mut self, file: SubtitleFile, picked: bool) {
        let Some(current) = &mut self.current else {
            return;
        };
        if picked {
            let language = file.language.clone();
            current.chosen_tracks.subtitle = language.map(TrackPreference::language);
        }
        // Otherwise it is added once the video is open.
        if current.tracks_applied || matches!(current.stage, Stage::Playing) {
            current.tracks_applied = true;
            let mut tracks = current.tracks.iter();
            let added = tracks.find(|track| track.file.as_ref() == Some(&file.path));
            let _ = match added {
                Some(track) => self
                    .player
                    .select_track(TrackKind::Subtitle, Some(track.id)),
                None => self.player.add_subtitle(&file),
            };
        }
        current.subtitle_file = Some(file);
    }

    fn set_subtitle_delay(&mut self, seconds: f64) {
        if self.player.set_subtitle_delay(seconds).is_ok() {
            self.subtitle_delay = seconds;
        }
    }

    /// Finds the chosen languages in a new file. Without a match the file's own
    /// default stays.
    fn apply_chosen_tracks(&mut self) {
        let Some(current) = &mut self.current else {
            return;
        };
        if current.tracks_applied {
            return;
        }
        current.tracks_applied = true;
        for kind in [TrackKind::Audio, TrackKind::Subtitle] {
            if kind == TrackKind::Subtitle
                && let Some(file) = &current.subtitle_file
                && self.player.add_subtitle(file).is_ok()
            {
                continue;
            }
            let chosen = current.chosen_tracks.slot(kind).as_ref();
            let id = match chosen.or(self.preferred.slot(kind).as_ref()) {
                None => continue,
                Some(TrackPreference::Off) => None,
                Some(TrackPreference::Languages(languages)) => {
                    let found = languages.iter().find_map(|language| {
                        current.tracks.iter().find(|track| {
                            let own = track.language.as_ref();
                            track.kind == kind && own.is_some_and(|own| same(own, language))
                        })
                    });
                    match found {
                        Some(track) => Some(track.id),
                        None => continue,
                    }
                }
            };
            let _ = self.player.select_track(kind, id);
        }
    }

    /// Starts a source if it is time to.
    fn choose(&mut self) -> Publish {
        let torrents = self.plays_torrents();
        let must_ask = self.must_ask();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let Stage::Choosing { settle_for_less_at } = current.stage else {
            return Publish::No;
        };
        if matches!(current.asking, Some(Asking::Picked(_))) {
            return Publish::Now;
        }
        let best = {
            let snapshot = current.sources.borrow();
            if snapshot.quality != current.title.context.quality {
                // Still in the order for the previous choice.
                return Publish::Now;
            }
            let best = next_candidate(&snapshot.streams, &current.tried, torrents);
            let any = |status| snapshot.addons.iter().any(|a| a.status == status);
            match best {
                Some(best)
                    if acceptable(best, &current.title.context)
                        || settle_for_less_at.is_none_or(|at| at <= Instant::now())
                        || !any(AddonStatus::Waiting) =>
                {
                    best.candidate.clone()
                }
                Some(_) => return Publish::Now,
                None if any(AddonStatus::Waiting) => return Publish::Now,
                None if any(AddonStatus::Skipped) => {
                    current.title.session.load_remaining();
                    return Publish::Now;
                }
                None => {
                    drop(snapshot);
                    if must_ask && current.next_candidate(true).is_some() {
                        current.asking = Some(Asking::OnlyTorrents);
                        return Publish::Now;
                    }
                    return self.give_up();
                }
            }
        };
        self.start(best, None)
    }

    /// Moves to a new source. A torrent may be open already.
    fn start(&mut self, candidate: Candidate, torrent: Option<Arc<dyn OpenTorrent>>) -> Publish {
        let must_ask = self.must_ask();
        if let Some(current) = &mut self.current {
            if must_ask && is_torrent(&candidate) {
                current.stage = Stage::Choosing {
                    settle_for_less_at: None,
                };
                current.asking = Some(Asking::Picked(Box::new(candidate)));
                return Publish::Now;
            }
            current.asking = None;
            current.attempt += 1;
            current.reopened = false;
            current.stopped_near_end_at = None;
        }
        self.make_current(candidate);
        match torrent {
            Some(torrent) => self.play_torrent(torrent),
            None => self.load(),
        }
    }

    fn make_current(&mut self, candidate: Candidate) {
        let Some(current) = &mut self.current else {
            return;
        };
        if let Some(next) = &mut current.next {
            next.countdown = None;
        }
        let now = Instant::now();
        let is_torrent = is_torrent(&candidate);
        current.activity = TorrentActivity::default();
        current.sample_at = is_torrent.then_some(now + SAMPLE_EVERY);
        current.tried.insert(candidate.stream_id.clone());
        current.duration = None;
        current.buffering = false;
        current.seeking = false;
        current.show_seek_at = None;
        current.timing = StartTiming {
            chosen_ms: current.since_pressed(),
            attempts: current.attempt,
            ..StartTiming::default()
        };
        current.stage = Stage::Starting {
            give_up_at: now
                + if is_torrent {
                    TORRENT_LIMIT
                } else {
                    DIRECT_LIMIT
                },
            prepare_next_at: Some(now + PREPARE_NEXT_AFTER),
        };
        current.source = Some(Source {
            candidate,
            load_id: None,
            from_probe: false,
            torrent: None,
        });
    }

    fn play_torrent(&mut self, torrent: Arc<dyn OpenTorrent>) -> Publish {
        let url = torrent.url();
        if let Some(source) = self.current.as_mut().and_then(|c| c.source.as_mut()) {
            source.torrent = Some(torrent);
        }
        self.send_to_player(url, Vec::new())
    }

    /// Hands the current source to the player, or first asks for its torrent.
    fn load(&mut self) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let Some(source) = &mut current.source else {
            return Publish::No;
        };
        source.load_id = None;
        source.torrent = None;
        if let Some(request) = torrent_request(&source.candidate) {
            let Some(torrents) = self.torrents.clone() else {
                return self.source_failed(FailReason::TorrentUnavailable);
            };
            if self.torrent_use != TorrentUse::On {
                return self.source_failed(FailReason::TorrentsOff);
            }
            let preparer = &current.title.preparer;
            let opening = preparer.open_torrent(&source.candidate.stream_id, request, torrents);
            current
                .tasks
                .spawn(async move { Done::TorrentReady(opening.await) });
            return Publish::Now;
        }
        let Some(address) = current.title.preparer.address(&source.candidate.stream_id) else {
            return self.source_failed(FailReason::Unknown);
        };
        source.from_probe = address.from_probe;
        self.send_to_player(address.url, address.headers)
    }

    fn send_to_player(&mut self, url: Url, headers: Vec<(String, String)>) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.timing.load_sent_ms = current.since_pressed();
        current.tracks.clear();
        current.tracks_applied = false;
        current.buffered_until = 0.0;
        current.buffering_percent = None;
        current.jump = None;
        current.seek_when_shown = None;
        current.began_at = current.position;
        let loaded = self.player.load(&LoadRequest {
            url,
            headers,
            start_seconds: current.position,
            patient: current.is_torrent(),
        });
        match (loaded, &mut current.source) {
            (Ok(load_id), Some(source)) => {
                source.load_id = Some(load_id);
                Publish::Now
            }
            _ => self.source_failed(FailReason::Unknown),
        }
    }

    fn finish_task(&mut self, done: Done) -> Publish {
        match done {
            Done::Tested => Publish::No,
            Done::ReopenNow => self.load(),
            Done::SwitchReady(stream_id, result) => self.switch_ready(&stream_id, result),
            Done::TorrentReady(Ok(torrent)) => self.play_torrent(torrent),
            Done::TorrentReady(Err(reason)) => self.source_failed(reason),
        }
    }

    fn react(&mut self, event: PlayerEvent) -> Publish {
        match event {
            PlayerEvent::Paused { paused } => self.paused = paused,
            PlayerEvent::Volume { percent } => self.volume = percent,
            PlayerEvent::Muted { muted } => self.muted = muted,
            PlayerEvent::Speed { speed } => self.speed = speed,
            event => return self.react_to_file(event),
        }
        Publish::Now
    }

    /// Handles news about one load.
    fn react_to_file(&mut self, event: PlayerEvent) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        // News about a video that was replaced or stopped.
        if load_id(&event).is_none() || load_id(&event) != current.load_id() {
            return Publish::No;
        }
        match event {
            PlayerEvent::Opened { .. } => {
                current.timing.opened_ms = Some(current.since_pressed());
                Publish::Now
            }
            PlayerEvent::FirstFrame { .. } => self.first_frame(),
            // Before the first picture a file may report zero, which is not where it is.
            PlayerEvent::Position { .. } if !matches!(current.stage, Stage::Playing) => Publish::No,
            PlayerEvent::Position { seconds, .. } => {
                current.position = seconds;
                // Short ones can be over before mpv tells of them.
                if !current.seeking
                    && let Some(jump) = &mut current.jump
                {
                    jump.over_at.get_or_insert_with(Instant::now);
                }
                current.get_next_ready();
                match current.meet_credits(self.autoplay) {
                    true => Publish::Now,
                    false => Publish::Soon,
                }
            }
            PlayerEvent::Duration { seconds, .. } => {
                current.duration = Some(seconds);
                let long_title = current
                    .title
                    .runtime
                    .is_some_and(|runtime| runtime > PLACEHOLDER_IF_RUNTIME_OVER);
                let reason = if long_title && seconds > 0.0 && seconds < PLACEHOLDER_UNDER {
                    FailReason::Placeholder
                } else if matches!(current.stage, Stage::Starting { .. }) && current.is_too_short()
                {
                    FailReason::TooShort
                } else {
                    return Publish::Now;
                };
                // Time spent in a placeholder does not count.
                current.position = current.began_at;
                if current.switch.is_some() {
                    return self.lost(reason);
                }
                self.source_failed(reason)
            }
            PlayerEvent::Buffering { buffering, .. } => {
                current.buffering = buffering;
                current.buffering_percent = None;
                Publish::Now
            }
            PlayerEvent::Seeking { seeking, .. } => {
                current.seeking = seeking;
                if let Some(jump) = &mut current.jump {
                    jump.over_at = (!seeking).then(Instant::now);
                }
                current.show_seek_at = seeking.then(|| Instant::now() + LONG_SEEK);
                Publish::Now
            }
            PlayerEvent::BufferingPercent { percent, .. } => {
                if current
                    .buffering_percent
                    .is_none_or(|before| before < percent)
                {
                    current.lost_at = None;
                }
                current.buffering_percent = current.buffering.then_some(percent);
                Publish::Soon
            }
            PlayerEvent::Buffered { until_seconds, .. } => {
                if until_seconds > current.buffered_until {
                    current.lost_at = None;
                }
                current.buffered_until = until_seconds;
                Publish::Soon
            }
            PlayerEvent::Tracks { tracks, .. } => {
                current.tracks = tracks;
                if !current.tracks.is_empty() {
                    self.apply_chosen_tracks();
                }
                Publish::Now
            }
            PlayerEvent::Chapters { chapters, .. } => {
                current.chapters = chapters;
                Publish::No
            }
            PlayerEvent::Ended { .. } if current.ends_here() => {
                current.switch = None;
                current.end(self.autoplay >= Autoplay::AtTheEnd);
                Publish::Now
            }
            PlayerEvent::Ended { .. } if matches!(current.stage, Stage::Starting { .. }) => {
                self.source_failed(FailReason::NotVideo)
            }
            // Its length can become known late.
            PlayerEvent::Ended { .. }
                if current.is_too_short() && current.position + 1.0 >= current.began_at =>
            {
                current.position = current.began_at;
                current.switch = None;
                self.source_failed(FailReason::TooShort)
            }
            PlayerEvent::Ended { .. } if current.ended_early() => {
                self.lost(FailReason::ConnectionLost)
            }
            PlayerEvent::Ended { .. } => {
                current.switch = None;
                current.end(self.autoplay >= Autoplay::AtTheEnd);
                Publish::Now
            }
            PlayerEvent::Failed { reason, .. } if matches!(current.stage, Stage::Playing) => {
                self.lost(reason)
            }
            PlayerEvent::Failed { reason, .. } => self.load_failed(reason),
            PlayerEvent::Paused { .. }
            | PlayerEvent::Volume { .. }
            | PlayerEvent::Muted { .. }
            | PlayerEvent::Speed { .. } => Publish::No,
        }
    }

    fn first_frame(&mut self) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.timing.first_frame_ms = Some(current.since_pressed());
        current.stage = Stage::Playing;
        current.playing_since = Some(Instant::now());
        current.previous = None;
        if let Some(seconds) = current.seek_when_shown.take() {
            current.position = seconds;
            let _ = self.player.seek_to(seconds);
        }
        if current.subtitle_file.is_some() {
            // A video without any track of its own never lists them.
            self.apply_chosen_tracks();
        }
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let candidate = current.source.as_ref().map(|source| &source.candidate);
        if let Some(candidate) = candidate {
            // It works after all.
            let id = &candidate.stream_id;
            current.failures.retain(|failure| failure.stream_id != *id);
        }
        if let Some(candidate) = candidate
            && let (Some(install_id), Some(host)) = (
                candidate.install_ids.first(),
                candidate.stream.source.host(),
            )
        {
            let record = StartRecord {
                install_id: install_id.clone(),
                host: host.to_owned(),
                recorded_at: history::now(),
                timing: current.timing.clone(),
            };
            let history = self.history.clone();
            // Losing a measurement does not matter; delaying playback would.
            tokio::task::spawn_blocking(move || {
                let _ = history.record(&record);
            });
        }
        Publish::Now
    }

    /// The source stopped after it had been playing.
    fn lost(&mut self, reason: FailReason) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.attempt = 0;
        current.pressed = Instant::now();
        if let Some(jump) = current.jump.take()
            && jump
                .over_at
                .is_none_or(|at| at.elapsed() < JUMP_FAILED_WITHIN)
        {
            current.position = jump.to;
        }
        if let Some(switch) = current.switch.take() {
            // The user is leaving this source anyway, so go straight to the new one.
            current.starting_as = PlaybackPhase::Switching;
            if let (Target::Stream, Some(candidate)) = (switch.target, switch.testing) {
                current.chosen = true;
                return self.start(candidate, None);
            }
            current.chosen = false;
            return self.source_failed(reason);
        }
        let recovered = current
            .playing_since
            .is_some_and(|since| since.elapsed() >= RECOVERED_AFTER);
        if current.reopened && !recovered {
            return self.source_failed(reason);
        }
        let Some(source) = current.source.take() else {
            return Publish::No;
        };
        current.title.preparer.forget(&source.candidate.stream_id);
        current.reopened = true;
        current.stopped_near_end_at = current
            .duration
            .is_some_and(|duration| current.position > duration * 0.9)
            .then_some(current.position);
        current.starting_as = PlaybackPhase::Reconnecting;
        self.make_current(source.candidate);
        if let Some(current) = &mut self.current {
            current.tasks.spawn(async {
                sleep(REOPEN_AFTER).await;
                Done::ReopenNow
            });
        }
        Publish::Now
    }

    /// The player could not open the address it was given.
    fn load_failed(&mut self, reason: FailReason) -> Publish {
        if let Some(current) = &mut self.current
            && let Some(source) = &mut current.source
            && source.from_probe
        {
            // The tested address may have expired: the addon's own link gets a chance,
            // within the same time limit.
            current.title.preparer.forget(&source.candidate.stream_id);
            return self.load();
        }
        self.source_failed(reason)
    }

    fn source_failed(&mut self, reason: FailReason) -> Publish {
        let torrents = self.plays_torrents();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        // The next one can be another cut.
        current.duration = None;
        if let Some(source) = current.source.take() {
            let id = &source.candidate.stream_id;
            current.failures.retain(|failure| failure.stream_id != *id);
            current.failures.push(StreamFailure {
                stream_id: source.candidate.stream_id,
                message: reason.to_string(),
            });
            if source.load_id.is_some() {
                let _ = self.player.stop();
            }
        }
        current.tasks = JoinSet::new();
        let previous = current.previous.take();
        if let Some(previous) = previous.filter(|p| has_player(&p.candidate, torrents)) {
            current.notice = Some(format!(
                "{reason} Playback returned to the previous source."
            ));
            current.use_quality(previous.quality);
            current.chosen = previous.chosen;
            current.reopened = true;
            current.starting_as = PlaybackPhase::Reconnecting;
            self.make_current(previous.candidate);
            return self.load();
        }
        if current.starting_as != PlaybackPhase::Switching {
            current.starting_as = PlaybackPhase::Fallback;
        }
        if current.chosen || current.attempt >= MAX_ATTEMPTS {
            return self.give_up();
        }
        current.stage = Stage::Choosing {
            settle_for_less_at: None,
        };
        self.choose()
    }

    fn set_quality(&mut self, quality: Quality) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.notice = None;
        current.asking = None;
        // While a switch is under way, what plays is still the quality before it.
        let old_quality = current
            .switch
            .take()
            .map_or(current.title.context.quality, |switch| switch.old_quality);
        current.use_quality(quality);
        match current.stage {
            Stage::Playing => {
                let resolution = current
                    .source
                    .as_ref()
                    .and_then(|source| source.candidate.facts.resolution);
                if !quality.is_met_by(resolution, current.title.context.display_height) {
                    current.switch = Some(Switch {
                        target: Target::Quality,
                        old_quality,
                        tried: HashSet::new(),
                        testing: None,
                        task: None,
                    });
                }
                self.advance_switch()
            }
            Stage::Ended => Publish::Now,
            Stage::Choosing { .. } | Stage::Starting { .. } | Stage::Failed => {
                let now = Instant::now();
                if matches!(current.stage, Stage::Failed) {
                    current.tried.clear();
                }
                let display_height = current.title.context.display_height;
                let previous = current.previous.take().filter(|previous| {
                    quality == previous.quality
                        || quality.is_met_by(previous.candidate.facts.resolution, display_height)
                });
                if let Some(previous) = previous {
                    // The user changed their mind, and what they had is still good.
                    current.chosen = previous.chosen;
                    current.attempt = 0;
                    current.pressed = now;
                    current.starting_as = PlaybackPhase::Switching;
                    self.drop_source();
                    return self.start(previous.candidate, None);
                }
                current.chosen = false;
                current.attempt = 0;
                current.pressed = now;
                current.starting_as = PlaybackPhase::Opening;
                current.stage = Stage::Choosing {
                    settle_for_less_at: Some(now + WAIT_FOR_BETTER),
                };
                self.drop_source();
                self.choose()
            }
        }
    }

    /// Stops a source that did nothing wrong, so it may be used again.
    fn drop_source(&mut self) {
        if let Some(current) = &mut self.current
            && let Some(source) = current.source.take()
        {
            current.tasks = JoinSet::new();
            current.tried.remove(&source.candidate.stream_id);
            if source.load_id.is_some() {
                let _ = self.player.stop();
            }
        }
    }

    fn switch_stream(&mut self, stream_id: &str) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.notice = None;
        current.asking = None;
        let candidate = find(&current.sources.borrow().streams, stream_id).cloned();
        let Some(candidate) = candidate else {
            current.notice = Some(NOT_LISTED.to_owned());
            return Publish::Now;
        };
        if !has_player(&candidate, self.torrents.is_some()) {
            current.notice = Some("This source cannot be played here.".to_owned());
            return Publish::Now;
        }
        if is_torrent(&candidate) && self.torrent_use == TorrentUse::Off {
            current.notice = Some(FailReason::TorrentsOff.to_string());
            return Publish::Now;
        }
        self.switch_to(candidate)
    }

    fn switch_to(&mut self, candidate: Candidate) -> Publish {
        let must_ask = self.must_ask();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let playing = matches!(current.stage, Stage::Playing);
        if playing && must_ask && is_torrent(&candidate) {
            current.asking = Some(Asking::Picked(Box::new(candidate)));
            return Publish::Now;
        }
        if !playing {
            if matches!(current.stage, Stage::Ended) {
                current.position = 0.0;
            }
            current.chosen = true;
            current.previous = None;
            current.attempt = 0;
            current.pressed = Instant::now();
            current.starting_as = PlaybackPhase::Opening;
            self.drop_source();
            return self.start(candidate, None);
        }
        let old_quality = current
            .switch
            .take()
            .map_or(current.title.context.quality, |switch| switch.old_quality);
        current.use_quality(old_quality);
        let same = current
            .source
            .as_ref()
            .is_some_and(|source| source.candidate.stream_id == candidate.stream_id);
        if !same {
            current.switch = Some(Switch {
                target: Target::Stream,
                old_quality,
                tried: HashSet::new(),
                testing: None,
                task: None,
            });
            self.test_for_switch(candidate);
        }
        Publish::Now
    }

    /// Looks for the next source to test for a quality change.
    fn advance_switch(&mut self) -> Publish {
        let torrents = self.plays_torrents();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let Some(switch) = &current.switch else {
            return Publish::Now;
        };
        let wanted = &current.title.context;
        let snapshot = current.sources.borrow();
        if switch.testing.is_some() || snapshot.quality != wanted.quality {
            return Publish::Now;
        }
        let playing = current.source.as_ref().map(|s| &s.candidate.stream_id);
        let failed = |id: &String| current.failures.iter().any(|f| f.stream_id == *id);
        let next = snapshot.streams.iter().find(|r| {
            let id = &r.candidate.stream_id;
            startable(r, torrents)
                && !switch.tried.contains(id)
                && !failed(id)
                && (wanted.quality == Quality::Auto
                    || wanted
                        .quality
                        .is_met_by(r.candidate.facts.resolution, wanted.display_height))
        });
        let any = |status| snapshot.addons.iter().any(|a| a.status == status);
        match next {
            Some(next) if Some(&next.candidate.stream_id) == playing => {
                drop(snapshot);
                current.switch = None;
            }
            Some(next) if switch.tried.len() < MAX_SWITCH_TESTS => {
                let candidate = next.candidate.clone();
                drop(snapshot);
                self.test_for_switch(candidate);
            }
            None if any(AddonStatus::Waiting) => {}
            None if any(AddonStatus::Skipped) => current.title.session.load_remaining(),
            _ => {
                let notice = if switch.tried.is_empty() {
                    "No source at this quality."
                } else {
                    "No source at this quality worked. Playback stayed on the previous source."
                };
                let old_quality = switch.old_quality;
                drop(snapshot);
                current.notice = Some(notice.to_owned());
                current.switch = None;
                current.use_quality(old_quality);
            }
        }
        Publish::Now
    }

    /// Gets a new source ready while the old one keeps playing.
    fn test_for_switch(&mut self, candidate: Candidate) {
        let Some(current) = &mut self.current else {
            return;
        };
        let Some(switch) = &mut current.switch else {
            return;
        };
        let stream_id = candidate.stream_id.clone();
        if let (Some(request), Some(torrents)) =
            (torrent_request(&candidate), self.torrents.clone())
        {
            let preparer = &current.title.preparer;
            let opening = preparer.open_torrent(&stream_id, request, torrents);
            switch.task = Some(AbortOnDrop(current.tasks.spawn(async move {
                let opened = timeout(TORRENT_LIMIT, opening).await;
                let opened = opened.unwrap_or(Err(FailReason::TimedOut));
                Done::SwitchReady(stream_id, opened.map(Some))
            })));
        } else {
            let test = current.title.preparer.test(&stream_id);
            switch.task = Some(AbortOnDrop(current.tasks.spawn(async move {
                Done::SwitchReady(stream_id, test.await.map(|()| None))
            })));
        }
        switch.testing = Some(candidate);
    }

    fn switch_ready(
        &mut self,
        stream_id: &str,
        result: Result<Option<Arc<dyn OpenTorrent>>, FailReason>,
    ) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        // A result for an earlier choice no longer matters.
        let Some(mut switch) = current
            .switch
            .take_if(|s| s.testing.as_ref().is_some_and(|c| c.stream_id == stream_id))
        else {
            return Publish::No;
        };
        let Some(candidate) = switch.testing.take() else {
            return Publish::No;
        };
        match result {
            Ok(torrent) => {
                let chosen = matches!(switch.target, Target::Stream);
                // Kept until the player has the new one, which it would wait for otherwise.
                let old = current.source.take();
                current.previous = old.as_ref().map(|source| Previous {
                    candidate: source.candidate.clone(),
                    quality: switch.old_quality,
                    chosen: current.chosen,
                });
                if let Some(previous) = &current.previous {
                    // It did nothing wrong, so it may be used again.
                    current.tried.remove(&previous.candidate.stream_id);
                }
                current.chosen = chosen;
                current.attempt = 0;
                current.pressed = Instant::now();
                current.starting_as = PlaybackPhase::Switching;
                let publish = self.start(candidate, torrent);
                drop(old);
                publish
            }
            Err(reason) if matches!(switch.target, Target::Stream) => {
                current.notice = Some(format!("{reason} Playback stayed on the previous source."));
                Publish::Now
            }
            Err(_) => {
                switch.tried.insert(candidate.stream_id);
                current.switch = Some(switch);
                self.advance_switch()
            }
        }
    }

    fn give_up(&mut self) -> Publish {
        if let Some(current) = &mut self.current {
            current.stage = Stage::Failed;
        }
        Publish::Now
    }

    /// Someone who pauses does not wait, and starts waiting anew afterwards.
    fn watch_waiting(&mut self) {
        if let Some(current) = &mut self.current {
            let waits = matches!(current.stage, Stage::Playing)
                && (current.buffering || current.seeking)
                && !self.paused;
            current.lost_at = match current.lost_at {
                _ if !waits => None,
                None => Some(Instant::now() + STALL_LIMIT),
                known => known,
            };
        }
    }

    /// During the credits it runs only while they do.
    fn hold_countdown(&mut self) {
        let paused = self.paused;
        let Some(current) = &mut self.current else {
            return;
        };
        let runs = match current.stage {
            Stage::Ended => true,
            Stage::Playing => {
                let waits = current.buffering || current.seeking || current.switch.is_some();
                !paused && !waits
            }
            _ => false,
        };
        if let Some(countdown) = current.next.as_mut().and_then(|n| n.countdown.as_mut()) {
            match countdown.held {
                None if !runs => countdown.held = Some(countdown.left()),
                Some(left) if runs => *countdown = Countdown::new(left),
                _ => {}
            }
        }
    }

    fn time_up(&mut self) -> Publish {
        let now = Instant::now();
        let torrents = self.plays_torrents();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let countdown = current.next.as_mut().and_then(|n| n.countdown.as_mut());
        if let Some(countdown) = countdown.filter(|c| c.held.is_none() && c.step_at <= now) {
            if countdown.play_at <= now {
                return self.play_next();
            }
            countdown.step_at += COUNTDOWN_STEP;
            return Publish::Now;
        }
        match &mut current.stage {
            Stage::Choosing { settle_for_less_at } => {
                *settle_for_less_at = None;
                self.choose()
            }
            Stage::Starting { give_up_at, .. } if *give_up_at <= now => {
                self.source_failed(FailReason::TimedOut)
            }
            Stage::Starting {
                prepare_next_at, ..
            } => {
                *prepare_next_at = None;
                if !current.chosen
                    && current.attempt < MAX_ATTEMPTS
                    && let Some(next) = current.next_candidate(torrents)
                {
                    // The result reaches the ranking through the session.
                    let test = current.title.preparer.test(&next.stream_id);
                    current.tasks.spawn(async move {
                        let _ = test.await;
                        Done::Tested
                    });
                }
                Publish::No
            }
            Stage::Playing if current.show_seek_at.is_some_and(|at| at <= now) => {
                current.show_seek_at = None;
                Publish::Now
            }
            Stage::Playing => {
                current.buffering = false;
                current.seeking = false;
                current.show_seek_at = None;
                self.lost(FailReason::Stalled)
            }
            _ => Publish::No,
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        let current = self.current.as_ref();
        PlaybackSnapshot {
            session_id: current.map(|c| c.session_id.clone()),
            revision: self.revision,
            phase: current.map_or(PlaybackPhase::Idle, |c| c.phase(self.paused)),
            paused: current.is_some() && self.paused,
            stream_id: current
                .and_then(|c| c.source.as_ref())
                .map(|source| source.candidate.stream_id.clone()),
            attempt: current.map_or(0, |c| c.attempt),
            max_attempts: MAX_ATTEMPTS,
            position_ms: current.map_or(0, |c| millis(c.position)),
            duration_ms: current.and_then(|c| c.duration).map(millis),
            buffered_ms: current.map_or(0, |c| millis(c.buffered_until)),
            buffering_percent: current.and_then(|c| c.buffering_percent),
            volume: self.volume,
            muted: self.muted,
            speed: self.speed,
            subtitle_delay: self.subtitle_delay,
            subtitle_scale: self.subtitle_scale,
            tracks: current.map_or(Vec::new(), |c| c.tracks.clone()),
            chosen_subtitles: current.and_then(|c| c.chosen_tracks.subtitle.clone()),
            failures: current.map_or(Vec::new(), |c| c.failures.clone()),
            offered_stream_id: current
                .filter(|c| matches!(c.stage, Stage::Failed))
                .and_then(|c| c.offered(self.plays_torrents()))
                .map(|candidate| candidate.stream_id),
            chosen_by_user: current.is_some_and(|c| c.chosen),
            timing: current.map(|c| c.timing.clone()),
            quality: current.map_or(Quality::Auto, |c| c.title.context.quality),
            qualities: current.map_or(Vec::new(), |c| {
                let ranked = &c.sources.borrow().streams;
                quality_options(ranked, &c.title.context, self.plays_torrents())
            }),
            notice: current.and_then(|c| c.notice.clone()),
            torrent: current.filter(|c| c.uses_torrent()).map(|c| c.activity),
            torrent_notice: current
                .and_then(|c| c.asking.as_ref())
                .map(|asking| TorrentNotice {
                    stream_id: match asking {
                        Asking::Picked(candidate) => Some(candidate.stream_id.clone()),
                        Asking::OnlyTorrents => None,
                    },
                }),
            next: current
                .and_then(|c| c.next.as_ref())
                .map(|next| NextEpisode {
                    video_id: next.video.id.clone(),
                    label: video_label(&next.video),
                    offered: next.in_credits
                        && !next.refused
                        && current.is_some_and(|c| matches!(c.stage, Stage::Playing)),
                    starts_in_ms: next
                        .countdown
                        .as_ref()
                        .map(|countdown| millis(countdown.left().as_secs_f64())),
                }),
        }
    }
}

impl OpenTitle {
    fn set_filters(&mut self, filters: Filters) {
        self.context.filters = filters;
        self.session.set_context(self.context.clone());
    }
}

impl Current {
    fn deadline(&self) -> Option<Instant> {
        match self.stage {
            Stage::Choosing { settle_for_less_at } => settle_for_less_at,
            Stage::Starting {
                give_up_at,
                prepare_next_at,
            } => Some(prepare_next_at.map_or(give_up_at, |at| at.min(give_up_at))),
            Stage::Ended => self.next_step(),
            Stage::Playing => [self.lost_at, self.show_seek_at, self.next_step()]
                .into_iter()
                .flatten()
                .min(),
            Stage::Failed => None,
        }
    }

    /// When the countdown needs attention, if it runs.
    fn next_step(&self) -> Option<Instant> {
        let countdown = self.next.as_ref()?.countdown.as_ref()?;
        countdown.held.is_none().then_some(countdown.step_at)
    }

    fn load_id(&self) -> Option<u64> {
        self.source.as_ref()?.load_id
    }

    fn set_series(&mut self, series: Series) {
        let current_id = self.sources.borrow().video_id.clone();
        self.next = next_video(&series.videos, &current_id, &series.today).map(|video| Next {
            video: video.clone(),
            title: None,
            in_credits: false,
            refused: false,
            countdown: None,
        });
        self.series = Some(series);
    }

    /// Collects the next episode's sources near the end of this one, then tests the best.
    fn get_next_ready(&mut self) {
        let Some(left) = self.duration.map(|duration| duration - self.position) else {
            return;
        };
        if left <= LOAD_NEXT_BEFORE_END {
            self.open_next();
        }
        if self
            .credits_at()
            .is_some_and(|at| self.position >= at - TEST_NEXT_BEFORE)
        {
            self.open_next();
            self.test_next();
        }
    }

    fn credits_at(&self) -> Option<f64> {
        let duration = self.duration.filter(|all| *all >= PLACEHOLDER_UNDER)?;
        Some(credits_at(duration, &self.chapters))
    }

    /// Offers the next episode once the credits begin. Returns whether that changed.
    fn meet_credits(&mut self, autoplay: Autoplay) -> bool {
        let in_credits = self.credits_at().is_some_and(|at| self.position >= at);
        let Some(next) = &mut self.next else {
            return false;
        };
        if next.in_credits == in_credits {
            return false;
        }
        next.in_credits = in_credits;
        if !in_credits {
            next.countdown = None;
        } else if autoplay == Autoplay::DuringCredits && !next.refused {
            self.start_countdown();
        }
        true
    }

    fn open_next(&mut self) {
        let context = self.next_context();
        if let (Some(series), Some(next)) = (&self.series, &mut self.next)
            && next.title.is_none()
        {
            next.title = Some(series.opener.open(&next.video.id, context));
        }
    }

    fn test_next(&mut self) {
        if let Some(title) = self.next.as_mut().and_then(|next| next.title.as_mut()) {
            title.preparer.begin();
        }
    }

    /// The same quality, and preferably the same kind of source.
    fn next_context(&self) -> RankContext {
        let follow = self.source.as_ref().map(|source| Follow {
            binge_group: source.candidate.stream.binge_group.clone(),
            install_ids: source.candidate.install_ids.clone(),
        });
        RankContext {
            follow,
            ..self.title.context.clone()
        }
    }

    fn is_torrent(&self) -> bool {
        self.source
            .as_ref()
            .is_some_and(|s| is_torrent(&s.candidate))
    }

    /// Whether a torrent opens or plays.
    fn uses_torrent(&self) -> bool {
        self.is_torrent() && matches!(self.stage, Stage::Starting { .. } | Stage::Playing)
    }

    /// The film is over. Watching it again opens it again.
    fn end(&mut self, autoplay: bool) {
        self.stage = Stage::Ended;
        if let Some(source) = &mut self.source {
            source.torrent = None;
        }
        if autoplay {
            self.start_countdown();
        }
    }

    fn start_countdown(&mut self) {
        self.open_next();
        self.test_next();
        if let Some(next) = &mut self.next {
            next.countdown
                .get_or_insert_with(|| Countdown::new(COUNTDOWN));
        }
    }

    fn ended_early(&self) -> bool {
        self.duration
            .is_some_and(|duration| duration - self.position > END_TOLERANCE)
    }

    /// Whether the file ends before the place where it had to begin, or right after it. mpv
    /// shows a picture then all the same, and reports the end.
    fn is_too_short(&self) -> bool {
        // The same file, opened again after its connection broke close to the end, is fine.
        self.began_at > 0.0
            && self.stopped_near_end_at.is_none()
            && self
                .duration
                .is_some_and(|all| all > 0.0 && all <= self.began_at + 1.0)
    }

    fn use_quality(&mut self, quality: Quality) {
        if self.title.context.quality != quality {
            self.title.context.quality = quality;
            self.title.session.set_context(self.title.context.clone());
        }
    }

    fn since_pressed(&self) -> u32 {
        u32::try_from(self.pressed.elapsed().as_millis()).unwrap_or(u32::MAX)
    }

    /// What to suggest after giving up. Once everything has failed, the best source again:
    /// the user's own connection may have been the cause.
    fn offered(&self, torrents: bool) -> Option<Candidate> {
        self.next_candidate(torrents).or_else(|| {
            let snapshot = self.sources.borrow();
            next_candidate(&snapshot.streams, &HashSet::new(), torrents)
                .map(|r| r.candidate.clone())
        })
    }

    /// Whether the file stopped where it stopped before, so there is nothing after this
    /// point although it claims to be longer.
    fn ends_here(&self) -> bool {
        self.stopped_near_end_at
            .is_some_and(|at| (self.position - at).abs() < SAME_PLACE)
    }

    fn next_candidate(&self, torrents: bool) -> Option<Candidate> {
        let snapshot = self.sources.borrow();
        next_candidate(&snapshot.streams, &self.tried, torrents).map(|r| r.candidate.clone())
    }

    fn phase(&self, paused: bool) -> PlaybackPhase {
        match self.stage {
            Stage::Choosing { .. } if self.starting_as == PlaybackPhase::Opening => {
                PlaybackPhase::Choosing
            }
            Stage::Choosing { .. } | Stage::Starting { .. } => self.starting_as,
            Stage::Playing if self.switch.is_some() => PlaybackPhase::Switching,
            Stage::Playing if paused => PlaybackPhase::Paused,
            Stage::Playing if self.buffering || (self.seeking && self.show_seek_at.is_none()) => {
                PlaybackPhase::Buffering
            }
            Stage::Playing => PlaybackPhase::Playing,
            Stage::Failed => PlaybackPhase::Failed,
            Stage::Ended => PlaybackPhase::Ended,
        }
    }
}

fn find<'a>(streams: &'a [Ranked], stream_id: &str) -> Option<&'a Candidate> {
    streams
        .iter()
        .map(|r| &r.candidate)
        .find(|candidate| candidate.stream_id == stream_id)
}

fn load_id(event: &PlayerEvent) -> Option<u64> {
    match event {
        PlayerEvent::Opened { load_id }
        | PlayerEvent::FirstFrame { load_id }
        | PlayerEvent::Position { load_id, .. }
        | PlayerEvent::Duration { load_id, .. }
        | PlayerEvent::Buffering { load_id, .. }
        | PlayerEvent::Seeking { load_id, .. }
        | PlayerEvent::BufferingPercent { load_id, .. }
        | PlayerEvent::Buffered { load_id, .. }
        | PlayerEvent::Tracks { load_id, .. }
        | PlayerEvent::Chapters { load_id, .. }
        | PlayerEvent::Ended { load_id }
        | PlayerEvent::Failed { load_id, .. } => Some(*load_id),
        PlayerEvent::Paused { .. }
        | PlayerEvent::Volume { .. }
        | PlayerEvent::Muted { .. }
        | PlayerEvent::Speed { .. } => None,
    }
}

fn millis(seconds: f64) -> u64 {
    // Out-of-range and undefined values become the nearest whole number or zero.
    (seconds * 1000.0) as u64
}

async fn next_done(tasks: Option<&mut JoinSet<Done>>) -> Done {
    if let Some(tasks) = tasks {
        while let Some(done) = tasks.join_next().await {
            if let Ok(done) = done {
                return done;
            }
        }
    }
    pending().await
}

async fn changed(sources: Option<&mut watch::Receiver<SessionSnapshot>>) {
    if let Some(sources) = sources
        && sources.changed().await.is_ok()
    {
        return;
    }
    pending().await
}

async fn reached(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => sleep_until(deadline).await,
        None => pending().await,
    }
}
