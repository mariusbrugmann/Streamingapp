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
    player::{FailReason, OpenTorrent, TorrentRequest},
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

async fn settle() {
    wait_ms(5).await;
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
    assert_eq!(t.prober.calls(), ["1080p", "720p"], "the best first");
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

fn equal_links(count: usize) -> Vec<String> {
    (0..count).map(|n| format!("1080p-{n:02}")).collect()
}

fn order(session: &StreamSession) -> Vec<String> {
    let streams = now(session).streams;
    let names = streams.iter().map(|r| r.candidate.stream.name.clone());
    names.collect::<Option<_>>().unwrap()
}

#[tokio::test(start_paused = true)]
async fn tests_twelve_links_four_at_a_time() {
    let links = equal_links(15);
    let names: Vec<_> = links.iter().map(String::as_str).collect();
    let t = title(10, &names);
    wait_ms(100).await;
    let mut links = order(&t.session);
    wait_ms(315).await;
    assert_eq!(t.prober.calls(), links[..4]);
    wait_ms(100).await;
    assert_eq!(t.prober.calls().len(), 8);
    wait_ms(10_000).await;
    let mut calls = t.prober.calls();
    calls.sort();
    links.truncate(12);
    links.sort();
    assert_eq!(calls, links);
}

#[tokio::test(start_paused = true)]
async fn a_slow_link_does_not_hold_up_the_others() {
    let prober = FakeProber::default();
    prober.answer("1080p-00", 2000, Err(FailReason::TimedOut));
    let links = equal_links(6);
    let names: Vec<_> = links.iter().map(String::as_str).collect();
    let addons = vec![addon("p", Tier::Primary, &fake(10, streams(&names)))];
    let t = title_with(addons, prober, true);
    wait_ms(650).await;
    assert_eq!(t.prober.calls().len(), 6);
    assert_ne!(picked_name(&t.session), "1080p-00");
}

/// Asking for one could start a download on somebody's account.
#[tokio::test(start_paused = true)]
async fn links_that_are_not_ready_are_not_tested() {
    let reply = json!({"streams": [
        {"name": "[RD download] 1080p", "url": "https://cdn.example/download"},
        {"name": "[RD+] 1080p", "url": "https://cdn.example/ready"},
    ]});
    let addons = vec![addon("p", Tier::Primary, &fake(10, Ok(reply)))];
    let t = title_with(addons, FakeProber::default(), true);
    wait_ms(5000).await;
    assert_eq!(t.prober.calls(), ["ready"]);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_is_asked_too_often_is_left_alone() {
    let prober = FakeProber::default();
    let links = equal_links(8);
    for link in &links {
        prober.answer(link, 100, Err(FailReason::HttpStatus(429)));
    }
    let elsewhere = json!({"name": "480p", "url": "https://other.example/elsewhere"});
    let mut all: Vec<_> = links
        .iter()
        .map(|name| json!({"name": name, "url": format!("https://cdn.example/{name}")}))
        .collect();
    all.push(elsewhere);
    let reply = json!({ "streams": all });
    let addons = vec![addon("p", Tier::Primary, &fake(10, Ok(reply)))];
    let t = title_with(addons, prober, true);
    wait_ms(100).await;
    let mut wanted = order(&t.session);
    wanted.truncate(4);
    wanted.push("elsewhere".into());
    wait_ms(5000).await;
    assert_eq!(t.prober.calls(), wanted);
    let known = now(&t.session);
    let mut streams = known.streams.iter().map(|r| &r.candidate);
    assert!(
        streams.all(|c| c.probe != Probe::Failed),
        "being busy is no fault of the link"
    );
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

struct Swarmed {
    title: Title,
    swarm: Arc<Swarm>,
    context: RankContext,
}

/// A title with torrents, which are accepted or not.
fn swarmed(addons: Vec<RouterAddon>, swarm: Swarm, on: bool) -> Swarmed {
    let mut context = context();
    context.plays.torrents = on;
    context.filters.allow_torrents = true;
    let session = Arc::new(StreamRouter::new().open("movie", "tt1", addons, context.clone()));
    let (prober, swarm) = (Arc::<FakeProber>::default(), Arc::new(swarm));
    let mut preparer =
        Preparer::new(session.clone(), prober.clone(), true).with_torrents(swarm.clone());
    preparer.begin();
    let title = Title {
        session,
        prober,
        preparer,
    };
    Swarmed {
        title,
        swarm,
        context,
    }
}

fn one(names: &[&str]) -> Vec<RouterAddon> {
    vec![addon("p", Tier::Primary, &fake(10, mixed_streams(names)))]
}

impl Swarmed {
    fn found(&self, name: &str) -> (Probe, Option<u32>) {
        let id = id_of(&self.title.session, name);
        let now = now(&self.title.session);
        let mut streams = now.streams.iter().map(|r| &r.candidate);
        let c = streams.find(|c| c.stream_id == id).unwrap();
        (c.probe, c.peers)
    }

    /// As playback does.
    async fn open(&self, name: &str) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        let id = id_of(&self.title.session, name);
        let request = TorrentRequest {
            info_hash: format!("{:040}", name[1..].parse::<u32>().unwrap()),
            file_idx: None,
            filename: None,
            trackers: vec![],
        };
        let torrents = self.swarm.clone();
        self.title
            .preparer
            .open_torrent(&id, request, torrents)
            .await
    }
}

#[tokio::test(start_paused = true)]
async fn tests_torrents_two_at_a_time_once_all_addons_answered() {
    let addons = vec![
        addon(
            "p",
            Tier::Primary,
            &fake(10, mixed_streams(&["t4", "t5", "1080p"])),
        ),
        addon(
            "q",
            Tier::Primary,
            &fake(1200, mixed_streams(&["t3", "t1", "t2"])),
        ),
    ];
    let t = swarmed(addons, Swarm::default(), true);
    wait_ms(1190).await;
    assert!(t.swarm.asked().is_empty());
    assert_eq!(t.title.prober.calls(), ["1080p"], "links do not wait");
    wait_ms(20).await;
    assert_eq!(t.swarm.asked(), [1, 2]);
    assert_eq!(t.found("t1").0, Probe::Running);
    wait_ms(5000).await;
    assert_eq!(t.found("t1"), (Probe::Ok { ms: 600 }, Some(7)));
    assert_eq!(t.swarm.asked(), [1, 2, 3, 4, 5]);
}

#[tokio::test(start_paused = true)]
async fn tests_six_torrents_and_keeps_the_best_two() {
    let names = ["t1", "t2", "t3", "t4", "t5", "t6", "t7", "t8"];
    let swarm = Swarm::default();
    swarm.plan(2, 900, None);
    let t = swarmed(one(&names), swarm, true);
    wait_ms(1100).await;
    assert_eq!(t.swarm.asked(), [1, 2, 3]);
    wait_ms(20_000).await;
    assert_eq!(t.swarm.asked(), [1, 2, 3, 4, 5, 6]);
    assert_eq!(t.found("t6").0, Probe::Ok { ms: 600 });
    assert_eq!(t.swarm.closed(), 4);
    // The first is one of those kept.
    let _best = t.open("t1").await.unwrap();
    assert_eq!(t.swarm.asked().len(), 6);
}

/// It would take away from what plays.
#[tokio::test(start_paused = true)]
async fn no_torrent_is_tested_once_something_plays() {
    let names = ["t1", "t2", "t3", "t4", "1080p"];
    let t = swarmed(one(&names), Swarm::default(), true);
    wait_ms(500).await;
    assert_eq!(t.swarm.asked(), [1, 2]);
    let link = id_of(&t.title.session, "1080p");
    assert!(t.title.preparer.address(&link).is_some());
    wait_ms(20_000).await;
    assert_eq!(t.swarm.asked(), [1, 2]);

    let t = swarmed(one(&names), Swarm::default(), true);
    wait_ms(500).await;
    let _playing = t.open("t1").await.unwrap();
    wait_ms(20_000).await;
    assert_eq!(t.swarm.asked(), [1, 2]);
}

#[tokio::test(start_paused = true)]
async fn waits_1500_ms_for_slow_addons() {
    let addons = vec![
        addon("p", Tier::Primary, &fake(10, mixed_streams(&["t4"]))),
        addon(
            "q",
            Tier::Primary,
            &fake(3000, mixed_streams(&["t1", "t2"])),
        ),
    ];
    let t = swarmed(addons, Swarm::default(), true);
    wait_ms(1890).await;
    assert!(t.swarm.asked().is_empty());
    wait_ms(20).await;
    assert_eq!(t.swarm.asked(), [4]);
    wait_ms(2000).await;
    assert_eq!(t.swarm.asked(), [4, 1, 2]);
}

#[tokio::test(start_paused = true)]
async fn torrents_that_are_off_are_never_opened() {
    let t = swarmed(one(&["t1", "1080p"]), Swarm::default(), false);
    wait_ms(3000).await;
    let id = id_of(&t.title.session, "t1");
    let tester = t.title.preparer.tester();
    assert_eq!(tester.test(&id), Some(Err(FailReason::TorrentsOff)));
    assert_eq!(t.title.preparer.test(&id).await, Ok(()));
    assert!(t.swarm.asked().is_empty());

    // Accepted while the page is open.
    let mut context = t.context.clone();
    context.plays.torrents = true;
    t.title.session.set_context(context.clone());
    wait_ms(700).await;
    assert_eq!(t.swarm.asked(), [1]);
    assert_eq!(t.swarm.closed(), 0);
    // And turned off again.
    context.plays.torrents = false;
    t.title.session.set_context(context);
    wait_ms(10).await;
    assert_eq!(t.swarm.closed(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_silent_swarm_has_no_answer_after_4_s() {
    let swarm = Swarm::default();
    swarm.plan(1, 60_000, None);
    let t = swarmed(one(&["t1"]), swarm, true);
    wait_ms(4390).await;
    assert_eq!(t.found("t1"), (Probe::Running, Some(2)));
    assert_eq!(t.swarm.closed(), 0);
    wait_ms(50).await;
    assert_eq!(t.found("t1"), (Probe::NoAnswer, Some(2)));
    assert_eq!(t.swarm.closed(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_file_that_is_no_video_is_dead() {
    let swarm = Swarm::default();
    swarm.plan(1, 100, Some(FailReason::NotVideo));
    let t = swarmed(one(&["t1"]), swarm, true);
    wait_ms(1000).await;
    assert_eq!(t.found("t1").0, Probe::Failed);
}

#[tokio::test(start_paused = true)]
async fn play_takes_over_a_finished_test() {
    let t = swarmed(one(&["t1"]), Swarm::default(), true);
    wait_ms(1100).await;
    let before = tokio::time::Instant::now();
    let opened = t.open("t1").await.unwrap();
    assert_eq!(before.elapsed(), Duration::ZERO);
    wait_ms(200_000).await;
    assert_eq!((t.swarm.asked(), t.swarm.closed()), (vec![1], 0));
    drop(opened);
    assert_eq!(t.swarm.closed(), 1);
    // Another go starts afresh.
    t.open("t1").await.unwrap();
    assert_eq!(t.swarm.asked(), [1, 1]);
}

#[tokio::test(start_paused = true)]
async fn play_takes_over_a_running_test() {
    let swarm = Swarm::default();
    swarm.plan(1, 6000, None);
    let t = swarmed(one(&["t1"]), swarm, true);
    wait_ms(3000).await;
    let started = tokio::time::Instant::now();
    let _opened = t.open("t1").await.unwrap();
    assert!((3300..3500).contains(&started.elapsed().as_millis()));
    settle().await;
    assert_eq!(t.found("t1"), (Probe::Ok { ms: 6000 }, Some(7)));
    assert_eq!((t.swarm.asked(), t.swarm.closed()), (vec![1], 0));
}

#[tokio::test(start_paused = true)]
async fn giving_up_a_taken_test_leaves_nothing_running() {
    let swarm = Swarm::default();
    swarm.plan(1, 60_000, None);
    let t = swarmed(one(&["t1"]), swarm, true);
    wait_ms(1000).await;
    let opened = tokio::time::timeout(Duration::from_secs(10), t.open("t1")).await;
    assert!(opened.is_err());
    settle().await;
    assert_eq!(t.swarm.closed(), 1);
    assert_eq!(t.found("t1").0, Probe::NoAnswer);
}

#[tokio::test(start_paused = true)]
async fn an_unused_test_is_dropped_after_2_min_and_on_leaving() {
    let t = swarmed(one(&["t1"]), Swarm::default(), true);
    wait_ms(120_900).await;
    assert_eq!(t.swarm.closed(), 0);
    wait_ms(200).await;
    assert_eq!(t.swarm.closed(), 1);
    assert_eq!(t.found("t1").0, Probe::Ok { ms: 600 });

    let t = swarmed(one(&["t1"]), Swarm::default(), true);
    wait_ms(1100).await;
    drop(t.title);
    settle().await;
    assert_eq!(t.swarm.closed(), 1);
}

#[tokio::test(start_paused = true)]
async fn any_source_can_be_tested_by_hand() {
    let mut p = addon(
        "p",
        Tier::Primary,
        &fake(10, mixed_streams(&["t1", "t2", "t3", "720p"])),
    );
    // Not by itself, but someone asked for this one.
    p.addon.allow_probe = false;
    let t = swarmed(vec![p], Swarm::default(), true);
    wait_ms(5000).await;
    assert!(t.swarm.asked().is_empty() && t.title.prober.calls().is_empty());
    let (torrent, link) = (
        id_of(&t.title.session, "t3"),
        id_of(&t.title.session, "720p"),
    );
    let tester = t.title.preparer.tester();
    for _ in 0..2 {
        assert_eq!(tester.test(&torrent), Some(Ok(())));
        settle().await;
    }
    assert_eq!(t.swarm.asked(), [3], "one test at a time");
    for _ in 0..2 {
        assert_eq!(tester.test(&link), Some(Ok(())));
        wait_ms(700).await;
    }
    assert_eq!(t.title.prober.calls(), ["720p", "720p"], "asked anew");
    assert_eq!(t.found("t3").0, Probe::Ok { ms: 600 });
    drop(t.title);
    settle().await;
    assert_eq!(tester.test(&link), None);
}

#[tokio::test(start_paused = true)]
async fn a_torrent_is_tested_anew_when_someone_asks() {
    let p = addon("p", Tier::Primary, &fake(10, mixed_streams(&["t1"])));
    let t = swarmed(vec![p], Swarm::default(), true);
    wait_ms(5000).await;
    assert_eq!(t.swarm.asked(), [1]);
    let torrent = id_of(&t.title.session, "t1");
    assert_eq!(t.title.preparer.tester().test(&torrent), Some(Ok(())));
    settle().await;
    assert_eq!(t.found("t1").0, Probe::Running);
    wait_ms(1000).await;
    assert_eq!(t.swarm.asked(), [1, 1]);
    assert_eq!(t.found("t1").0, Probe::Ok { ms: 600 });
}
