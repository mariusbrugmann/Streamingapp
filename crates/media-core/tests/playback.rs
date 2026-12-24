//! The playback engine with a scripted player, on Tokio's paused clock.

mod common;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use common::*;
use media_core::{
    database::Database,
    history::StartHistory,
    playback::{Engine, OpenTitle, PlaybackPhase as Phase, PlaybackSnapshot},
    player::{FailReason, LoadRequest, Player, PlayerError, PlayerEvent as Event, TorrentSource},
    prepare::Preparer,
    probe::ProbeOk,
    ranking::{Filters, RankContext},
    registry::Tier,
    router::RouterAddon,
    transport::TransportError,
};
use serde_json::json;
use tempfile::TempDir;
use tokio::{
    sync::mpsc,
    time::{Instant, sleep},
};
use url::Url;

const HASH: &str = "abcdef0123456789abcdef0123456789abcdef01";

#[derive(Default)]
struct FakePlayer {
    loads: Mutex<Vec<(Instant, LoadRequest)>>,
    calls: Mutex<Vec<String>>,
    refuse: Mutex<Vec<String>>,
}

impl FakePlayer {
    fn called(&self, text: String) {
        self.calls.lock().unwrap().push(text);
    }
}

fn path(url: &Url) -> String {
    url.path().trim_start_matches('/').to_owned()
}

impl Player for FakePlayer {
    /// The first load is number 1.
    fn load(&self, request: &LoadRequest) -> Result<u64, PlayerError> {
        if self.refuse.lock().unwrap().contains(&path(&request.url)) {
            return Err(PlayerError::Internal("no".into()));
        }
        let mut loads = self.loads.lock().unwrap();
        loads.push((Instant::now(), request.clone()));
        Ok(loads.len() as u64)
    }
    fn set_paused(&self, paused: bool) -> Result<(), PlayerError> {
        self.called(format!("paused {paused}"));
        Ok(())
    }
    fn seek_to(&self, seconds: f64) -> Result<(), PlayerError> {
        self.called(format!("seek {seconds}"));
        Ok(())
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.called("stop".into());
        Ok(())
    }
}

struct FakeTorrents;

#[async_trait]
impl TorrentSource for FakeTorrents {
    async fn open(&self, hash: &str, _: Option<u32>, _: &[String]) -> Result<Url, FailReason> {
        sleep(Duration::from_secs(1)).await;
        Ok(format!("http://127.0.0.1:9/{hash}").parse().unwrap())
    }
}

struct Rig {
    engine: Option<Engine>,
    player: Arc<FakePlayer>,
    events: mpsc::UnboundedSender<Event>,
    prober: Arc<FakeProber>,
    history: StartHistory,
    began: Instant,
    _dir: TempDir,
}

fn rig_with(torrents: Option<Arc<dyn TorrentSource>>) -> Rig {
    let dir = TempDir::new().unwrap();
    let file = dir.path().join("app.db");
    let history = StartHistory::new(Database::open(&file).unwrap());
    rusqlite::Connection::open(&file)
        .unwrap()
        .execute("INSERT INTO addons VALUES ('p', x'00', x'01', '{}')", [])
        .unwrap();
    let player = Arc::new(FakePlayer::default());
    let (events, events_out) = mpsc::unbounded_channel();
    Rig {
        engine: Some(Engine::new(
            player.clone(),
            events_out,
            torrents,
            history.clone(),
        )),
        player,
        events,
        prober: Arc::default(),
        history,
        began: Instant::now(),
        _dir: dir,
    }
}

fn rig() -> Rig {
    rig_with(None)
}

impl Rig {
    fn engine(&self) -> &Engine {
        self.engine.as_ref().unwrap()
    }

    fn title_in(&self, addons: Vec<RouterAddon>, context: RankContext) -> OpenTitle {
        let router = media_core::router::StreamRouter::new();
        let session = Arc::new(router.open("movie", "tt1", addons, context.clone()));
        let preparer = Preparer::start(session.clone(), self.prober.clone(), true);
        OpenTitle {
            session,
            preparer,
            runtime: Some(Duration::from_secs(6000)),
            context,
        }
    }

    fn title(&self, addons: Vec<RouterAddon>) -> OpenTitle {
        self.title_in(addons, context())
    }

    /// One fast addon offering these sources.
    fn simple(&self, names: &[&str]) -> OpenTitle {
        self.title(vec![addon("p", Tier::Primary, &fake(0, streams(names)))])
    }

    /// Opens a title, lets its sources arrive, and presses Play.
    async fn play(&self, names: &[&str]) {
        let title = self.simple(names);
        settle().await;
        self.engine().play_best(title, 0.0);
        settle().await;
    }

    fn send(&self, event: Event) {
        self.events.send(event).unwrap();
    }

    /// Reports the latest load as failed.
    async fn fail(&self) {
        let load_id = self.loaded().len() as u64;
        let reason = FailReason::HttpStatus(403);
        self.send(Event::Failed { load_id, reason });
        settle().await;
    }

    async fn first_frame(&self) {
        let load_id = self.loaded().len() as u64;
        self.send(Event::Opened { load_id });
        self.send(Event::FirstFrame { load_id });
        settle().await;
    }

    async fn at(&self, seconds: f64) {
        let load_id = self.loaded().len() as u64;
        self.send(Event::Position { load_id, seconds });
        settle().await;
    }

    async fn duration(&self, seconds: f64) {
        let load_id = self.loaded().len() as u64;
        self.send(Event::Duration { load_id, seconds });
        settle().await;
    }

    fn loaded(&self) -> Vec<String> {
        let loads = self.player.loads.lock().unwrap();
        loads
            .iter()
            .map(|(_, request)| path(&request.url))
            .collect()
    }

    /// Milliseconds from the start of the test to the latest load, to the nearest 10.
    fn loaded_at(&self) -> u128 {
        let at = self.player.loads.lock().unwrap().last().unwrap().0;
        (at - self.began).as_millis() / 10 * 10
    }

    fn now(&self) -> PlaybackSnapshot {
        self.engine().updates().borrow().clone()
    }

    fn messages(&self) -> Vec<String> {
        self.now().failures.into_iter().map(|f| f.message).collect()
    }
}

async fn wait_ms(ms: u64) {
    sleep(Duration::from_millis(ms)).await;
}

/// Lets every task react.
async fn settle() {
    wait_ms(1).await;
}

fn id_of(title: &OpenTitle, name: &str) -> String {
    let updates = title.session.updates();
    let snapshot = updates.borrow();
    let mut streams = snapshot.streams.iter();
    let found = streams.find(|r| r.candidate.stream.name.as_deref() == Some(name));
    found.unwrap().candidate.stream_id.clone()
}

#[tokio::test(start_paused = true)]
async fn prepared_title_loads_immediately() {
    let r = rig();
    let title = r.simple(&["720p", "1080p"]);
    wait_ms(1000).await;
    let pressed = Instant::now();
    r.engine().play_best(title, 90.0);
    settle().await;
    let (at, request) = r.player.loads.lock().unwrap()[0].clone();
    assert_eq!(at, pressed);
    assert_eq!(path(&request.url), "1080p");
    assert_eq!(request.start_seconds, 90.0);
    let now = r.now();
    assert_eq!(
        (now.phase, now.attempt, now.max_attempts),
        (Phase::Opening, 1, 4)
    );
    r.first_frame().await;
    assert_eq!(r.now().phase, Phase::Playing);
    assert!(r.now().stream_id.is_some());
}

#[tokio::test(start_paused = true)]
async fn waits_for_a_better_source_up_to_1500_ms() {
    for (better_at, want, load_at) in [(900, "1080p", 900), (4000, "720p", 1500)] {
        let mut slow = addon("q", Tier::Backup, &fake(better_at, streams(&["1080p"])));
        slow.addon.timeout = Duration::from_secs(5);
        let r = rig();
        let first = addon("p", Tier::Primary, &fake(100, streams(&["720p"])));
        r.engine().play_best(r.title(vec![first, slow]), 0.0);
        wait_ms(50).await;
        assert_eq!(r.now().phase, Phase::Choosing);
        wait_ms(1600).await;
        assert_eq!(r.loaded(), [want]);
        assert_eq!(r.loaded_at(), load_at);
    }
}

#[tokio::test(start_paused = true)]
async fn takes_best_when_no_addon_is_waiting() {
    let r = rig();
    r.play(&["480p", "720p"]).await;
    assert_eq!(r.loaded(), ["720p"]);
    assert_eq!(r.loaded_at(), 0);
}

#[tokio::test(start_paused = true)]
async fn play_before_any_source_waits() {
    let r = rig();
    let late = addon("p", Tier::Primary, &fake(2800, streams(&["720p"])));
    r.engine().play_best(r.title(vec![late]), 0.0);
    wait_ms(2790).await;
    assert_eq!(r.now().phase, Phase::Choosing);
    wait_ms(20).await;
    assert_eq!(r.loaded(), ["720p"]);

    let r = rig();
    let down = addon(
        "p",
        Tier::Primary,
        &fake(10, Err(TransportError::Connection)),
    );
    r.engine().play_best(r.title(vec![down]), 0.0);
    wait_ms(20).await;
    assert_eq!(r.now().phase, Phase::Failed);
    assert!(r.now().failures.is_empty() && r.now().offered_stream_id.is_none());
}

#[tokio::test(start_paused = true)]
async fn error_moves_on_at_once() {
    let r = rig();
    r.play(&["1080p a", "1080p b"]).await;
    r.fail().await;
    assert_eq!(r.loaded().len(), 2);
    assert_eq!((r.now().phase, r.now().attempt), (Phase::Fallback, 2));
    r.first_frame().await;
    assert_eq!(r.now().phase, Phase::Playing);
    assert_eq!(r.messages(), ["The server replied with error 403."]);
}

#[tokio::test(start_paused = true)]
async fn no_first_frame_moves_on_at_6_s() {
    let r = rig();
    r.play(&["1080p a", "1080p b"]).await;
    r.send(Event::Opened { load_id: 1 });
    wait_ms(5990).await;
    assert_eq!(r.loaded().len(), 1);
    wait_ms(20).await;
    assert_eq!(r.loaded().len(), 2);
    assert_eq!(r.messages(), ["The server did not respond in time."]);
}

#[tokio::test(start_paused = true)]
async fn torrent_gets_20_s() {
    let reply = json!({"streams": [
        {"name": "1080p", "infoHash": HASH}, {"name": "720p", "url": "https://c.example/720p"}
    ]});
    let mut context = context();
    context.filters = Filters {
        allow_torrents: true,
        ..Filters::default()
    };
    for (torrents, first) in [(true, HASH), (false, "720p")] {
        let source: Option<Arc<dyn TorrentSource>> = torrents.then(|| Arc::new(FakeTorrents) as _);
        let r = rig_with(source);
        let addons = vec![addon("p", Tier::Primary, &fake(0, Ok(reply.clone())))];
        let title = r.title_in(addons, context.clone());
        settle().await;
        let id = id_of(&title, if torrents { "1080p" } else { "720p" });
        if torrents {
            r.engine().play_stream(title, &id, 0.0);
        } else {
            r.engine().play_best(title, 0.0);
        }
        wait_ms(1100).await;
        assert_eq!(r.loaded(), [first]);
        if torrents {
            wait_ms(18_800).await;
            assert_eq!(r.now().phase, Phase::Opening);
            wait_ms(200).await;
            assert_eq!(r.now().phase, Phase::Failed);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn next_candidate_is_probed_at_3_s() {
    let r = rig();
    r.play(&["1080p a", "1080p b", "1080p c"]).await;
    let first = r.loaded()[0].clone();
    wait_ms(2990).await;
    let before = r.prober.calls().len();
    // Whichever comes next is dead; the one after it must be used.
    let order = ["1080p a", "1080p b", "1080p c"].map(|n| n.replace(' ', "-"));
    for path in &order {
        r.prober.fail(path);
    }
    wait_ms(20).await;
    let calls = r.prober.calls();
    assert_eq!(calls.len(), before + 1);
    let probed = calls.last().unwrap().clone();
    assert_ne!(probed, first);
    wait_ms(3000).await;
    assert_eq!(r.loaded().len(), 2);
    assert_ne!(r.loaded()[1], probed);
}

#[tokio::test(start_paused = true)]
async fn stale_resolved_address_retries_original() {
    let r = rig();
    let resolved = ProbeOk {
        ms: 10,
        resolved: "https://edge.example/resolved".parse().unwrap(),
        keeps_headers: true,
    };
    r.prober.answer("1080p", 0, Ok(resolved));
    let title = r.simple(&["1080p"]);
    wait_ms(1000).await;
    r.engine().play_best(title, 0.0);
    settle().await;
    assert_eq!(r.loaded(), ["resolved"]);
    wait_ms(2000).await;
    r.fail().await;
    assert_eq!(r.loaded(), ["resolved", "1080p"]);
    assert_eq!(r.now().attempt, 1);
    assert!(r.now().failures.is_empty());
    wait_ms(4010).await;
    assert_eq!(r.now().phase, Phase::Failed, "both share one time limit");
    assert_eq!(r.messages().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn four_failures_then_stops() {
    let r = rig();
    r.play(&["1080p a", "1080p b", "1080p c", "1080p SECRET", "1080p e"])
        .await;
    for _ in 0..4 {
        r.fail().await;
    }
    assert_eq!(r.loaded().len(), 4);
    let now = r.now();
    assert_eq!(now.phase, Phase::Failed);
    assert_eq!(now.failures.len(), 4);
    assert!(now.offered_stream_id.is_some());
    assert!(!format!("{now:?}").contains("cdn.example"));
    r.engine().try_next();
    settle().await;
    assert_eq!(r.loaded().len(), 5);
    assert_eq!((r.now().phase, r.now().attempt), (Phase::Opening, 1));
}

#[tokio::test(start_paused = true)]
async fn asks_skipped_addons_before_giving_up() {
    let r = rig();
    let good = ["⚡ 1080p a", "1080p b", "1080p c"];
    let title = r.title(vec![
        addon("p", Tier::Primary, &fake(0, streams(&good))),
        addon("b", Tier::Backup, &fake(1000, streams(&["1080p z"]))),
    ]);
    wait_ms(100).await;
    r.engine().play_best(title, 0.0);
    settle().await;
    for _ in 0..3 {
        r.fail().await;
    }
    assert_eq!(r.now().phase, Phase::Fallback);
    wait_ms(1010).await;
    assert_eq!(r.loaded().last().unwrap(), "1080p-z");
}

#[tokio::test(start_paused = true)]
async fn chosen_source_is_not_replaced() {
    let r = rig();
    let title = r.simple(&["1080p a", "720p b"]);
    settle().await;
    let id = id_of(&title, "720p b");
    r.engine().play_stream(title, &id, 5.0);
    settle().await;
    assert_eq!(r.loaded(), ["720p-b"]);
    r.fail().await;
    assert_eq!(r.now().phase, Phase::Failed);
    assert_eq!(r.loaded().len(), 1);
    assert!(r.now().offered_stream_id.is_some());
    r.engine().try_next();
    settle().await;
    assert_eq!(r.loaded(), ["720p-b", "1080p-a"]);
    assert_eq!(r.player.loads.lock().unwrap()[1].1.start_seconds, 5.0);
}

#[tokio::test(start_paused = true)]
async fn chosen_source_may_be_hidden_or_failed() {
    let r = rig();
    let mut context = context();
    context.filters.blocked_words = vec!["odd".into()];
    r.prober.fail("1080p-odd");
    let addons = vec![addon("p", Tier::Primary, &fake(0, streams(&["1080p odd"])))];
    let title = r.title_in(addons, context);
    settle().await;
    let id = id_of(&title, "1080p odd");
    r.engine().play_stream(title, &id, 0.0);
    settle().await;
    assert_eq!(r.loaded(), ["1080p-odd"]);
}

#[tokio::test(start_paused = true)]
async fn youtube_is_never_auto_started() {
    let r = rig();
    let reply = json!({"streams": [{"name": "1080p", "ytId": "abcdefghijk"}]});
    let title = r.title(vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))]);
    settle().await;
    r.engine().play_best(title, 0.0);
    settle().await;
    assert_eq!(r.now().phase, Phase::Failed);
    assert!(r.loaded().is_empty());
}

#[tokio::test(start_paused = true)]
async fn placeholder_is_rejected() {
    for (runtime, rejected) in [(Some(6000), true), (None, false), (Some(600), false)] {
        for shown_first in [false, true] {
            let r = rig();
            let mut title = r.simple(&["1080p a", "1080p b"]);
            title.runtime = runtime.map(Duration::from_secs);
            settle().await;
            r.engine().play_best(title, 0.0);
            settle().await;
            if shown_first {
                r.first_frame().await;
                r.at(3.0).await;
            }
            r.duration(60.0).await;
            let want = if rejected { 2 } else { 1 };
            assert_eq!(r.loaded().len(), want, "{runtime:?} {shown_first}");
            if rejected {
                assert!(r.messages()[0].contains("placeholder"));
                assert_eq!(r.now().phase, Phase::Fallback);
                let next = r.player.loads.lock().unwrap()[1].1.start_seconds;
                assert_eq!(next, 0.0, "time spent in the placeholder does not count");
            }
        }
    }
}

#[tokio::test(start_paused = true)]
async fn cancel_then_play_another() {
    let r = rig();
    let slow = addon("p", Tier::Primary, &fake(500, streams(&["1080p old"])));
    r.engine().play_best(r.title(vec![slow]), 0.0);
    wait_ms(100).await;
    r.engine().stop();
    settle().await;
    assert_eq!(r.now().phase, Phase::Idle);
    r.play(&["1080p new"]).await;
    let session = r.now().session_id;
    r.first_frame().await;
    r.play(&["1080p third", "1080p fourth"]).await;
    assert_ne!(r.now().session_id, session);
    // Late news about the replaced video.
    r.send(Event::Failed {
        load_id: 1,
        reason: FailReason::Refused,
    });
    r.send(Event::Duration {
        load_id: 1,
        seconds: 5.0,
    });
    r.send(Event::FirstFrame { load_id: 1 });
    wait_ms(1000).await;
    assert_eq!(r.now().phase, Phase::Opening);
    assert_eq!(r.loaded().len(), 2);
    assert!(!r.loaded().contains(&"1080p-old".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn playing_another_title_stops_the_first_at_once() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.first_frame().await;
    assert!(r.player.calls.lock().unwrap().is_empty());
    let slow = addon("p", Tier::Primary, &fake(500, streams(&["1080p"])));
    r.engine().play_best(r.title(vec![slow]), 0.0);
    settle().await;
    assert_eq!(*r.player.calls.lock().unwrap(), ["stop"]);
}

#[tokio::test(start_paused = true)]
async fn player_refusing_to_load_counts_as_failure() {
    let r = rig();
    *r.player.refuse.lock().unwrap() = vec!["1080p-a".into(), "1080p-b".into()];
    r.play(&["1080p a", "1080p b", "720p"]).await;
    assert_eq!(r.loaded(), ["720p"]);
    assert_eq!(r.now().failures.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn timing_is_recorded() {
    let r = rig();
    let title = r.simple(&["1080p a", "1080p b"]);
    settle().await;
    r.engine().play_best(title, 0.0);
    wait_ms(1000).await;
    r.send(Event::Failed {
        load_id: 1,
        reason: FailReason::Refused,
    });
    wait_ms(300).await;
    r.send(Event::Opened { load_id: 2 });
    wait_ms(200).await;
    r.send(Event::FirstFrame { load_id: 2 });
    wait_ms(10).await;
    let timing = r.now().timing.unwrap();
    assert_eq!((timing.chosen_ms, timing.load_sent_ms), (1000, 1000));
    assert_eq!(
        (timing.opened_ms, timing.first_frame_ms),
        (Some(1300), Some(1500))
    );
    assert_eq!(timing.attempts, 2);
    tokio::time::resume();
    for _ in 0..100 {
        if !r.history.recent(5).unwrap().is_empty() {
            break;
        }
        wait_ms(10).await;
    }
    let saved = r.history.recent(5).unwrap();
    assert_eq!(saved.len(), 1);
    assert_eq!(
        (saved[0].install_id.as_str(), saved[0].host.as_str()),
        ("p", "cdn.example")
    );
    assert_eq!(saved[0].timing, timing);
}

#[tokio::test(start_paused = true)]
async fn position_updates_at_most_four_per_second() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.first_frame().await;
    r.duration(6000.0).await;
    let before = r.now().revision;
    for n in 0..100 {
        r.send(Event::Position {
            load_id: 1,
            seconds: f64::from(n) / 100.0,
        });
        wait_ms(10).await;
    }
    let updates = r.now().revision - before;
    assert!((3..=5).contains(&updates), "{updates}");
    assert!(r.now().position_ms >= 700);
    assert_eq!(r.now().duration_ms, Some(6_000_000));
}

#[tokio::test(start_paused = true)]
async fn pausing_buffering_and_seeking_are_shown() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.first_frame().await;
    r.engine().set_paused(true);
    r.engine().seek_to(50.0);
    settle().await;
    assert_eq!(*r.player.calls.lock().unwrap(), ["paused true", "seek 50"]);
    assert_eq!(r.now().position_ms, 50_000);
    r.send(Event::Paused { paused: true });
    settle().await;
    assert_eq!(r.now().phase, Phase::Paused);
    r.send(Event::Paused { paused: false });
    r.send(Event::Buffering {
        load_id: 1,
        buffering: true,
    });
    settle().await;
    assert_eq!(r.now().phase, Phase::Buffering);
}

#[tokio::test(start_paused = true)]
async fn a_new_title_does_not_start_paused() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.first_frame().await;
    r.send(Event::Paused { paused: true });
    settle().await;
    r.play(&["1080p"]).await;
    let calls = r.player.calls.lock().unwrap().clone();
    assert_eq!(calls, ["stop", "paused false"]);
}

#[tokio::test(start_paused = true)]
async fn dropping_engine_stops_player() {
    let mut r = rig();
    r.play(&["1080p"]).await;
    r.engine = None;
    settle().await;
    assert_eq!(*r.player.calls.lock().unwrap(), ["stop"]);
}

#[tokio::test(start_paused = true)]
async fn ending_without_a_picture_is_a_failure() {
    let r = rig();
    r.play(&["1080p a", "1080p b"]).await;
    r.send(Event::Ended { load_id: 1 });
    settle().await;
    assert_eq!(r.loaded().len(), 2);
    assert_eq!(r.messages(), ["The link did not contain a video."]);
}

#[tokio::test(start_paused = true)]
async fn seeking_while_starting_is_applied_later() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.engine().seek_to(300.0);
    settle().await;
    assert!(r.player.calls.lock().unwrap().is_empty());
    r.at(0.0).await;
    r.first_frame().await;
    assert_eq!(*r.player.calls.lock().unwrap(), ["seek 300"]);
    assert_eq!(r.now().position_ms, 300_000);
}
