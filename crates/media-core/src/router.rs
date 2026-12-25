//! Asks every stream addon at once and publishes results as they arrive.
//!
//! One task owns each session. Every change produces a complete snapshot, so a reader
//! that misses some still sees the current state.

use std::{
    collections::{HashMap, hash_map::RandomState},
    hash::BuildHasher,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde::Serialize;
use tokio::{
    sync::{mpsc, watch},
    task::{AbortHandle, Id, JoinSet},
    time::{Instant, timeout},
};

use crate::{
    history::StartHistory,
    model::{RawStream, StreamSource, parse_streams},
    ranking::{Candidate, Probe, Quality, RankContext, Ranked, rank},
    registry::{InstalledAddon, Tier},
    stream_text::read_facts,
    transport::{Request, Transport, TransportError},
};

const REUSE_FOR: Duration = Duration::from_secs(120);
/// Backup addons are dropped once Primary ones supply this many good sources.
const ENOUGH: usize = 3;

pub struct RouterAddon {
    pub addon: InstalledAddon,
    pub transport: Arc<dyn Transport>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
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

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AddonProgress {
    pub install_id: String,
    pub name: String,
    pub status: AddonStatus,
    pub count: usize,
    pub elapsed_ms: Option<u64>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Fetching,
    /// Good sources are ready; some addons are still working or were skipped.
    Enough,
    Complete,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SessionSnapshot {
    pub session_id: String,
    pub revision: u64,
    pub video_id: String,
    pub phase: Phase,
    /// The quality this order was made for.
    pub quality: Quality,
    pub addons: Vec<AddonProgress>,
    /// Best first, with hidden sources at the end.
    pub streams: Vec<Ranked>,
    pub hidden_count: usize,
    /// The source the app would start by itself.
    pub picked: Option<String>,
}

type CacheKey = (String, String, String);

#[derive(Default)]
struct Cache(Mutex<HashMap<CacheKey, (Instant, Vec<RawStream>)>>);

impl Cache {
    fn get(&self, key: &CacheKey) -> Option<Vec<RawStream>> {
        let entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let (expires, streams) = entries.get(key)?;
        (Instant::now() < *expires).then(|| streams.clone())
    }

    fn put(&self, key: CacheKey, streams: Vec<RawStream>, lifetime: Duration) {
        let now = Instant::now();
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        entries.retain(|_, (expires, _)| *expires > now);
        entries.insert(key, (now + lifetime, streams));
    }
}

/// Opens stream sessions, reusing recent results between them.
#[derive(Default)]
pub struct StreamRouter {
    cache: Arc<Cache>,
    history: Option<StartHistory>,
}

enum Command {
    LoadRemaining,
    ForgetStarts,
    Retry(String),
    SetContext(Box<RankContext>),
    SetProbe(String, Probe, Option<u32>),
}

/// The sources for one video. Dropping it cancels every request still running.
pub struct StreamSession {
    commands: mpsc::UnboundedSender<Command>,
    updates: watch::Receiver<SessionSnapshot>,
}

impl StreamRouter {
    pub fn new() -> StreamRouter {
        StreamRouter::default()
    }

    /// Also estimates start times from earlier ones.
    pub fn with_history(history: StartHistory) -> StreamRouter {
        StreamRouter {
            history: Some(history),
            ..StreamRouter::default()
        }
    }

    /// Must be called inside a Tokio runtime. The addon list is fixed from here on, so
    /// later changes to installed addons affect only new sessions.
    pub fn open(
        &self,
        kind: &str,
        video_id: &str,
        addons: Vec<RouterAddon>,
        ctx: RankContext,
    ) -> StreamSession {
        let slots = addons
            .into_iter()
            .filter(|a| a.addon.enabled)
            .map(|a| Slot::new(a, kind, video_id))
            .collect();
        self.start(Request::new("stream", kind, video_id), slots, ctx)
    }

    /// For a video that brings its own sources, so that no addon is asked for more.
    pub fn open_fixed(
        &self,
        video_id: &str,
        addon: RouterAddon,
        streams: Vec<RawStream>,
        ctx: RankContext,
    ) -> StreamSession {
        let mut slot = Slot::new(addon, "", video_id);
        slot.finish(Ok(streams));
        slot.is_fixed = true;
        self.start(Request::new("stream", "", video_id), vec![slot], ctx)
    }

    fn start(&self, request: Request, slots: Vec<Slot>, ctx: RankContext) -> StreamSession {
        let mut worker = Worker {
            session_id: uuid::Uuid::new_v4().to_string(),
            revision: 0,
            request,
            slots,
            ctx,
            ids: RandomState::new(),
            cache: self.cache.clone(),
            history: self.history.clone(),
            past_starts: HashMap::new(),
            probes: HashMap::new(),
            tasks: JoinSet::new(),
            may_skip: true,
            enough: false,
        };
        for index in 0..worker.slots.len() {
            worker.start(index, true);
        }
        let (updates_in, updates) = watch::channel(worker.snapshot());
        let (commands, commands_out) = mpsc::unbounded_channel();
        tokio::spawn(worker.run(commands_out, updates_in));
        StreamSession { commands, updates }
    }
}

impl StreamSession {
    pub fn updates(&self) -> watch::Receiver<SessionSnapshot> {
        self.updates.clone()
    }

    /// Asks the addons that were skipped, and skips no more in this session.
    pub fn load_remaining(&self) {
        self.send(Command::LoadRemaining);
    }

    pub fn retry(&self, install_id: &str) {
        self.send(Command::Retry(install_id.to_owned()));
    }

    /// Filters and orders again without asking any addon.
    pub fn set_context(&self, ctx: RankContext) {
        self.send(Command::SetContext(Box::new(ctx)));
    }

    /// Must be called once the history has been cleared.
    pub fn forget_starts(&self) {
        self.send(Command::ForgetStarts);
    }

    pub(crate) fn set_probe(&self, stream_id: &str, probe: Probe, peers: Option<u32>) {
        self.send(Command::SetProbe(stream_id.to_owned(), probe, peers));
    }

    fn send(&self, command: Command) {
        // The worker outlives the session, so this fails only while shutting down.
        let _ = self.commands.send(command);
    }
}

struct Slot {
    addon: InstalledAddon,
    transport: Arc<dyn Transport>,
    status: AddonStatus,
    streams: Vec<RawStream>,
    started: Instant,
    elapsed: Option<Duration>,
    message: Option<String>,
    task: Option<AbortHandle>,
    /// The user asked for this addon again, so it is not skipped.
    wanted: bool,
    /// The sources came with the video and cannot be asked for again.
    is_fixed: bool,
}

impl Slot {
    fn new(RouterAddon { addon, transport }: RouterAddon, kind: &str, video_id: &str) -> Slot {
        let handles = addon.manifest.handles("stream", kind, video_id);
        Slot {
            addon,
            transport,
            status: if handles {
                AddonStatus::Waiting
            } else {
                AddonStatus::Unsupported
            },
            streams: Vec::new(),
            started: Instant::now(),
            elapsed: None,
            message: None,
            task: None,
            wanted: false,
            is_fixed: false,
        }
    }

    fn finish(&mut self, result: Result<Vec<RawStream>, TransportError>) {
        self.task = None;
        self.elapsed = Some(self.started.elapsed());
        match result {
            Ok(streams) => {
                self.status = if streams.is_empty() {
                    AddonStatus::Empty
                } else {
                    AddonStatus::Done
                };
                self.streams = streams;
            }
            Err(error) => {
                self.status = if error == TransportError::Timeout {
                    AddonStatus::Timeout
                } else {
                    AddonStatus::Error
                };
                self.message = Some(error.to_string());
            }
        }
    }

    fn progress(&self) -> AddonProgress {
        AddonProgress {
            install_id: self.addon.install_id.clone(),
            name: self.addon.manifest.name.clone(),
            status: self.status,
            count: self.streams.len(),
            elapsed_ms: self
                .elapsed
                .map(|time| u64::try_from(time.as_millis()).unwrap_or(u64::MAX)),
            message: self.message.clone(),
        }
    }
}

type FetchResult = Result<(Vec<RawStream>, Option<Duration>), TransportError>;

struct Worker {
    session_id: String,
    revision: u64,
    request: Request,
    slots: Vec<Slot>,
    ctx: RankContext,
    /// Randomly keyed, so stream IDs reveal nothing about the address behind them.
    ids: RandomState,
    cache: Arc<Cache>,
    history: Option<StartHistory>,
    /// Looked up once per addon and host.
    past_starts: HashMap<(String, String), Option<u32>>,
    /// With how many people have it, for torrents.
    probes: HashMap<String, (Probe, Option<u32>)>,
    tasks: JoinSet<FetchResult>,
    may_skip: bool,
    enough: bool,
}

impl Worker {
    async fn run(
        mut self,
        mut commands: mpsc::UnboundedReceiver<Command>,
        updates: watch::Sender<SessionSnapshot>,
    ) {
        loop {
            tokio::select! {
                command = commands.recv() => match command {
                    // The session was dropped; dropping the tasks cancels them.
                    None => return,
                    Some(command) => self.handle(command),
                },
                Some(ended) = self.tasks.join_next_with_id() => match ended {
                    Ok((task, result)) => self.receive(task, result),
                    Err(error) if error.is_cancelled() => continue,
                    Err(error) => self.receive(error.id(), Err(TransportError::BadResponse)),
                },
            }
            self.revision += 1;
            updates.send_replace(self.snapshot());
        }
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::LoadRemaining => {
                self.may_skip = false;
                self.start_skipped();
            }
            Command::Retry(install_id) => {
                let index = self.slots.iter().position(|slot| {
                    slot.addon.install_id == install_id && slot.status != AddonStatus::Unsupported
                });
                if let Some(index) = index {
                    self.slots[index].wanted = true;
                    self.start(index, false);
                }
            }
            Command::SetProbe(stream_id, probe, peers) => {
                self.probes.insert(stream_id, (probe, peers));
            }
            Command::ForgetStarts => self.past_starts.clear(),
            Command::SetContext(ctx) => {
                self.ctx = *ctx;
                // What was enough for one quality may not be for another.
                let candidates = self.candidates();
                self.enough = self.has_enough(&rank(candidates, &self.ctx));
                if !self.enough {
                    self.start_skipped();
                }
            }
        }
    }

    fn start_skipped(&mut self) {
        for index in 0..self.slots.len() {
            if self.slots[index].status == AddonStatus::Skipped {
                self.start(index, true);
            }
        }
    }

    fn start(&mut self, index: usize, reuse: bool) {
        let key = self.cache_key(index);
        let slot = &mut self.slots[index];
        if slot.status == AddonStatus::Unsupported || slot.is_fixed {
            return;
        }
        if let Some(task) = slot.task.take() {
            task.abort();
        }
        slot.status = AddonStatus::Waiting;
        slot.streams.clear();
        slot.elapsed = None;
        slot.message = None;
        slot.started = Instant::now();
        if reuse && let Some(streams) = self.cache.get(&key) {
            slot.finish(Ok(streams));
            return;
        }
        let transport = slot.transport.clone();
        let limit = slot.addon.timeout;
        let request = self.request.clone();
        slot.task = Some(self.tasks.spawn(async move {
            let reply = timeout(limit, transport.get(&request))
                .await
                .map_err(|_| TransportError::Timeout)??;
            Ok((parse_streams(&reply.body)?, reply.max_age))
        }));
    }

    fn receive(&mut self, task: Id, result: FetchResult) {
        // A task that was replaced or skipped no longer belongs to any slot.
        let index = self
            .slots
            .iter()
            .position(|slot| slot.task.as_ref().is_some_and(|t| t.id() == task));
        let Some(index) = index else { return };
        let result = result.map(|(streams, max_age)| {
            let lifetime = max_age.map_or(REUSE_FOR, |age| age.min(REUSE_FOR));
            if !lifetime.is_zero() {
                self.cache
                    .put(self.cache_key(index), streams.clone(), lifetime);
            }
            streams
        });
        self.slots[index].finish(result);
    }

    fn cache_key(&self, index: usize) -> CacheKey {
        (
            self.slots[index].addon.install_id.clone(),
            self.request.kind.clone(),
            self.request.id.clone(),
        )
    }

    fn snapshot(&mut self) -> SessionSnapshot {
        let streams = rank(self.candidates(), &self.ctx);
        self.enough = self.enough || self.has_enough(&streams);
        if self.enough && self.may_skip {
            self.skip_backups();
        }
        let has = |status| self.slots.iter().any(|slot| slot.status == status);
        SessionSnapshot {
            session_id: self.session_id.clone(),
            revision: self.revision,
            video_id: self.request.id.clone(),
            quality: self.ctx.quality,
            phase: match (
                has(AddonStatus::Waiting) || has(AddonStatus::Skipped),
                self.enough,
            ) {
                (false, _) => Phase::Complete,
                (true, true) => Phase::Enough,
                (true, false) => Phase::Fetching,
            },
            addons: self.slots.iter().map(Slot::progress).collect(),
            hidden_count: streams.iter().filter(|r| r.hidden_by.is_some()).count(),
            picked: streams
                .iter()
                .find(|r| r.is_candidate())
                // A link that took too long to answer may still work, and the player waits longer.
                .or_else(|| streams.iter().find(|r| r.playable && r.hidden_by.is_none()))
                .map(|r| r.candidate.stream_id.clone()),
            streams,
        }
    }

    fn has_enough(&self, streams: &[Ranked]) -> bool {
        let good: Vec<&Ranked> = streams
            .iter()
            .filter(|r| {
                r.is_candidate()
                    && r.candidate.probe != Probe::NoAnswer
                    && r.candidate.tier == Tier::Primary
                    && self
                        .ctx
                        .quality
                        .is_met_by(r.candidate.facts.resolution, self.ctx.display_height)
            })
            .collect();
        good.len() >= ENOUGH && good.iter().any(|r| r.is_fast())
    }

    fn skip_backups(&mut self) {
        for slot in &mut self.slots {
            if slot.addon.tier == Tier::Backup
                && slot.status == AddonStatus::Waiting
                && !slot.wanted
            {
                if let Some(task) = slot.task.take() {
                    task.abort();
                }
                slot.status = AddonStatus::Skipped;
            }
        }
    }

    /// Merges sources offered by several addons, keeping the best-placed addon's text.
    fn candidates(&mut self) -> Vec<Candidate> {
        let mut slots: Vec<&Slot> = self.slots.iter().collect();
        slots.sort_by_key(|slot| (slot.addon.tier, slot.addon.order));

        let mut candidates: Vec<Candidate> = Vec::new();
        let mut places: HashMap<String, usize> = HashMap::new();
        for slot in slots {
            let addon = &slot.addon;
            for (number, stream) in slot.streams.iter().enumerate() {
                let identity = identity(stream, &addon.install_id, number);
                if let Some(&place) = places.get(&identity) {
                    let known: &mut Candidate = &mut candidates[place];
                    known.allow_probe |= addon.allow_probe;
                    if !known.install_ids.contains(&addon.install_id) {
                        known.install_ids.push(addon.install_id.clone());
                        known.addon_names.push(addon.manifest.name.clone());
                    }
                    continue;
                }
                let stream_id = format!("{:016x}", self.ids.hash_one(&identity));
                let known = self.probes.get(&stream_id).copied();
                let (probe, peers) = known.unwrap_or_default();
                candidates.push(Candidate {
                    probe,
                    peers,
                    history_ms: self.history.as_ref().and_then(|history| {
                        let host = stream.source.host()?.to_owned();
                        *self
                            .past_starts
                            .entry((addon.install_id.clone(), host))
                            .or_insert_with_key(|(id, host)| history.expected_ms(id, host))
                    }),
                    allow_probe: addon.allow_probe,
                    stream_id,
                    stream: stream.clone(),
                    facts: read_facts(stream),
                    install_ids: vec![addon.install_id.clone()],
                    addon_names: vec![addon.manifest.name.clone()],
                    tier: addon.tier,
                    addon_order: addon.order,
                });
                places.insert(identity, candidates.len() - 1);
            }
        }
        candidates
    }
}

/// Two streams with the same identity play the same thing.
fn identity(stream: &RawStream, install_id: &str, number: usize) -> String {
    match &stream.source {
        StreamSource::Direct { url, .. } => format!("direct {url}"),
        StreamSource::Torrent {
            info_hash,
            file_idx,
            ..
        } => format!("torrent {info_hash} {file_idx:?}"),
        StreamSource::YouTube { id } => format!("youtube {id}"),
        StreamSource::External { url } => format!("external {url}"),
        StreamSource::Unsupported { .. } => format!("unsupported {install_id} {number}"),
    }
}
