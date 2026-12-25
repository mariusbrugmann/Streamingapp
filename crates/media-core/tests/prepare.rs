//! Link tests while a title is open, on Tokio's paused clock.

mod common;

use std::{
    sync::{Arc, atomic::Ordering},
    time::Duration,
};

use common::*;
use media_core::{
    database::Database,
    history::{self, StartHistory, StartRecord, StartTiming},
    player::FailReason,
    prepare::Preparer,
    probe::ProbeOk,
    ranking::{Follow, Probe, RankContext},
    registry::Tier,
    router::{RouterAddon, SessionSnapshot, StreamRouter, StreamSession},
};
use serde_json::json;
use tokio::time::sleep;

struct Title {
    session: Arc<StreamSession>,
    prober: Arc<FakeProber>,
    preparer: Preparer,
}

fn title_with(addons: Vec<RouterAddon>, prober: FakeProber, enabled: bool) -> Title {
    let session = Arc::new(open(addons));
    let prober = Arc::new(prober);
    let preparer = Preparer::start(session.clone(), prober.clone(), enabled);
    Title {
        session,
        prober,
        preparer,
    }
}

fn title(delay_ms: u64, names: &[&str]) -> Title {
    let addons = vec![addon("p", Tier::Primary, &fake(delay_ms, streams(names)))];
    title_with(addons, FakeProber::default(), true)
}

async fn wait_ms(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

fn now(session: &StreamSession) -> SessionSnapshot {
    session.updates().borrow().clone()
}

fn picked_name(session: &StreamSession) -> String {
    let snapshot = now(session);
    let picked = snapshot
        .streams
        .iter()
        .find(|r| Some(&r.candidate.stream_id) == snapshot.picked.as_ref());
    picked.unwrap().candidate.stream.name.clone().unwrap()
}

fn id_of(session: &StreamSession, name: &str) -> String {
    let snapshot = now(session);
    let found = snapshot
        .streams
        .iter()
        .find(|r| r.candidate.stream.name.as_deref() == Some(name));
    found.unwrap().candidate.stream_id.clone()
}

#[tokio::test(start_paused = true)]
async fn waits_400_ms_then_probes_leader() {
    let t = title(10, &["720p", "1080p"]);
    wait_ms(399).await;
    assert!(t.prober.calls().is_empty());
    wait_ms(10).await;
    assert_eq!(t.prober.calls(), ["1080p"]);
    assert_eq!(now(&t.session).streams[0].candidate.probe, Probe::Running);
    wait_ms(100).await;
    assert_eq!(
        now(&t.session).streams[0].candidate.probe,
        Probe::Ok { ms: 100 }
    );
}

#[tokio::test(start_paused = true)]
async fn late_leader_is_probed_when_it_arrives() {
    let t = title(2000, &["1080p"]);
    wait_ms(1990).await;
    assert!(t.prober.calls().is_empty());
    wait_ms(20).await;
    assert_eq!(t.prober.calls(), ["1080p"]);
}

#[tokio::test(start_paused = true)]
async fn at_most_two_leader_probes() {
    let prober = FakeProber::default();
    for path in ["1080p", "720p", "480p"] {
        prober.fail(path);
    }
    let addons = vec![addon(
        "p",
        Tier::Primary,
        &fake(10, streams(&["480p", "720p", "1080p"])),
    )];
    let t = title_with(addons, prober, true);
    wait_ms(5000).await;
    assert_eq!(t.prober.calls(), ["1080p", "720p"]);
}

#[tokio::test(start_paused = true)]
async fn failed_probe_drops_the_leader() {
    let prober = FakeProber::default();
    prober.fail("1080p");
    let addons = vec![addon(
        "p",
        Tier::Primary,
        &fake(10, streams(&["1080p", "720p"])),
    )];
    let t = title_with(addons, prober, true);
    wait_ms(1000).await;
    assert_eq!(picked_name(&t.session), "720p");
}

#[tokio::test(start_paused = true)]
async fn the_only_link_can_be_played_although_its_test_failed() {
    let prober = FakeProber::default();
    prober.answer("1080p", 2000, Err(FailReason::TimedOut));
    let addons = vec![addon("p", Tier::Primary, &fake(10, streams(&["1080p"])))];
    let t = title_with(addons, prober, true);
    wait_ms(10_000).await;
    let probe = now(&t.session).streams[0].candidate.probe;
    assert_eq!(probe, Probe::NoAnswer);
    assert_eq!(picked_name(&t.session), "1080p");
    assert_eq!(t.prober.calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_link_that_is_refused_is_dead() {
    let prober = FakeProber::default();
    prober.answer("1080p", 10, Err(FailReason::HttpStatus(404)));
    let addons = vec![addon("p", Tier::Primary, &fake(10, streams(&["1080p"])))];
    let t = title_with(addons, prober, true);
    wait_ms(1000).await;
    assert_eq!(now(&t.session).streams[0].candidate.probe, Probe::Failed);
}

#[tokio::test(start_paused = true)]
async fn only_direct_links_are_probed() {
    let reply = json!({"streams": [{"name": "1080p", "ytId": "abcdefghijk"}]});
    let addons = vec![addon("p", Tier::Primary, &fake(10, Ok(reply)))];
    let t = title_with(addons, FakeProber::default(), true);
    wait_ms(1000).await;
    let id = id_of(&t.session, "1080p");
    assert_eq!(t.preparer.test(&id).await, Ok(()));
    assert!(t.preparer.address(&id).is_none());
    assert!(t.prober.calls().is_empty());
}

#[tokio::test(start_paused = true)]
async fn probing_can_be_off() {
    let transport = fake(10, streams(&["1080p"]));
    let everywhere = title_with(
        vec![addon("p", Tier::Primary, &transport)],
        FakeProber::default(),
        false,
    );
    let mut quiet = addon("q", Tier::Primary, &transport);
    quiet.addon.allow_probe = false;
    let for_addon = title_with(vec![quiet], FakeProber::default(), true);
    wait_ms(1000).await;
    for t in [everywhere, for_addon] {
        let id = id_of(&t.session, "1080p");
        assert_eq!(t.preparer.test(&id).await, Ok(()));
        assert!(t.preparer.address(&id).is_some(), "it can still be played");
        assert!(t.prober.calls().is_empty());
    }
}

#[tokio::test(start_paused = true)]
async fn closing_the_title_stops_the_probe() {
    let t = title(10, &["1080p"]);
    wait_ms(450).await;
    drop(t.preparer);
    wait_ms(1000).await;
    assert_eq!(t.prober.calls().len(), 1);
    assert_eq!(t.prober.finished.load(Ordering::SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn address_expires_after_two_minutes() {
    let prober = FakeProber::default();
    let resolved = ProbeOk {
        ms: 50,
        resolved: "https://other.example/final".parse().unwrap(),
        keeps_headers: false,
    };
    prober.answer("v", 0, Ok(resolved));
    let reply = json!({"streams": [{
        "name": "1080p", "url": "https://cdn.example/v",
        "behaviorHints": {"proxyHeaders": {"request": {"X-Token": "1"}}}
    }]});
    let addons = vec![addon("p", Tier::Primary, &fake(10, Ok(reply)))];
    let t = title_with(addons, prober, true);
    wait_ms(500).await;
    let id = id_of(&t.session, "1080p");
    let address = || t.preparer.address(&id).unwrap();

    assert_eq!(address().url.as_str(), "https://other.example/final");
    assert!(address().from_probe);
    assert!(
        address().headers.is_empty(),
        "meant for the first server only"
    );
    wait_ms(119_000).await;
    assert!(address().from_probe);
    wait_ms(2_000).await;
    assert_eq!(address().url.as_str(), "https://cdn.example/v");
    assert!(!address().from_probe);
    assert_eq!(address().headers.len(), 1);

    assert_eq!(t.preparer.test(&id).await, Ok(()));
    assert!(address().from_probe);
    t.preparer.forget(&id);
    assert!(!address().from_probe);
}

#[tokio::test(start_paused = true)]
async fn simultaneous_tests_share_one_request() {
    let t = title(10, &["1080p"]);
    wait_ms(450).await;
    let id = id_of(&t.session, "1080p");
    let (a, b) = tokio::join!(t.preparer.test(&id), t.preparer.test(&id));
    assert_eq!((a, b), (Ok(()), Ok(())));
    assert_eq!(
        t.preparer.test(&id).await,
        Ok(()),
        "a recent result is reused"
    );
    assert_eq!(t.prober.calls().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn failed_test_says_why_and_can_be_repeated() {
    let t = title(10, &["1080p", "720p"]);
    t.prober.fail("720p");
    wait_ms(1000).await;
    let id = id_of(&t.session, "720p");
    assert_eq!(t.preparer.test(&id).await, Err(FailReason::HttpStatus(403)));
    t.prober.results.lock().unwrap().clear();
    assert_eq!(t.preparer.test(&id).await, Ok(()));
}

#[tokio::test(start_paused = true)]
async fn probe_result_survives_later_addon_replies() {
    let addons = vec![
        addon("p", Tier::Primary, &fake(10, streams(&["1080p"]))),
        addon("q", Tier::Primary, &fake(2000, streams(&["720p"]))),
    ];
    let t = title_with(addons, FakeProber::default(), true);
    finished(&t.session).await;
    assert_eq!(
        now(&t.session).streams[0].candidate.probe,
        Probe::Ok { ms: 100 }
    );
}

#[tokio::test(start_paused = true)]
async fn history_sets_the_estimate() {
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("app.db");
    let db = Database::open(&path).unwrap();
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("INSERT INTO addons VALUES ('p', x'00', x'01', '{}')", [])
        .unwrap();
    let history = StartHistory::new(db);
    for _ in 0..2 {
        let timing = StartTiming {
            first_frame_ms: Some(300),
            ..StartTiming::default()
        };
        let (install_id, host) = ("p".into(), "known.example".into());
        history
            .record(&StartRecord {
                install_id,
                host,
                recorded_at: history::now(),
                timing,
            })
            .unwrap();
    }
    let reply = json!({"streams": [
        {"name": "1080p new", "url": "https://new.example/v"},
        {"name": "1080p known", "url": "https://known.example/v"}
    ]});
    let addons = vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))];
    let session = StreamRouter::with_history(history).open("movie", "tt1", addons, context());
    let done = finished(&session).await;
    assert_eq!(names(&done), ["1080p known", "1080p new"]);
    assert_eq!(done.streams[0].start_ms, Some(300));
}

#[tokio::test(start_paused = true)]
async fn binge_group_breaks_ties() {
    let reply = json!({"streams": [
        {"name": "1080p a", "url": "https://c.example/a"},
        {"name": "1080p b", "url": "https://c.example/b", "behaviorHints": {"bingeGroup": "g"}},
        {"name": "720p c", "url": "https://c.example/c", "behaviorHints": {"bingeGroup": "g"}}
    ]});
    let addons = vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))];
    let context = RankContext {
        follow: Some(Follow {
            binge_group: Some("g".into()),
            install_ids: vec![],
        }),
        ..context()
    };
    let session = StreamRouter::new().open("movie", "tt1", addons, context);
    let done = finished(&session).await;
    assert_eq!(names(&done), ["1080p b", "1080p a", "720p c"]);
}

#[tokio::test(start_paused = true)]
async fn same_addon_is_preferred_after_the_group() {
    let addons = vec![
        addon(
            "p",
            Tier::Primary,
            &fake(0, streams(&["1080p a", "720p a"])),
        ),
        addon("q", Tier::Primary, &fake(0, streams(&["1080p b"]))),
    ];
    let context = RankContext {
        follow: Some(Follow {
            binge_group: None,
            install_ids: vec!["q".into()],
        }),
        ..context()
    };
    let session = StreamRouter::new().open("movie", "tt1", addons, context);
    assert_eq!(
        names(&finished(&session).await),
        ["1080p b", "1080p a", "720p a"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_waiting_preparer_tests_only_after_it_begins() {
    let addons = vec![addon("p", Tier::Primary, &fake(10, streams(&["1080p"])))];
    let session = Arc::new(open(addons));
    let prober = Arc::new(FakeProber::default());
    let mut preparer = Preparer::new(session, prober.clone(), true);
    wait_ms(5000).await;
    assert!(prober.calls().is_empty());
    preparer.begin();
    preparer.begin();
    wait_ms(1000).await;
    assert_eq!(prober.calls().len(), 1);
}
