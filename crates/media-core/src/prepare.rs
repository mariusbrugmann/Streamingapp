//! Tests the best sources while a title is open, so Play can use them at once.

use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    future::Future,
    pin::Pin,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use tokio::{
    sync::{oneshot, watch},
    task::{JoinHandle, JoinSet},
    time::{Instant, interval_at, sleep, timeout},
};
use url::Url;

use crate::{
    model::StreamSource,
    player::{FailReason, OpenTorrent, TorrentRequest, TorrentSource},
    probe::{ProbeOk, Prober},
    ranking::{Candidate, Probe, Ranked},
    router::{AddonStatus, StreamSession},
};

/// Titles left sooner than this cause no request.
const SETTLE: Duration = Duration::from_millis(400);
const REUSE_FOR: Duration = Duration::from_secs(120);
/// How many sources are tested unasked, and how many of them at once.
const LINKS: (usize, usize) = (12, 4);
const TORRENTS: (usize, usize) = (6, 2);
/// Tested torrents that wait for Play. Each keeps talking to others.
const MOST_READY: usize = 2;
/// A wrong choice costs more with torrents.
const WAIT_FOR_ADDONS: Duration = Duration::from_millis(1500);
const TORRENT_LIMIT: Duration = Duration::from_secs(4);
const TOO_MANY_REQUESTS: u16 = 429;
const LOOK_EVERY: Duration = Duration::from_secs(1);

type TestResult = Result<(), FailReason>;
type Opened = Result<Arc<dyn OpenTorrent>, FailReason>;

/// What to hand to the player.
#[derive(Clone, PartialEq)]
pub struct Prepared {
    pub url: Url,
    pub headers: Vec<(String, String)>,
    /// Whether this is where a recent test ended, rather than the addon's own link.
    pub from_probe: bool,
}

/// Dropping it stops all testing.
pub struct Preparer {
    shared: Arc<Shared>,
    leaders: Option<[JoinHandle<()>; 2]>,
}

impl Preparer {
    /// Starts testing the title's best sources by itself. Must be called inside a Tokio runtime.
    pub fn start(session: Arc<StreamSession>, prober: Arc<dyn Prober>, enabled: bool) -> Preparer {
        let mut preparer = Preparer::new(session, prober, enabled);
        preparer.begin();
        preparer
    }

    /// Tests nothing by itself until [`Preparer::begin`].
    pub fn new(session: Arc<StreamSession>, prober: Arc<dyn Prober>, enabled: bool) -> Preparer {
        let shared = Arc::new(Shared {
            session,
            prober,
            torrents: None,
            enabled,
            tests: Mutex::default(),
            tasks: Mutex::default(),
            busy: Mutex::default(),
            plays: AtomicBool::new(false),
        });
        Preparer {
            shared,
            leaders: None,
        }
    }

    /// Without this, torrents are not tested. Must be called first of all.
    pub fn with_torrents(mut self, torrents: Arc<dyn TorrentSource>) -> Preparer {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.torrents = Some(torrents);
        }
        self
    }

    /// Does nothing if testing has already begun. Must be called inside a Tokio runtime.
    pub fn begin(&mut self) {
        if self.leaders.is_none() {
            self.leaders = Some([
                tokio::spawn(test_links(self.shared.clone())),
                tokio::spawn(test_torrents(self.shared.clone())),
            ]);
        }
    }

    /// Tests one source, joining a test already running and reusing a recent success.
    /// Succeeds at once for sources that cannot or may not be tested.
    pub fn test(&self, stream_id: &str) -> impl Future<Output = TestResult> + Send + use<> {
        self.shared.test(stream_id, false)
    }

    /// Works for as long as the title is open, whoever holds the preparer.
    pub fn tester(&self) -> Tester {
        Tester(Arc::downgrade(&self.shared))
    }

    /// Opens a torrent to play it. A test of it that runs or has just ended is used, now without
    /// its time limit. Dropping the future gives up.
    pub fn open_torrent(
        &self,
        stream_id: &str,
        request: TorrentRequest,
        torrents: Arc<dyn TorrentSource>,
    ) -> impl Future<Output = Opened> + Send + use<> {
        self.shared.plays.store(true, Ordering::Relaxed);
        let test = match self.shared.tests().entry(stream_id.to_owned()) {
            Entry::Occupied(entry) if matches!(entry.get(), Test::Torrent { .. }) => {
                Some(entry.remove())
            }
            _ => None,
        };
        let (session, stream_id) = (self.shared.session.clone(), stream_id.to_owned());
        async move {
            let taken = match test {
                Some(Test::Torrent { claim, .. }) => {
                    let (hand_over, taken) = oneshot::channel();
                    let _ = claim.send(hand_over);
                    taken.await.ok()
                }
                _ => None,
            };
            let (opening, mut unfinished) = match taken {
                Some(Taken::Open(torrent)) if torrent.is_alive() => return Ok(torrent),
                Some(Taken::Opening(opening, unfinished)) => (opening, Some(unfinished)),
                Some(Taken::Open(_)) | None => (open(torrents, request), None),
            };
            let started = unfinished.as_ref().map_or(Instant::now(), |u| u.started);
            let opened = opening.await;
            if let Some(unfinished) = &mut unfinished {
                unfinished.finish(&opened);
            } else if let Ok(torrent) = &opened {
                let (probe, peers) = passed(started, &**torrent);
                session.set_probe(&stream_id, probe, peers);
            }
            opened
        }
    }

    /// For the player. `None` unless the source is a direct link.
    pub fn address(&self, stream_id: &str) -> Option<Prepared> {
        self.shared.plays.store(true, Ordering::Relaxed);
        let candidate = self.shared.find(stream_id)?;
        let StreamSource::Direct { url, headers } = candidate.stream.source else {
            return None;
        };
        if let Some(Test::Passed { at, ok }) = self.shared.tests().get(stream_id)
            && at.elapsed() < REUSE_FOR
        {
            return Some(Prepared {
                url: ok.resolved.clone(),
                headers: if ok.keeps_headers {
                    headers
                } else {
                    Vec::new()
                },
                from_probe: true,
            });
        }
        Some(Prepared {
            url,
            headers,
            from_probe: false,
        })
    }

    /// Goes back to the addon's own link, for when the tested address stopped working.
    pub fn forget(&self, stream_id: &str) {
        self.shared.tests().remove(stream_id);
    }
}

/// Tests what the user picks.
#[derive(Clone)]
pub struct Tester(Weak<Shared>);

impl Tester {
    /// It is tested although tests are off, or it was tested before. The session tells what comes
    /// of it. `None` when the title was closed.
    pub fn test(&self, stream_id: &str) -> Option<Result<(), FailReason>> {
        let shared = self.0.upgrade()?;
        Some(shared.start_test(stream_id, true).map(|_| ()))
    }
}

impl Drop for Preparer {
    fn drop(&mut self) {
        for leader in self.leaders.iter().flatten() {
            leader.abort();
        }
        self.shared.tasks().abort_all();
    }
}

enum Test {
    Running(watch::Receiver<Option<TestResult>>),
    Passed {
        at: Instant,
        ok: ProbeOk,
    },
    /// Runs, or keeps an opened torrent ready.
    Torrent {
        result: watch::Receiver<Option<TestResult>>,
        claim: oneshot::Sender<oneshot::Sender<Taken>>,
    },
}

type Opening = Pin<Box<dyn Future<Output = Opened> + Send>>;

/// What playback gets from a test.
enum Taken {
    Opening(Opening, Unfinished),
    Open(Arc<dyn OpenTorrent>),
}

fn open(torrents: Arc<dyn TorrentSource>, request: TorrentRequest) -> Opening {
    Box::pin(async move { torrents.open(&request).await })
}

fn passed(started: Instant, torrent: &dyn OpenTorrent) -> (Probe, Option<u32>) {
    let ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
    (Probe::Ok { ms }, Some(torrent.activity().peers))
}

/// A torrent test without a result. Nobody may be left thinking that it still runs.
struct Unfinished {
    session: Arc<StreamSession>,
    stream_id: String,
    started: Instant,
    peers: Option<u32>,
    /// What to say if it never ends.
    otherwise: Option<Probe>,
}

impl Unfinished {
    fn say(&mut self, probe: Probe) {
        self.otherwise = None;
        self.session.set_probe(&self.stream_id, probe, self.peers);
    }

    fn finish(&mut self, opened: &Opened) {
        let probe = match opened {
            Ok(torrent) => {
                let (probe, peers) = passed(self.started, &**torrent);
                self.peers = peers;
                probe
            }
            Err(FailReason::TimedOut | FailReason::ProxyFailed) => Probe::NoAnswer,
            Err(FailReason::TorrentsOff | FailReason::ProxyChanged) => Probe::None,
            Err(_) => Probe::Failed,
        };
        self.say(probe);
    }
}

impl Drop for Unfinished {
    fn drop(&mut self) {
        if let Some(probe) = self.otherwise {
            self.say(probe);
        }
    }
}

struct Shared {
    session: Arc<StreamSession>,
    prober: Arc<dyn Prober>,
    torrents: Option<Arc<dyn TorrentSource>>,
    enabled: bool,
    tests: Mutex<HashMap<String, Test>>,
    tasks: Mutex<JoinSet<()>>,
    /// Servers that asked for fewer requests.
    busy: Mutex<HashSet<String>>,
    /// Whether a source of this title was handed to the player.
    plays: AtomicBool,
}

impl Shared {
    fn tests(&self) -> MutexGuard<'_, HashMap<String, Test>> {
        self.tests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tasks(&self) -> MutexGuard<'_, JoinSet<()>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn busy(&self) -> MutexGuard<'_, HashSet<String>> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Lets go of tested torrents beyond the best ones.
    fn keep_the_best(&self) {
        let ranked: Vec<String> = {
            let updates = self.session.updates();
            let now = updates.borrow();
            let ids = now.streams.iter().map(|r| r.candidate.stream_id.clone());
            ids.collect()
        };
        let mut tests = self.tests();
        let is_ready = |id: &&String| {
            matches!(tests.get(*id), Some(Test::Torrent { result, .. })
                if result.borrow().is_some())
        };
        let others: Vec<_> = ranked.iter().filter(is_ready).skip(MOST_READY).collect();
        for id in others {
            tests.remove(id);
        }
    }

    fn find(&self, stream_id: &str) -> Option<Candidate> {
        self.look(|r| r.candidate.stream_id == stream_id)
            .map(|(candidate, _)| candidate)
    }

    /// The best source of which this is true, and whether it can be played now.
    fn look(&self, wanted: impl Fn(&Ranked) -> bool) -> Option<(Candidate, bool)> {
        let snapshot = self.session.updates();
        let snapshot = snapshot.borrow();
        let found = snapshot.streams.iter().find(|r| wanted(r))?;
        Some((found.candidate.clone(), found.playable))
    }

    /// Ends when the user turns torrents off.
    async fn turned_off(&self, stream_id: &str) {
        let mut updates = self.session.updates();
        while self
            .look(|r| r.candidate.stream_id == stream_id)
            .is_some_and(|(_, playable)| playable)
        {
            if updates.changed().await.is_err() {
                std::future::pending::<()>().await;
            }
        }
    }

    fn test(
        self: &Arc<Self>,
        stream_id: &str,
        by_hand: bool,
    ) -> impl Future<Output = TestResult> + Send + use<> {
        let running = self.start_test(stream_id, by_hand);
        async move {
            let Some(mut running) = running? else {
                return Ok(());
            };
            let result = running.wait_for(Option::is_some).await;
            // The test ends without a result only when the title was closed.
            result
                .ok()
                .and_then(|result| *result)
                .unwrap_or(Err(FailReason::Unknown))
        }
    }

    /// `None` when there is nothing to wait for.
    fn start_test(
        self: &Arc<Self>,
        stream_id: &str,
        by_hand: bool,
    ) -> Result<Option<watch::Receiver<Option<TestResult>>>, FailReason> {
        let Some((candidate, playable)) = self.look(|r| r.candidate.stream_id == stream_id) else {
            return Ok(None);
        };
        if !by_hand && !self.may_test(&candidate) {
            return Ok(None);
        }
        let mut tests = self.tests();
        match tests.get(stream_id) {
            Some(Test::Running(running)) => return Ok(Some(running.clone())),
            // Replacing a finished one lets go of its torrent.
            Some(Test::Torrent { result, .. }) if !by_hand || result.borrow().is_none() => {
                return Ok(Some(result.clone()));
            }
            Some(Test::Passed { at, .. }) if at.elapsed() < REUSE_FOR && !by_hand => {
                return Ok(None);
            }
            _ => {}
        }
        let (done, running) = watch::channel(None);
        let request = torrent_request(&candidate);
        match (candidate.stream.source, request, &self.torrents) {
            (StreamSource::Direct { url, headers }, ..) => {
                tests.insert(stream_id.to_owned(), Test::Running(running.clone()));
                self.session.set_probe(stream_id, Probe::Running, None);
                let id = stream_id.to_owned();
                let test = test_link(self.clone(), id, url, headers, by_hand, done);
                self.tasks().spawn(test);
            }
            (_, Some(request), Some(torrents)) => {
                if !playable {
                    return match by_hand {
                        true => Err(FailReason::TorrentsOff),
                        false => Ok(None),
                    };
                }
                let (claim, claimed) = oneshot::channel();
                let result = running.clone();
                tests.insert(stream_id.to_owned(), Test::Torrent { result, claim });
                self.session.set_probe(stream_id, Probe::Running, None);
                let unfinished = Unfinished {
                    session: self.session.clone(),
                    stream_id: stream_id.to_owned(),
                    started: Instant::now(),
                    peers: None,
                    otherwise: Some(Probe::NoAnswer),
                };
                let torrents = torrents.clone();
                let test = test_torrent(self.clone(), torrents, request, unfinished, done, claimed);
                self.tasks().spawn(test);
            }
            _ => return Ok(None),
        }
        Ok(Some(running))
    }

    fn may_test(&self, candidate: &Candidate) -> bool {
        self.enabled && candidate.allow_probe
    }

    /// The best source of one kind to test unasked that was not tested yet.
    fn next(&self, torrents: bool, tested: &HashSet<String>) -> Option<String> {
        let busy = self.busy().clone();
        let is_wanted = |c: &Candidate| match &c.stream.source {
            // Asking for one that is not ready could start a download on somebody's account.
            StreamSource::Direct { url, .. } => {
                !torrents
                    && c.facts.cached != Some(false)
                    && !url.host_str().is_some_and(|host| busy.contains(host))
            }
            StreamSource::Torrent { .. } => torrents,
            _ => false,
        };
        let (candidate, _) = self.look(|r| {
            let c = &r.candidate;
            r.is_candidate() && is_wanted(c) && self.may_test(c) && !tested.contains(&c.stream_id)
        })?;
        Some(candidate.stream_id)
    }

    /// Tests the best sources of one kind, a few at a time, as long as new ones turn up.
    async fn test_best(self: &Arc<Self>, torrents: bool) {
        let (most, at_once) = if torrents { TORRENTS } else { LINKS };
        let mut updates = self.session.updates();
        let mut tested = HashSet::new();
        let mut running = JoinSet::new();
        loop {
            updates.borrow_and_update();
            while running.len() < at_once
                && tested.len() < most
                // Another torrent would take away from what plays.
                && !(torrents && self.plays.load(Ordering::Relaxed))
                && let Some(next) = self.next(torrents, &tested)
            {
                running.spawn(self.test(&next, false));
                tested.insert(next);
            }
            if running.is_empty() && tested.len() == most {
                return;
            }
            tokio::select! {
                Some(_) = running.join_next() => {}
                changed = updates.changed() => if changed.is_err() {
                    return;
                },
            }
        }
    }
}

async fn test_link(
    shared: Arc<Shared>,
    stream_id: String,
    url: Url,
    headers: Vec<(String, String)>,
    by_hand: bool,
    done: watch::Sender<Option<TestResult>>,
) {
    let result = shared.prober.probe(&url, &headers).await;
    let probe = match &result {
        Ok(ok) => Probe::Ok { ms: ok.ms },
        Err(FailReason::TimedOut) => Probe::NoAnswer,
        // This says nothing about the link.
        Err(FailReason::HttpStatus(TOO_MANY_REQUESTS)) => {
            shared.busy().extend(url.host_str().map(str::to_owned));
            match by_hand {
                true => Probe::NoAnswer,
                false => Probe::None,
            }
        }
        Err(_) => Probe::Failed,
    };
    shared.session.set_probe(&stream_id, probe, None);
    let outcome = result.as_ref().map(|_| ()).map_err(|reason| *reason);
    match result {
        Ok(ok) => {
            let at = Instant::now();
            shared.tests().insert(stream_id, Test::Passed { at, ok });
        }
        Err(_) => {
            shared.tests().remove(&stream_id);
        }
    }
    done.send_replace(Some(outcome));
}

/// Opens a torrent as playback would, and then keeps it ready for a while. Playback can take
/// it over at any time.
async fn test_torrent(
    shared: Arc<Shared>,
    torrents: Arc<dyn TorrentSource>,
    request: TorrentRequest,
    mut unfinished: Unfinished,
    done: watch::Sender<Option<TestResult>>,
    mut claimed: oneshot::Receiver<oneshot::Sender<Taken>>,
) {
    let (hash, stream_id) = (request.info_hash.clone(), unfinished.stream_id.clone());
    let peers = || torrents.progress(&hash).map(|now| now.peers);
    let mut opening = open(torrents.clone(), request);
    let mut off = std::pin::pin!(shared.turned_off(&stream_id));
    let mut limit = std::pin::pin!(sleep(TORRENT_LIMIT));
    let mut look = interval_at(Instant::now() + LOOK_EVERY, LOOK_EVERY);
    let opened = loop {
        tokio::select! {
            biased;
            hand_over = &mut claimed => {
                if let Ok(hand_over) = hand_over {
                    let _ = hand_over.send(Taken::Opening(opening, unfinished));
                }
                done.send_replace(Some(Ok(())));
                return;
            }
            opened = &mut opening => break opened,
            () = &mut limit => {
                unfinished.peers = peers();
                break Err(FailReason::TimedOut);
            }
            () = &mut off => break Err(FailReason::TorrentsOff),
            _ = look.tick() => {
                unfinished.peers = peers();
                let session = &unfinished.session;
                session.set_probe(&stream_id, Probe::Running, unfinished.peers);
            }
        }
    };
    drop(opening);
    unfinished.finish(&opened);
    let outcome = opened.as_ref().map(|_| ()).map_err(|reason| *reason);
    if outcome.is_err() {
        shared.tests().remove(&stream_id);
    }
    done.send_replace(Some(outcome));
    let Ok(torrent) = opened else {
        return;
    };
    shared.keep_the_best();
    tokio::select! {
        biased;
        hand_over = &mut claimed => {
            if let Ok(hand_over) = hand_over {
                let _ = hand_over.send(Taken::Open(torrent));
            }
        }
        () = sleep(REUSE_FOR) => {
            shared.tests().remove(&stream_id);
        }
        () = &mut off => {
            shared.tests().remove(&stream_id);
        }
    }
}

/// What to ask the torrent engine for, if it is a torrent.
pub(crate) fn torrent_request(candidate: &Candidate) -> Option<TorrentRequest> {
    let StreamSource::Torrent {
        info_hash,
        file_idx,
        trackers,
    } = &candidate.stream.source
    else {
        return None;
    };
    Some(TorrentRequest {
        info_hash: info_hash.clone(),
        file_idx: *file_idx,
        filename: candidate.stream.filename.clone(),
        trackers: trackers.clone(),
    })
}

async fn test_links(shared: Arc<Shared>) {
    sleep(SETTLE).await;
    shared.test_best(false).await;
}

async fn test_torrents(shared: Arc<Shared>) {
    if shared.torrents.is_none() {
        return;
    }
    sleep(SETTLE).await;
    let mut updates = shared.session.updates();
    let answered = updates.wait_for(|now| {
        let mut addons = now.addons.iter();
        addons.all(|addon| addon.status != AddonStatus::Waiting)
    });
    let _ = timeout(WAIT_FOR_ADDONS, answered).await;
    shared.test_best(true).await;
}
