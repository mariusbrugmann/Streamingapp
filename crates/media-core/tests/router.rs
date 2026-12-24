//! Runs on Tokio's paused clock, so the seconds here take no real time.

use std::{
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use media_core::{
    input::parse_input,
    manifest::Manifest,
    ranking::{Filters, Quality, RankContext},
    registry::{InstalledAddon, Tier},
    router::{AddonStatus, Phase, RouterAddon, SessionSnapshot, StreamRouter, StreamSession},
    transport::{Reply, Request, Transport, TransportError},
};
use serde_json::{Value, json};
use tokio::time::{Instant, sleep};

const HASH: &str = "abcdef0123456789abcdef0123456789abcdef01";

struct Fake {
    delay: Duration,
    reply: Result<Value, TransportError>,
    max_age: Option<Duration>,
    calls: AtomicUsize,
    finished: AtomicUsize,
}

#[async_trait]
impl Transport for Fake {
    async fn manifest(&self) -> Result<Manifest, TransportError> {
        unreachable!("the router never asks for a manifest")
    }

    async fn get(&self, request: &Request) -> Result<Reply, TransportError> {
        assert_eq!(request, &Request::new("stream", "movie", "tt1"));
        self.calls.fetch_add(1, Ordering::SeqCst);
        sleep(self.delay).await;
        self.finished.fetch_add(1, Ordering::SeqCst);
        Ok(Reply {
            body: self.reply.clone()?,
            max_age: self.max_age,
        })
    }
}

fn fake(delay_ms: u64, reply: Result<Value, TransportError>) -> Arc<Fake> {
    fake_with_age(delay_ms, reply, None)
}

fn fake_with_age(
    delay_ms: u64,
    reply: Result<Value, TransportError>,
    max_age: Option<Duration>,
) -> Arc<Fake> {
    Arc::new(Fake {
        delay: Duration::from_millis(delay_ms),
        reply,
        max_age,
        calls: AtomicUsize::new(0),
        finished: AtomicUsize::new(0),
    })
}

fn streams(names: &[&str]) -> Result<Value, TransportError> {
    let list: Vec<Value> = names
        .iter()
        .map(|name| {
            let path = name.replace(' ', "-");
            json!({"name": name, "url": format!("https://cdn.example/{path}")})
        })
        .collect();
    Ok(json!({ "streams": list }))
}

fn addon(id: &str, tier: Tier, transport: &Arc<Fake>) -> RouterAddon {
    let manifest = json!({"id": "x", "name": id, "types": ["movie"], "resources": ["stream"]});
    RouterAddon {
        addon: InstalledAddon {
            install_id: id.to_owned(),
            input: parse_input(&format!("https://{id}.example")).unwrap(),
            manifest: Manifest::from_value(&manifest).unwrap(),
            enabled: true,
            tier,
            order: 1,
            timeout: tier.default_timeout(),
            allow_probe: true,
            share_playback: false,
            share_library: false,
        },
        transport: transport.clone(),
    }
}

fn context() -> RankContext {
    RankContext {
        quality: Quality::Auto,
        display_height: 1080,
        runtime: None,
        throughput_mbps: None,
        filters: Filters::default(),
    }
}

fn open(addons: Vec<RouterAddon>) -> StreamSession {
    StreamRouter::new().open("movie", "tt1", addons, context())
}

async fn until(
    session: &StreamSession,
    wanted: impl Fn(&SessionSnapshot) -> bool,
) -> SessionSnapshot {
    let mut updates = session.updates();
    tokio::time::timeout(Duration::from_secs(30), updates.wait_for(|s| wanted(s)))
        .await
        .expect("the session never reached the expected state")
        .unwrap()
        .clone()
}

async fn finished(session: &StreamSession) -> SessionSnapshot {
    until(session, |s| s.phase == Phase::Complete).await
}

fn status(snapshot: &SessionSnapshot, id: &str) -> AddonStatus {
    let addon = snapshot.addons.iter().find(|a| a.install_id == id);
    addon.unwrap().status
}

fn names(snapshot: &SessionSnapshot) -> Vec<&str> {
    snapshot
        .streams
        .iter()
        .map(|r| r.candidate.stream.name.as_deref().unwrap_or(""))
        .collect()
}

const GOOD: [&str; 3] = ["⚡ 1080p a", "1080p b", "1080p c"];

#[tokio::test(start_paused = true)]
async fn runs_in_parallel() {
    let started = Instant::now();
    let fakes: Vec<_> = (0..3)
        .map(|n| fake(1000, streams(&[&format!("{n}")])))
        .collect();
    let session = open(vec![
        addon("a", Tier::Primary, &fakes[0]),
        addon("b", Tier::Primary, &fakes[1]),
        addon("c", Tier::Backup, &fakes[2]),
    ]);
    let done = finished(&session).await;
    assert_eq!(done.streams.len(), 3);
    assert!(started.elapsed() < Duration::from_millis(1100));
    assert_eq!(done.addons[0].elapsed_ms.map(|ms| ms / 100), Some(10));
    assert_eq!(done.addons[0].count, 1);
}

#[tokio::test(start_paused = true)]
async fn shows_fast_results_before_slow_ones() {
    let session = open(vec![
        addon("fast", Tier::Primary, &fake(100, streams(&["720p"]))),
        addon("slow", Tier::Primary, &fake(2000, streams(&["1080p"]))),
    ]);
    let first = until(&session, |s| !s.streams.is_empty()).await;
    assert_eq!(names(&first), ["720p"]);
    assert_eq!(status(&first, "slow"), AddonStatus::Waiting);
    assert_eq!(first.phase, Phase::Fetching);
    assert!(first.picked.is_some());
}

#[tokio::test(start_paused = true)]
async fn one_failure_is_isolated() {
    let session = open(vec![
        addon("late", Tier::Primary, &fake(60_000, streams(&["1"]))),
        addon(
            "down",
            Tier::Primary,
            &fake(10, Err(TransportError::Status(500))),
        ),
        addon("odd", Tier::Primary, &fake(10, Ok(json!([])))),
        addon("none", Tier::Primary, &fake(10, streams(&[]))),
        addon("good", Tier::Primary, &fake(10, streams(&["1080p"]))),
    ]);
    let done = finished(&session).await;
    assert_eq!(status(&done, "late"), AddonStatus::Timeout);
    assert_eq!(status(&done, "down"), AddonStatus::Error);
    assert_eq!(status(&done, "odd"), AddonStatus::Error);
    assert_eq!(status(&done, "none"), AddonStatus::Empty);
    assert_eq!(status(&done, "good"), AddonStatus::Done);
    assert_eq!(names(&done), ["1080p"]);
    assert_eq!(
        done.addons[1].message.as_deref(),
        Some("The addon replied with error 500.")
    );
}

#[tokio::test(start_paused = true)]
async fn timeouts_follow_tier() {
    let started = Instant::now();
    let never = fake(60_000, streams(&[]));
    let session = open(vec![
        addon("p", Tier::Primary, &never),
        addon("b", Tier::Backup, &never),
    ]);
    let first = until(&session, |s| status(s, "p") == AddonStatus::Timeout).await;
    assert_eq!(started.elapsed().as_secs(), 3);
    assert_eq!(status(&first, "b"), AddonStatus::Waiting);
    finished(&session).await;
    assert_eq!(started.elapsed().as_secs(), 5);
}

#[tokio::test(start_paused = true)]
async fn enough_primary_results_cancel_backup() {
    let backup = fake(1000, streams(&["1080p z"]));
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&GOOD))),
        addon("b", Tier::Backup, &backup),
    ]);
    let enough = until(&session, |s| s.phase == Phase::Enough).await;
    assert_eq!(status(&enough, "b"), AddonStatus::Skipped);
    sleep(Duration::from_secs(10)).await;
    assert_eq!(backup.calls.load(Ordering::SeqCst), 1);
    assert_eq!(
        backup.finished.load(Ordering::SeqCst),
        0,
        "the request was dropped"
    );
}

#[tokio::test(start_paused = true)]
async fn primary_is_not_cancelled() {
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&GOOD))),
        addon("q", Tier::Primary, &fake(2000, streams(&["1080p q"]))),
    ]);
    let enough = until(&session, |s| s.phase == Phase::Enough).await;
    assert_eq!(status(&enough, "q"), AddonStatus::Waiting);
    assert_eq!(finished(&session).await.streams.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn not_enough_keeps_backup() {
    for primary in [
        streams(&["⚡ 1080p a", "1080p b"]),
        streams(&["⏳ 1080p a", "⏳ 1080p b", "⏳ 1080p c"]),
        streams(&["⚡ 720p a", "⚡ 720p b", "⚡ 720p c"]),
    ] {
        let session = open(vec![
            addon("p", Tier::Primary, &fake(100, primary)),
            addon("b", Tier::Backup, &fake(1000, streams(&["1080p z"]))),
        ]);
        assert_eq!(status(&finished(&session).await, "b"), AddonStatus::Done);
    }
}

#[tokio::test(start_paused = true)]
async fn load_remaining_runs_skipped() {
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&GOOD))),
        addon("b", Tier::Backup, &fake(1000, streams(&["1080p z"]))),
    ]);
    until(&session, |s| s.phase == Phase::Enough).await;
    session.load_remaining();
    let done = finished(&session).await;
    assert_eq!(status(&done, "b"), AddonStatus::Done);
    assert_eq!(done.streams.len(), 4);
}

#[tokio::test(start_paused = true)]
async fn retry_runs_one() {
    let down = fake(10, Err(TransportError::Connection));
    let good = fake(10, streams(&["1080p"]));
    let session = open(vec![
        addon("down", Tier::Primary, &down),
        addon("good", Tier::Primary, &good),
    ]);
    finished(&session).await;
    session.retry("down");
    until(&session, |s| status(s, "down") == AddonStatus::Waiting).await;
    finished(&session).await;
    session.retry("nobody");
    assert_eq!(down.calls.load(Ordering::SeqCst), 2);
    assert_eq!(good.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn duplicates_merge() {
    let torrent = |name: &str, idx: u32| json!({"name": name, "infoHash": HASH, "fileIdx": idx});
    let one = Ok(json!({"streams": [
        {"name": "from backup", "url": "https://cdn.example/v"}, torrent("t", 1), torrent("t2", 2)
    ]}));
    let two = Ok(json!({"streams": [
        {"name": "from primary", "url": "https://cdn.example/v"}, torrent("t", 1)
    ]}));
    let session = open(vec![
        addon("b", Tier::Backup, &fake(10, one)),
        addon("p", Tier::Primary, &fake(500, two)),
    ]);
    let done = finished(&session).await;
    assert_eq!(done.streams.len(), 3);
    let merged = &done.streams[0].candidate;
    assert_eq!(merged.stream.name.as_deref(), Some("from primary"));
    assert_eq!(merged.addon_names, ["p", "b"]);
    assert_eq!(merged.tier, Tier::Primary);
    assert_eq!(done.hidden_count, 2, "torrents are off by default");
}

#[tokio::test(start_paused = true)]
async fn drop_cancels_everything() {
    let slow = fake(1000, streams(&["1080p"]));
    let session = open(vec![addon("p", Tier::Primary, &slow)]);
    sleep(Duration::from_millis(100)).await;
    drop(session);
    sleep(Duration::from_secs(10)).await;
    assert_eq!(slow.calls.load(Ordering::SeqCst), 1);
    assert_eq!(slow.finished.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn revisions_increase_and_ids_are_stable() {
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&["720p"]))),
        addon("q", Tier::Primary, &fake(500, streams(&["1080p"]))),
    ]);
    let first = until(&session, |s| s.streams.len() == 1).await;
    let done = finished(&session).await;
    assert!(done.revision > first.revision);
    assert_eq!(names(&done), ["1080p", "720p"]);
    assert_eq!(
        done.streams[1].candidate.stream_id,
        first.streams[0].candidate.stream_id
    );
    assert_eq!(done.session_id, first.session_id);
}

#[tokio::test(start_paused = true)]
async fn changing_context_reorders_without_asking_again() {
    let transport = fake(10, streams(&["720p", "1080p"]));
    let session = open(vec![addon("p", Tier::Primary, &transport)]);
    assert_eq!(names(&finished(&session).await), ["1080p", "720p"]);
    session.set_context(RankContext {
        quality: Quality::Fixed(720),
        ..context()
    });
    until(&session, |s| names(s) == ["720p", "1080p"]).await;
    assert_eq!(transport.calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(start_paused = true)]
async fn reuses_results_for_two_minutes() {
    async fn calls_after(max_age: Option<u64>, wait: u64) -> usize {
        let transport = fake_with_age(0, streams(&["1080p"]), max_age.map(Duration::from_secs));
        let router = StreamRouter::new();
        for wait in [0, wait] {
            sleep(Duration::from_secs(wait)).await;
            let addons = vec![addon("p", Tier::Primary, &transport)];
            let session = router.open("movie", "tt1", addons, context());
            assert_eq!(finished(&session).await.streams.len(), 1);
        }
        transport.calls.load(Ordering::SeqCst)
    }
    assert_eq!(calls_after(None, 119).await, 1);
    assert_eq!(calls_after(None, 121).await, 2);
    assert_eq!(calls_after(Some(600), 121).await, 2);
    assert_eq!(calls_after(Some(30), 29).await, 1);
    assert_eq!(calls_after(Some(30), 31).await, 2);
    assert_eq!(calls_after(Some(0), 0).await, 2);
}

#[tokio::test(start_paused = true)]
async fn errors_are_not_reused() {
    let down = fake(0, Err(TransportError::Connection));
    let router = StreamRouter::new();
    for _ in 0..2 {
        let addons = vec![addon("p", Tier::Primary, &down)];
        finished(&router.open("movie", "tt1", addons, context())).await;
    }
    assert_eq!(down.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn only_matching_enabled_addons_are_asked() {
    let transport = fake(0, streams(&["1080p"]));
    let mut series_only = addon("series", Tier::Primary, &transport);
    series_only.addon.manifest.types = vec!["series".into()];
    let mut off = addon("off", Tier::Primary, &transport);
    off.addon.enabled = false;
    let session = open(vec![series_only, off]);
    let done = finished(&session).await;
    assert_eq!(done.addons.len(), 1);
    assert_eq!(status(&done, "series"), AddonStatus::Unsupported);
    assert_eq!(transport.calls.load(Ordering::SeqCst), 0);
    assert_eq!(finished(&open(vec![])).await.addons.len(), 0);
}

#[tokio::test(start_paused = true)]
async fn retry_works_after_enough_results() {
    // One backup failed before the primaries finished, the other was skipped.
    let failed = fake(10, Err(TransportError::Status(500)));
    let skipped = fake(1000, streams(&["1080p z"]));
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&GOOD))),
        addon("failed", Tier::Backup, &failed),
        addon("skipped", Tier::Backup, &skipped),
    ]);
    let enough = until(&session, |s| s.phase == Phase::Enough).await;
    assert_eq!(status(&enough, "failed"), AddonStatus::Error);
    session.retry("failed");
    session.retry("skipped");
    let done = finished(&session).await;
    assert_eq!(status(&done, "failed"), AddonStatus::Error);
    assert_eq!(status(&done, "skipped"), AddonStatus::Done);
    assert_eq!(failed.calls.load(Ordering::SeqCst), 2);
}

#[tokio::test(start_paused = true)]
async fn choosing_another_quality_asks_skipped_addons() {
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&GOOD))),
        addon("b", Tier::Backup, &fake(1000, streams(&["2160p z"]))),
    ]);
    until(&session, |s| s.phase == Phase::Enough).await;
    session.set_context(RankContext {
        quality: Quality::Fixed(2160),
        ..context()
    });
    let done = finished(&session).await;
    assert_eq!(names(&done)[0], "2160p z");
}

#[tokio::test(start_paused = true)]
async fn unrelated_context_change_keeps_addons_skipped() {
    let backup = fake(1000, streams(&["1080p z"]));
    let session = open(vec![
        addon("p", Tier::Primary, &fake(100, streams(&GOOD))),
        addon("b", Tier::Backup, &backup),
    ]);
    let before = until(&session, |s| s.phase == Phase::Enough).await;
    session.set_context(RankContext {
        throughput_mbps: Some(50.0),
        ..context()
    });
    let after = until(&session, |s| s.revision > before.revision).await;
    assert_eq!(status(&after, "b"), AddonStatus::Skipped);
    assert_eq!(backup.calls.load(Ordering::SeqCst), 1);
}
