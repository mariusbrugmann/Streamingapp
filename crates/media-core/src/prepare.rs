//! Tests the best link while a title is open, so Play can use it at once.

use std::{
    collections::{HashMap, HashSet},
    future::Future,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use tokio::{
    sync::watch,
    task::{JoinHandle, JoinSet},
    time::{Instant, sleep},
};
use url::Url;

use crate::{
    model::StreamSource,
    player::FailReason,
    probe::{ProbeOk, Prober},
    ranking::{Candidate, Probe},
    router::StreamSession,
};

/// Titles left sooner than this cause no request.
const SETTLE: Duration = Duration::from_millis(400);
const REUSE_FOR: Duration = Duration::from_secs(120);
const MAX_LEADER_TESTS: usize = 2;

type TestResult = Result<(), FailReason>;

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
    leader: Option<JoinHandle<()>>,
}

impl Preparer {
    /// Starts testing the title's best link by itself. Must be called inside a Tokio runtime.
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
            enabled,
            tests: Mutex::default(),
            tasks: Mutex::default(),
        });
        Preparer {
            shared,
            leader: None,
        }
    }

    /// Does nothing if testing has already begun. Must be called inside a Tokio runtime.
    pub fn begin(&mut self) {
        if self.leader.is_none() {
            self.leader = Some(tokio::spawn(test_leaders(self.shared.clone())));
        }
    }

    /// Tests one source, joining a test already running and reusing a recent success.
    /// Succeeds at once for sources that cannot or may not be tested.
    pub fn test(&self, stream_id: &str) -> impl Future<Output = TestResult> + Send + use<> {
        self.shared.test(stream_id)
    }

    /// `None` unless the source is a direct link.
    pub fn address(&self, stream_id: &str) -> Option<Prepared> {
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

impl Drop for Preparer {
    fn drop(&mut self) {
        if let Some(leader) = &self.leader {
            leader.abort();
        }
        self.shared.tasks().abort_all();
    }
}

enum Test {
    Running(watch::Receiver<Option<TestResult>>),
    Passed { at: Instant, ok: ProbeOk },
}

struct Shared {
    session: Arc<StreamSession>,
    prober: Arc<dyn Prober>,
    enabled: bool,
    tests: Mutex<HashMap<String, Test>>,
    tasks: Mutex<JoinSet<()>>,
}

impl Shared {
    fn tests(&self) -> MutexGuard<'_, HashMap<String, Test>> {
        self.tests.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tasks(&self) -> MutexGuard<'_, JoinSet<()>> {
        self.tasks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, stream_id: &str) -> Option<Candidate> {
        let snapshot = self.session.updates();
        let snapshot = snapshot.borrow();
        let found = snapshot
            .streams
            .iter()
            .find(|r| r.candidate.stream_id == stream_id)?;
        Some(found.candidate.clone())
    }

    fn test(self: &Arc<Self>, stream_id: &str) -> impl Future<Output = TestResult> + Send + use<> {
        let running = self.start_test(stream_id);
        async move {
            let Some(mut running) = running else {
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
    ) -> Option<watch::Receiver<Option<TestResult>>> {
        let candidate = self.find(stream_id)?;
        if !self.may_test(&candidate) {
            return None;
        }
        let StreamSource::Direct { url, headers } = candidate.stream.source else {
            return None;
        };
        let mut tests = self.tests();
        match tests.get(stream_id) {
            Some(Test::Running(running)) => return Some(running.clone()),
            Some(Test::Passed { at, .. }) if at.elapsed() < REUSE_FOR => return None,
            _ => {}
        }
        let (done, running) = watch::channel(None);
        tests.insert(stream_id.to_owned(), Test::Running(running.clone()));
        self.session.set_probe(stream_id, Probe::Running, None);
        let (shared, stream_id) = (self.clone(), stream_id.to_owned());
        self.tasks().spawn(async move {
            let result = shared.prober.probe(&url, &headers).await;
            let probe = match &result {
                Ok(ok) => Probe::Ok { ms: ok.ms },
                Err(FailReason::TimedOut) => Probe::NoAnswer,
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
        });
        Some(running)
    }

    fn may_test(&self, candidate: &Candidate) -> bool {
        self.enabled
            && candidate.allow_probe
            && matches!(candidate.stream.source, StreamSource::Direct { .. })
    }
}

async fn test_leaders(shared: Arc<Shared>) {
    sleep(SETTLE).await;
    let mut updates = shared.session.updates();
    let mut tested = HashSet::new();
    while tested.len() < MAX_LEADER_TESTS {
        let leader = {
            let snapshot = updates.borrow_and_update();
            snapshot
                .picked
                .clone()
                .filter(|picked| !tested.contains(picked))
        };
        let leader = leader.filter(|id| shared.find(id).is_some_and(|c| shared.may_test(&c)));
        if let Some(leader) = leader {
            let _ = shared.test(&leader).await;
            tested.insert(leader);
        } else if updates.changed().await.is_err() {
            return;
        }
    }
}
