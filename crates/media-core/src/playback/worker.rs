//! The task that owns playback state.

use std::{collections::HashSet, future::pending, sync::Arc, time::Duration};

use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::{Instant, sleep_until},
};
use url::Url;

use super::{
    Command, OpenTitle, PlaybackPhase, PlaybackSnapshot, StreamFailure,
    choose::{acceptable, next_candidate},
};
use crate::{
    history::{StartHistory, StartRecord, StartTiming},
    model::StreamSource,
    player::{FailReason, LoadRequest, Player, PlayerEvent, TorrentSource},
    ranking::{Candidate, Ranked},
    router::{AddonStatus, SessionSnapshot},
};

const WAIT_FOR_BETTER: Duration = Duration::from_millis(1500);
const PREPARE_NEXT_AFTER: Duration = Duration::from_secs(3);
const DIRECT_LIMIT: Duration = Duration::from_secs(6);
const TORRENT_LIMIT: Duration = Duration::from_secs(20);
const MAX_ATTEMPTS: u32 = 4;
const PLACEHOLDER_UNDER: f64 = 180.0;
const PLACEHOLDER_IF_RUNTIME_OVER: Duration = Duration::from_secs(15 * 60);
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
        history,
        current: None,
        paused: false,
        revision: 0,
    };
    let (updates_in, updates) = watch::channel(worker.snapshot());
    tokio::spawn(worker.run(commands, events, updates_in));
    updates
}

struct Worker {
    player: Arc<dyn Player>,
    torrents: Option<Arc<dyn TorrentSource>>,
    history: StartHistory,
    current: Option<Current>,
    paused: bool,
    revision: u64,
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
    /// Where the user asked to begin.
    begin: f64,
    /// Where playback is, or where the next source must start.
    position: f64,
    /// A seek made before the first picture.
    seek_when_shown: Option<f64>,
    duration: Option<f64>,
    buffering: bool,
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
}

enum Done {
    TorrentReady(Result<Url, FailReason>),
    Tested,
}

enum Input {
    Command(Command),
    Event(PlayerEvent),
    Task(Done),
    SourcesChanged,
    TimeUp,
}

/// Whether a change is worth telling the interface about right now.
#[derive(PartialEq)]
enum Publish {
    Now,
    /// Only the position moved.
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
        loop {
            let deadline = self.current.as_ref().and_then(Current::deadline);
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
            };
            let publish = match input {
                Input::Command(command) => self.obey(command),
                Input::Event(event) => self.react(event),
                Input::Task(done) => self.finish_task(done),
                Input::SourcesChanged => self.choose(),
                Input::TimeUp => self.time_up(),
            };
            let due = publish == Publish::Now
                || (publish == Publish::Soon && published.elapsed() >= POSITION_EVERY);
            if due {
                published = Instant::now();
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
            } => return self.play(*title, stream_id, start_seconds),
            Command::TryNext => return self.try_next(),
            Command::Stop => self.stop(),
            Command::SetPaused(paused) => self.set_paused(paused),
            Command::SeekTo(seconds) => self.seek_to(seconds.max(0.0)),
        }
        Publish::Now
    }

    fn play(&mut self, title: OpenTitle, stream_id: Option<String>, start_seconds: f64) -> Publish {
        self.stop();
        if self.paused {
            self.set_paused(false);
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
            begin: start_seconds.max(0.0),
            position: start_seconds.max(0.0),
            seek_when_shown: None,
            duration: None,
            buffering: false,
        });
        match (stream_id, picked) {
            (None, _) => self.choose(),
            (Some(_), Some(candidate)) => self.start(candidate),
            (Some(_), None) => self.give_up(),
        }
    }

    fn try_next(&mut self) -> Publish {
        let torrents = self.torrents.is_some();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        if !matches!(current.stage, Stage::Failed) {
            return Publish::No;
        }
        let Some(next) = current.next_candidate(torrents) else {
            return Publish::No;
        };
        current.chosen = false;
        current.attempt = 0;
        current.pressed = Instant::now();
        self.start(next)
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

    fn seek_to(&mut self, seconds: f64) {
        let Some(current) = &mut self.current else {
            return;
        };
        current.position = seconds;
        if matches!(current.stage, Stage::Starting { .. }) {
            current.seek_when_shown = Some(seconds);
        } else {
            // If this fails, the next position event corrects the interface.
            let _ = self.player.seek_to(seconds);
        }
    }

    /// Starts a source if it is time to.
    fn choose(&mut self) -> Publish {
        let torrents = self.torrents.is_some();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let Stage::Choosing { settle_for_less_at } = current.stage else {
            return Publish::No;
        };
        let best = {
            let snapshot = current.sources.borrow();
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
                    return self.give_up();
                }
            }
        };
        self.start(best)
    }

    fn start(&mut self, candidate: Candidate) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        let now = Instant::now();
        let is_torrent = matches!(candidate.stream.source, StreamSource::Torrent { .. });
        current.attempt += 1;
        current.tried.insert(candidate.stream_id.clone());
        current.duration = None;
        current.buffering = false;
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
        });
        self.load()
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
        if let StreamSource::Torrent {
            info_hash,
            file_idx,
            trackers,
        } = &source.candidate.stream.source
        {
            let Some(torrents) = self.torrents.clone() else {
                return self.source_failed(FailReason::TorrentUnavailable);
            };
            let (hash, file, trackers) = (info_hash.clone(), *file_idx, trackers.clone());
            current.tasks.spawn(async move {
                Done::TorrentReady(torrents.open(&hash, file, &trackers).await)
            });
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
        current.seek_when_shown = None;
        let loaded = self.player.load(&LoadRequest {
            url,
            headers,
            start_seconds: current.position,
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
            Done::TorrentReady(Ok(url)) => self.send_to_player(url, Vec::new()),
            Done::TorrentReady(Err(reason)) => self.source_failed(reason),
        }
    }

    fn react(&mut self, event: PlayerEvent) -> Publish {
        if let PlayerEvent::Paused { paused } = event {
            self.paused = paused;
            return Publish::Now;
        }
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
            PlayerEvent::Position { seconds, .. } => {
                current.position = seconds;
                Publish::Soon
            }
            PlayerEvent::Duration { seconds, .. } => {
                current.duration = Some(seconds);
                let long_title = current
                    .title
                    .runtime
                    .is_some_and(|runtime| runtime > PLACEHOLDER_IF_RUNTIME_OVER);
                if long_title && seconds > 0.0 && seconds < PLACEHOLDER_UNDER {
                    current.position = current.begin;
                    return self.source_failed(FailReason::Placeholder);
                }
                Publish::Now
            }
            PlayerEvent::Buffering { buffering, .. } => {
                current.buffering = buffering;
                Publish::Now
            }
            PlayerEvent::Ended { .. } if matches!(current.stage, Stage::Starting { .. }) => {
                self.source_failed(FailReason::NotVideo)
            }
            PlayerEvent::Ended { .. } => {
                current.stage = Stage::Ended;
                Publish::Now
            }
            PlayerEvent::Failed { reason, .. } => self.load_failed(reason),
            PlayerEvent::Paused { .. } => Publish::No,
        }
    }

    fn first_frame(&mut self) -> Publish {
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        current.timing.first_frame_ms = Some(current.since_pressed());
        current.stage = Stage::Playing;
        if let Some(seconds) = current.seek_when_shown.take() {
            current.position = seconds;
            let _ = self.player.seek_to(seconds);
        }
        let candidate = current.source.as_ref().map(|source| &source.candidate);
        if let Some(candidate) = candidate
            && let (Some(install_id), Some(host)) = (
                candidate.install_ids.first(),
                candidate.stream.source.host(),
            )
        {
            let record = StartRecord {
                install_id: install_id.clone(),
                host: host.to_owned(),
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

    /// The player could not open or continue the address it was given.
    fn load_failed(&mut self, reason: FailReason) -> Publish {
        if let Some(current) = &mut self.current
            && let Some(source) = &mut current.source
            && matches!(current.stage, Stage::Starting { .. })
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
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
        if let Some(source) = current.source.take() {
            current.failures.push(StreamFailure {
                stream_id: source.candidate.stream_id,
                message: reason.to_string(),
            });
            if source.load_id.is_some() {
                let _ = self.player.stop();
            }
        }
        current.tasks.abort_all();
        current.tasks = JoinSet::new();
        if current.chosen || current.attempt >= MAX_ATTEMPTS {
            return self.give_up();
        }
        current.stage = Stage::Choosing {
            settle_for_less_at: None,
        };
        self.choose()
    }

    fn give_up(&mut self) -> Publish {
        if let Some(current) = &mut self.current {
            current.stage = Stage::Failed;
        }
        Publish::Now
    }

    fn time_up(&mut self) -> Publish {
        let now = Instant::now();
        let torrents = self.torrents.is_some();
        let Some(current) = &mut self.current else {
            return Publish::No;
        };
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
            _ => Publish::No,
        }
    }

    fn snapshot(&self) -> PlaybackSnapshot {
        let current = self.current.as_ref();
        PlaybackSnapshot {
            session_id: current.map(|c| c.session_id.clone()),
            revision: self.revision,
            phase: current.map_or(PlaybackPhase::Idle, |c| c.phase(self.paused)),
            stream_id: current
                .and_then(|c| c.source.as_ref())
                .map(|source| source.candidate.stream_id.clone()),
            attempt: current.map_or(0, |c| c.attempt),
            max_attempts: MAX_ATTEMPTS,
            position_ms: current.map_or(0, |c| millis(c.position)),
            duration_ms: current.and_then(|c| c.duration).map(millis),
            failures: current.map_or(Vec::new(), |c| c.failures.clone()),
            offered_stream_id: current
                .filter(|c| matches!(c.stage, Stage::Failed))
                .and_then(|c| c.next_candidate(self.torrents.is_some()))
                .map(|candidate| candidate.stream_id),
            timing: current.map(|c| c.timing.clone()),
        }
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
            Stage::Playing | Stage::Failed | Stage::Ended => None,
        }
    }

    fn load_id(&self) -> Option<u64> {
        self.source.as_ref()?.load_id
    }

    fn since_pressed(&self) -> u32 {
        u32::try_from(self.pressed.elapsed().as_millis()).unwrap_or(u32::MAX)
    }

    fn next_candidate(&self, torrents: bool) -> Option<Candidate> {
        let snapshot = self.sources.borrow();
        next_candidate(&snapshot.streams, &self.tried, torrents).map(|r| r.candidate.clone())
    }

    fn phase(&self, paused: bool) -> PlaybackPhase {
        match self.stage {
            Stage::Choosing { .. } if self.attempt == 0 => PlaybackPhase::Choosing,
            Stage::Starting { .. } if self.attempt == 1 => PlaybackPhase::Opening,
            Stage::Choosing { .. } | Stage::Starting { .. } => PlaybackPhase::Fallback,
            Stage::Playing if paused => PlaybackPhase::Paused,
            Stage::Playing if self.buffering => PlaybackPhase::Buffering,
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
        | PlayerEvent::Ended { load_id }
        | PlayerEvent::Failed { load_id, .. } => Some(*load_id),
        PlayerEvent::Paused { .. } => None,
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
