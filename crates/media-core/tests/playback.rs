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
    model::Video,
    playback::{
        Autoplay, Engine, OpenTitle, PlaybackPhase as Phase, PlaybackSnapshot, TitleOpener,
        TorrentNotice, TorrentUse, TrackPreference,
        choose::{first_video, next_video, previous_video},
    },
    player::{
        Chapter, FailReason, LoadRequest, OpenTorrent, Player, PlayerError, PlayerEvent as Event,
        SubtitleFile, SubtitleStyle, TorrentActivity, TorrentRequest, TorrentSource, Track,
        TrackKind,
    },
    prepare::Preparer,
    probe::ProbeOk,
    ranking::{Filters, Quality, RankContext},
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
    fn set_volume(&self, percent: u8) -> Result<(), PlayerError> {
        self.called(format!("volume {percent}"));
        Ok(())
    }
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.called(format!("muted {muted}"));
        Ok(())
    }
    fn set_speed(&self, speed: f64) -> Result<(), PlayerError> {
        self.called(format!("speed {speed}"));
        Ok(())
    }
    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), PlayerError> {
        self.called(format!("{kind:?} {id:?}"));
        Ok(())
    }
    fn add_subtitle(&self, file: &SubtitleFile) -> Result<(), PlayerError> {
        self.called(format!("add {}", file.path.display()));
        Ok(())
    }
    fn set_subtitle_delay(&self, seconds: f64) -> Result<(), PlayerError> {
        self.called(format!("delay {seconds}"));
        Ok(())
    }
    fn set_subtitle_scale(&self, scale: f64) -> Result<(), PlayerError> {
        self.called(format!("scale {scale}"));
        Ok(())
    }
    fn set_hardware_decoding(&self, on: bool) -> Result<(), PlayerError> {
        self.called(format!("hardware {on}"));
        Ok(())
    }
    fn set_subtitle_style(&self, style: SubtitleStyle) -> Result<(), PlayerError> {
        let SubtitleStyle { yellow, boxed } = style;
        self.called(format!("yellow {yellow} boxed {boxed}"));
        Ok(())
    }
}

/// Opens torrents after a second, and counts them.
#[derive(Default)]
struct FakeTorrents {
    asked: Mutex<u32>,
    closed: Arc<Mutex<u32>>,
    activity: Arc<Mutex<TorrentActivity>>,
}

struct FakeTorrent {
    url: Url,
    closed: Arc<Mutex<u32>>,
    activity: Arc<Mutex<TorrentActivity>>,
}

impl OpenTorrent for FakeTorrent {
    fn url(&self) -> Url {
        self.url.clone()
    }
    fn activity(&self) -> TorrentActivity {
        *self.activity.lock().unwrap()
    }

    fn is_alive(&self) -> bool {
        true
    }
}

impl Drop for FakeTorrent {
    fn drop(&mut self) {
        *self.closed.lock().unwrap() += 1;
    }
}

#[async_trait]
impl TorrentSource for FakeTorrents {
    async fn open(&self, request: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        *self.asked.lock().unwrap() += 1;
        // Counts as closed, too, when it is given up on the way.
        let torrent = FakeTorrent {
            url: format!("http://127.0.0.1:9/{}", request.info_hash)
                .parse()
                .unwrap(),
            closed: self.closed.clone(),
            activity: self.activity.clone(),
        };
        sleep(Duration::from_secs(1)).await;
        Ok(Arc::new(torrent))
    }

    fn progress(&self, _: &str) -> Option<TorrentActivity> {
        None
    }
}

impl FakeTorrents {
    /// How many were asked for, and how many of them were given back.
    fn counts(&self) -> (u32, u32) {
        (*self.asked.lock().unwrap(), *self.closed.lock().unwrap())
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
            resume_at: 0.0,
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
        self.wait_out_reopening().await;
    }

    async fn wait_out_reopening(&self) {
        if self.now().phase == Phase::Reconnecting {
            wait_ms(510).await;
        }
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
        let source = Arc::new(FakeTorrents::default());
        let r = rig_with(torrents.then_some(source as _));
        r.engine().set_torrent_use(TorrentUse::On);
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
    // The other two are not tested before, because they are not ready.
    let link = |name, path| json!({"name": name, "url": format!("https://c.example/{path}")});
    let reply = json!({"streams": [
        link("1080p", "1080p-a"),
        link("[RD download] 1080p", "1080p-b"),
        link("[RD download] 1080p", "1080p-c"),
    ]});
    let title = r.title(vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))]);
    settle().await;
    r.engine().play_best(title, 0.0);
    settle().await;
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

impl Rig {
    /// Plays the best of these and reaches the given position.
    async fn playing(&self, names: &[&str], seconds: f64) {
        self.play(names).await;
        wait_ms(500).await; // The usual test of the leader is over.
        self.first_frame().await;
        self.duration(6000.0).await;
        self.at(seconds).await;
    }

    fn last_start(&self) -> f64 {
        self.player
            .loads
            .lock()
            .unwrap()
            .last()
            .unwrap()
            .1
            .start_seconds
    }

    /// The available qualities.
    fn offered(&self) -> Vec<Quality> {
        let qualities = self.now().qualities;
        qualities
            .iter()
            .filter(|q| q.available)
            .map(|q| q.value)
            .collect()
    }
}

#[tokio::test(start_paused = true)]
async fn lost_connection_reloads_same_link() {
    let r = rig();
    r.playing(&["1080p a", "1080p b"], 600.0).await;
    let stream = r.now().stream_id;
    r.fail().await;
    assert_eq!(r.loaded()[1], r.loaded()[0]);
    assert_eq!(r.last_start(), 600.0);
    assert_eq!(
        (r.now().phase, r.now().stream_id),
        (Phase::Reconnecting, stream)
    );
    r.first_frame().await;
    assert_eq!(r.now().phase, Phase::Playing);
    assert!(r.now().failures.is_empty());
}

#[tokio::test(start_paused = true)]
async fn second_loss_moves_to_next_source() {
    for back_first in [true, false] {
        let r = rig();
        r.playing(&["1080p a", "1080p b"], 600.0).await;
        r.fail().await;
        if back_first {
            r.first_frame().await;
            r.at(630.0).await;
            wait_ms(30_000).await;
        }
        r.fail().await;
        assert_ne!(r.loaded()[2], r.loaded()[0]);
        assert_eq!(r.last_start(), if back_first { 630.0 } else { 600.0 });
        assert_eq!((r.now().phase, r.now().attempt), (Phase::Fallback, 1));
        assert_eq!(r.now().failures.len(), 1);
    }
}

#[tokio::test(start_paused = true)]
async fn allowance_returns_after_60_s_playing() {
    let r = rig();
    r.playing(&["1080p a", "1080p b"], 600.0).await;
    r.fail().await;
    r.first_frame().await;
    wait_ms(61_000).await;
    r.fail().await;
    assert_eq!(r.now().phase, Phase::Reconnecting);
    assert_eq!(r.loaded()[2], r.loaded()[0]);
}

#[tokio::test(start_paused = true)]
async fn early_end_is_a_lost_connection() {
    for (at, duration, lost) in [
        (600.0, Some(6000.0), true),
        (5980.0, Some(6000.0), false),
        (600.0, None, false),
    ] {
        let r = rig();
        r.play(&["1080p"]).await;
        r.first_frame().await;
        if let Some(duration) = duration {
            r.duration(duration).await;
        }
        r.at(at).await;
        r.send(Event::Ended { load_id: 1 });
        settle().await;
        let want = if lost {
            Phase::Reconnecting
        } else {
            Phase::Ended
        };
        assert_eq!(r.now().phase, want, "{at} {duration:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn loss_after_a_seek_uses_the_new_position() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.engine().seek_to(3000.0);
    settle().await;
    r.fail().await;
    assert_eq!(r.last_start(), 3000.0);
}

/// After a dead link, mpv goes to the end of what it has, says so, and ends. Seen on Windows.
#[tokio::test(start_paused = true)]
async fn a_jump_after_the_link_died_is_not_forgotten() {
    let r = rig();
    r.playing(&["1080p", "720p"], 5.0).await;
    r.duration(200.0).await;
    r.engine().seek_to(150.0);
    settle().await;
    let load_id = 1;
    r.at(150.017).await;
    r.send(Event::Seeking {
        load_id,
        seeking: true,
    });
    r.at(73.958).await;
    r.send(Event::Seeking {
        load_id,
        seeking: false,
    });
    r.send(Event::Ended { load_id });
    settle().await;
    r.wait_out_reopening().await;
    assert_eq!(r.last_start(), 150.0);
    // The link is gone, so the next source goes on there as well.
    r.fail().await;
    assert_eq!(r.loaded().last().unwrap(), "720p");
    assert_eq!(r.last_start(), 150.0);
}

#[tokio::test(start_paused = true)]
async fn a_jump_counts_only_until_it_plays_on() {
    // With and without word of the jump: a quick one can be over before mpv tells.
    for told in [true, false] {
        let r = rig();
        r.playing(&["1080p"], 5.0).await;
        r.engine().seek_to(150.0);
        settle().await;
        if told {
            for seeking in [true, false] {
                r.send(Event::Seeking {
                    load_id: 1,
                    seeking,
                });
            }
        }
        r.at(150.0).await;
        wait_ms(5000).await;
        r.at(155.0).await;
        r.fail().await;
        assert_eq!(r.last_start(), 155.0, "{told}");
    }
}

#[tokio::test(start_paused = true)]
async fn chosen_source_lost_twice_is_offered() {
    let r = rig();
    let title = r.simple(&["1080p a", "720p b"]);
    settle().await;
    let id = id_of(&title, "720p b");
    r.engine().play_stream(title, &id, 0.0);
    settle().await;
    r.first_frame().await;
    r.at(100.0).await;
    r.fail().await;
    assert_eq!(r.loaded(), ["720p-b", "720p-b"]);
    // It was tested meanwhile, so the addon's own link gets a chance too.
    r.fail().await;
    r.fail().await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Failed, 3));
    r.engine().try_next();
    settle().await;
    assert_eq!(r.loaded()[3], "1080p-a");
    assert_eq!(r.last_start(), 100.0);
}

#[tokio::test(start_paused = true)]
async fn paused_playback_stays_paused_after_reload() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.send(Event::Paused { paused: true });
    r.fail().await;
    r.first_frame().await;
    assert_eq!(r.now().phase, Phase::Paused);
    let calls = r.player.calls.lock().unwrap().clone();
    assert!(!calls.iter().any(|c| c.starts_with("paused")), "{calls:?}");
}

#[tokio::test(start_paused = true)]
async fn quality_switch_keeps_old_until_tested() {
    let r = rig();
    r.prober.answer("720p-b", 700, Err(FailReason::Refused));
    let ok = ProbeOk {
        ms: 700,
        resolved: "https://cdn.example/720p-c".parse().unwrap(),
        keeps_headers: true,
    };
    r.prober.answer("720p-c", 700, Ok(ok));
    r.playing(&["1080p", "720p b", "720p c"], 600.0).await;
    let old = r.now().stream_id;
    r.engine().set_quality(Quality::Fixed(720));
    settle().await;
    assert_eq!((r.now().phase, r.now().stream_id), (Phase::Switching, old));
    assert_eq!(r.now().quality, Quality::Fixed(720));
    r.at(600.5).await;
    wait_ms(900).await;
    // Position at the moment of loading, not of choosing.
    assert_eq!(r.loaded(), ["1080p", "720p-c"]);
    assert_eq!(r.last_start(), 600.5);
    assert_eq!(r.now().phase, Phase::Switching);
    assert!(!r.player.calls.lock().unwrap().contains(&"stop".to_owned()));
    r.first_frame().await;
    assert_eq!(r.now().phase, Phase::Playing);
    assert_eq!(r.now().notice, None);
}

#[tokio::test(start_paused = true)]
async fn failed_quality_switch_keeps_playing() {
    let r = rig();
    // Twelve are tested by themselves, which leaves six.
    let mut names = vec!["1080p".to_owned()];
    for n in 1..=17 {
        r.prober.fail(&format!("720p-{n}"));
        names.push(format!("720p {n}"));
    }
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    r.playing(&names, 600.0).await;
    wait_ms(1000).await;
    let tests = r.prober.calls().len();
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(1000).await;
    assert_eq!(r.prober.calls().len() - tests, 4);
    assert_eq!(r.loaded(), ["1080p"]);
    let now = r.now();
    assert_eq!((now.phase, now.quality), (Phase::Playing, Quality::Auto));
    assert!(now.notice.is_some());
}

#[tokio::test(start_paused = true)]
async fn new_source_never_starts_returns_to_old() {
    let r = rig();
    r.playing(&["1080p", "720p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(200).await;
    assert_eq!(r.loaded(), ["1080p", "720p"]);
    r.at(0.0).await; // A new file can report zero before it reaches its start.
    wait_ms(6000).await;
    assert_eq!(r.loaded(), ["1080p", "720p", "1080p"]);
    assert_eq!(r.last_start(), 600.0);
    r.first_frame().await;
    let now = r.now();
    assert_eq!((now.phase, now.quality), (Phase::Playing, Quality::Auto));
    assert!(now.notice.is_some());
}

#[tokio::test(start_paused = true)]
async fn quality_choice_waits_for_skipped_addons() {
    let r = rig();
    let good = ["⚡ 1080p a", "1080p b", "1080p c"];
    let title = r.title(vec![
        addon("p", Tier::Primary, &fake(0, streams(&good))),
        addon("b", Tier::Backup, &fake(1000, streams(&["2160p"]))),
    ]);
    settle().await;
    r.engine().play_best(title, 0.0);
    settle().await;
    r.first_frame().await;
    assert_eq!(r.offered(), [Quality::Auto, Quality::Fixed(1080)]);
    r.engine().set_quality(Quality::Fixed(2160));
    wait_ms(900).await;
    assert_eq!(r.now().phase, Phase::Switching);
    wait_ms(300).await;
    assert_eq!(r.loaded().last().unwrap(), "2160p");
}

#[tokio::test(start_paused = true)]
async fn choosing_twice_uses_the_last_choice() {
    let r = rig();
    r.prober.answer("720p", 5000, Err(FailReason::TimedOut));
    r.playing(&["1080p", "720p", "480p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(50).await;
    r.engine().set_quality(Quality::Lower);
    wait_ms(500).await;
    assert_eq!(r.loaded(), ["1080p", "480p"]);
}

#[tokio::test(start_paused = true)]
async fn choosing_what_already_plays_changes_nothing() {
    let r = rig();
    r.playing(&["1080p a", "1080p b", "720p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(1080));
    wait_ms(500).await;
    r.engine().set_quality(Quality::Auto);
    wait_ms(500).await;
    assert_eq!(r.loaded().len(), 1);
    assert_eq!((r.now().phase, r.now().notice), (Phase::Playing, None));
}

#[tokio::test(start_paused = true)]
async fn missing_quality_is_explained() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(2160));
    wait_ms(500).await;
    assert_eq!(r.now().phase, Phase::Playing);
    assert_eq!(
        r.now().notice.as_deref(),
        Some("No source at this quality.")
    );
}

#[tokio::test(start_paused = true)]
async fn quality_chosen_while_starting_restarts_the_choice() {
    let r = rig();
    r.play(&["1080p", "720p"]).await;
    r.engine().set_quality(Quality::Fixed(720));
    settle().await;
    assert_eq!(r.loaded(), ["1080p", "720p"]);
    assert_eq!((r.now().phase, r.now().attempt), (Phase::Opening, 1));
}

#[tokio::test(start_paused = true)]
async fn losing_the_old_source_during_a_switch_goes_to_the_new_one() {
    let r = rig();
    r.prober.answer("720p", 5000, Err(FailReason::TimedOut));
    r.playing(&["1080p", "720p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(720));
    settle().await;
    r.fail().await;
    assert_eq!(r.loaded(), ["1080p", "720p"]);
    assert_eq!(r.last_start(), 600.0);
}

#[tokio::test(start_paused = true)]
async fn switching_to_a_chosen_source() {
    let r = rig();
    let title = r.simple(&["1080p a", "720p b", "720p c"]);
    settle().await;
    let (b, c) = (id_of(&title, "720p b"), id_of(&title, "720p c"));
    r.prober.fail("720p-c");
    r.engine().play_best(title, 0.0);
    settle().await;
    r.first_frame().await;
    r.at(50.0).await;
    r.engine().switch_stream(&c);
    wait_ms(500).await;
    assert_eq!(r.loaded(), ["1080p-a"]);
    assert!(r.now().notice.unwrap().contains("error 403"));
    r.engine().switch_stream(&b);
    wait_ms(500).await;
    assert_eq!(r.loaded(), ["1080p-a", "720p-b"]);
    assert_eq!(r.last_start(), 50.0);
    assert_eq!(r.now().notice, None);
    r.first_frame().await;
    // It is now the user's choice, so it is not replaced.
    r.fail().await;
    r.fail().await;
    assert_eq!(r.now().phase, Phase::Failed);
}

#[tokio::test(start_paused = true)]
async fn quality_options_say_why_unavailable() {
    let r = rig();
    let mut context = context();
    context.filters.max_resolution = Some(1080);
    let names = ["2160p", "1080p", "480p"];
    let addons = vec![addon("p", Tier::Primary, &fake(0, streams(&names)))];
    let title = r.title_in(addons, context);
    settle().await;
    r.engine().play_best(title, 0.0);
    settle().await;
    let qualities = r.now().qualities;
    let reason = |value| {
        let found = qualities.iter().find(|q| q.value == value).unwrap();
        found.reason.clone()
    };
    assert_eq!(qualities.len(), 6);
    assert_eq!(
        r.offered(),
        [Quality::Auto, Quality::Fixed(1080), Quality::Lower]
    );
    assert_eq!(
        reason(Quality::Fixed(2160)).unwrap(),
        "Hidden by your filters"
    );
    assert_eq!(
        reason(Quality::Fixed(720)).unwrap(),
        "No source at this quality"
    );
    assert_eq!(reason(Quality::Auto), None);
}

#[tokio::test(start_paused = true)]
async fn quality_lasts_for_this_title_only() {
    let r = rig();
    r.playing(&["1080p", "720p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(500).await;
    r.play(&["1080p", "720p"]).await;
    assert_eq!(r.now().quality, Quality::Auto);
    assert_eq!(r.loaded().last().unwrap(), "1080p");
}

fn video(id: &str, season: Option<u32>, episode: Option<u32>, released: Option<&str>) -> Video {
    Video {
        id: id.into(),
        title: format!("Title {id}"),
        season,
        episode,
        released: released.map(Into::into),
        thumbnail: None,
        overview: None,
        streams: None,
    }
}

#[test]
fn next_video_rules() {
    let v = |id: &str, s, e| video(id, Some(s), Some(e), Some("2020-01-01T00:00:00.000Z"));
    let mut list = vec![
        v("s2e1", 2, 1),
        v("s1e2", 1, 2),
        v("s0e1", 0, 1),
        v("s1e1", 1, 1),
        v("s0e2", 0, 2),
    ];
    list.push(video(
        "s2e2",
        Some(2),
        Some(2),
        Some("2030-01-01T00:00:00.000Z"),
    ));
    list.push(video("s2e3", Some(2), Some(3), None));
    let next = |id| next_video(&list, id, "2026-12-24").map(|v| v.id.as_str());
    assert_eq!(next("s1e1"), Some("s1e2"));
    assert_eq!(next("s1e2"), Some("s2e1"), "into the next season");
    assert_eq!(
        next("s2e1"),
        Some("s2e3"),
        "unreleased is skipped, unknown is not"
    );
    assert_eq!(next("s2e3"), None);
    assert_eq!(next("s0e1"), Some("s0e2"));
    assert_eq!(next("s0e2"), None, "specials do not lead into the series");
    assert_eq!(next("other"), None);
    assert_eq!(next_video(&list, "s2e1", "2030-01-01").unwrap().id, "s2e2");

    let plain = [video("a", None, None, None), video("b", None, None, None)];
    assert_eq!(next_video(&plain, "a", "2026-12-24").unwrap().id, "b");
    assert!(next_video(&plain, "b", "2026-12-24").is_none());
}

#[test]
fn first_and_previous_video_rules() {
    let old = Some("2020-01-01T00:00:00.000Z");
    let v = |id: &str, s, e, released| video(id, Some(s), Some(e), released);
    let list = [
        v("s0e1", 0, 1, old),
        v("s1e1", 1, 1, Some("2030-01-01")),
        v("s1e3", 1, 3, old),
        v("s1e2", 1, 2, None),
        v("s2e1", 2, 1, old),
    ];
    let first = |list: &[Video]| first_video(list, "2026-12-24").map(|v| v.id.clone());
    assert_eq!(first(&list).as_deref(), Some("s1e2"));
    assert_eq!(
        first(&list[..2]).as_deref(),
        Some("s0e1"),
        "only a special is out"
    );
    assert_eq!(
        first(&list[1..2]).as_deref(),
        Some("s1e1"),
        "nothing is out"
    );
    assert_eq!(first(&[]), None);
    let previous = |id| previous_video(&list, id).map(|v| v.id.as_str());
    assert_eq!(previous("s2e1"), Some("s1e3"));
    assert_eq!(
        previous("s1e1"),
        None,
        "specials do not come before the series"
    );
    assert_eq!(previous("s0e1"), None);
    let plain = [video("a", None, None, None), video("b", None, None, None)];
    assert_eq!(previous_video(&plain, "b").unwrap().id, "a");
    assert!(previous_video(&plain, "a").is_none());
}

/// Opens every episode with the same sources.
struct FakeOpener {
    resume_at: f64,
    prober: Arc<FakeProber>,
    opened: Mutex<Vec<(String, RankContext)>>,
}

impl TitleOpener for FakeOpener {
    fn open(&self, video_id: &str, context: RankContext) -> OpenTitle {
        self.opened
            .lock()
            .unwrap()
            .push((video_id.into(), context.clone()));
        let reply = json!({"streams": [
            {"name": "1080p x", "url": "https://c.example/next-x"},
            {"name": "1080p g", "url": "https://c.example/next-g", "behaviorHints": {"bingeGroup": "g"}}
        ]});
        let addons = vec![addon("p", Tier::Primary, &fake(10, Ok(reply)))];
        let router = media_core::router::StreamRouter::new();
        let session = Arc::new(router.open("movie", video_id, addons, context.clone()));
        OpenTitle {
            preparer: Preparer::new(session.clone(), self.prober.clone(), true),
            session,
            runtime: Some(Duration::from_secs(3000)),
            context,
            resume_at: self.resume_at,
        }
    }
}

impl Rig {
    /// Plays the first of two episodes from a source in group "g".
    async fn episode(&self, seconds_long: f64, autoplay: bool) -> Arc<FakeOpener> {
        self.episode_before(0.0, seconds_long, autoplay).await
    }

    /// `resume_at` is where the second episode was left.
    async fn episode_before(
        &self,
        resume_at: f64,
        seconds_long: f64,
        autoplay: bool,
    ) -> Arc<FakeOpener> {
        let reply = json!({"streams": [
            {"name": "1080p", "url": "https://c.example/first", "behaviorHints": {"bingeGroup": "g"}}
        ]});
        let title = self.title(vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))]);
        settle().await;
        self.engine().play_best(title, 0.0);
        let opener = Arc::new(FakeOpener {
            resume_at,
            prober: Arc::default(),
            opened: Mutex::default(),
        });
        let videos = vec![
            video("tt1", Some(1), Some(1), None),
            video("tt1:2", Some(1), Some(2), None),
        ];
        self.engine()
            .set_series(videos, opener.clone(), "2026-12-24");
        self.engine().set_autoplay(match autoplay {
            true => Autoplay::AtTheEnd,
            false => Autoplay::Never,
        });
        settle().await;
        self.first_frame().await;
        self.duration(seconds_long).await;
        opener
    }

    async fn end(&self) {
        let load_id = self.loaded().len() as u64;
        self.send(Event::Ended { load_id });
        settle().await;
        self.wait_out_reopening().await;
    }

    fn offers_next(&self) -> bool {
        self.now().next.is_some_and(|next| next.offered)
    }

    fn countdown(&self) -> Option<u64> {
        self.now().next.and_then(|next| next.starts_in_ms)
    }
}

impl FakeOpener {
    fn count(&self) -> usize {
        self.opened.lock().unwrap().len()
    }
}

#[tokio::test(start_paused = true)]
async fn prepares_with_five_minutes_left() {
    let r = rig();
    let opener = r.episode(3000.0, true).await;
    r.engine().set_quality(Quality::Fixed(1080));
    r.at(2699.0).await;
    assert_eq!(opener.count(), 0);
    let next = r.now().next.unwrap();
    assert_eq!(
        (next.video_id.as_str(), next.label.as_str()),
        ("tt1:2", "S1 E2 · Title tt1:2")
    );
    r.at(2700.0).await;
    assert_eq!(opener.count(), 1);
    r.at(100.0).await;
    r.at(2800.0).await;
    assert_eq!(opener.count(), 1);
    let (id, context) = opener.opened.lock().unwrap()[0].clone();
    assert_eq!(
        (id.as_str(), context.quality),
        ("tt1:2", Quality::Fixed(1080))
    );
    let follow = context.follow.unwrap();
    assert_eq!(follow.binge_group.as_deref(), Some("g"));
    assert_eq!(follow.install_ids, ["p"]);
}

#[tokio::test(start_paused = true)]
async fn counts_down_after_the_end() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.at(2999.0).await;
    assert_eq!(r.countdown(), None);
    r.end().await;
    assert_eq!(r.now().phase, Phase::Ended);
    assert!((9900..=10_000).contains(&r.countdown().unwrap()));
    wait_ms(5000).await;
    assert!(
        (4900..=5100).contains(&r.countdown().unwrap()),
        "{:?}",
        r.countdown()
    );
    assert_eq!(r.loaded().len(), 1);
    wait_ms(5100).await;
    assert_eq!(r.loaded(), ["first", "next-g"]);
    assert_eq!(r.last_start(), 0.0);
    let now = r.now();
    assert_eq!((now.phase, now.position_ms), (Phase::Opening, 0));
    assert!(now.next.is_none(), "that was the last episode");
}

#[tokio::test(start_paused = true)]
async fn cancel_stays_ended() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.at(2999.0).await;
    r.end().await;
    r.engine().cancel_next();
    wait_ms(20_000).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Ended, 1));
    assert!(r.now().next.is_some() && r.countdown().is_none());
    r.engine().play_next();
    wait_ms(100).await;
    assert_eq!(r.loaded().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn next_episode_resumes() {
    let r = rig();
    r.episode_before(120.0, 3000.0, true).await;
    r.engine().play_next();
    wait_ms(100).await;
    assert_eq!(r.loaded(), ["first", "next-g"]);
    assert_eq!((r.last_start(), r.now().position_ms), (120.0, 120_000));
}

#[tokio::test(start_paused = true)]
async fn ending_before_the_first_frame_is_a_failure() {
    let r = rig();
    let title = r.simple(&["1080p a", "1080p b"]);
    settle().await;
    // Further than this shorter cut goes.
    r.engine().play_best(title, 5000.0);
    settle().await;
    let (load_id, seconds) = (1, 4000.0);
    r.send(Event::Duration { load_id, seconds });
    r.send(Event::Ended { load_id });
    settle().await;
    assert_eq!(r.now().phase, Phase::Fallback);
    assert_eq!((r.loaded().len(), r.last_start()), (2, 5000.0));
}

#[tokio::test(start_paused = true)]
async fn a_cut_that_ends_before_the_position_is_a_failure() {
    // The last one is long enough to show a picture, but not to go on watching.
    for length in [4000.0, 5000.0, 5000.5] {
        let r = rig();
        let title = r.simple(&["1080p a", "1080p b"]);
        settle().await;
        r.engine().play_best(title, 5000.0);
        settle().await;
        // mpv still shows a picture before it notices the end.
        let (load_id, seconds) = (1, length);
        r.send(Event::Opened { load_id });
        r.send(Event::Duration { load_id, seconds });
        r.send(Event::FirstFrame { load_id });
        r.send(Event::Ended { load_id });
        settle().await;
        let now = r.now();
        assert_eq!((now.phase, now.duration_ms), (Phase::Fallback, None));
        assert_eq!((r.loaded().len(), r.last_start()), (2, 5000.0));
        assert!(now.failures[0].message.contains("shorter"), "{now:?}");
    }
}

fn without(word: &str) -> Filters {
    Filters {
        blocked_words: vec![word.into()],
        ..Filters::default()
    }
}

#[tokio::test(start_paused = true)]
async fn new_filters_leave_what_plays_alone() {
    let r = rig();
    r.playing(&["1080p a", "720p dub", "720p b"], 5.0).await;
    r.engine().set_filters(without("1080p"));
    wait_ms(5000).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Playing, 1));
    r.engine().set_filters(without("dub"));
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(1000).await;
    assert_eq!(r.loaded(), ["1080p-a", "720p-b"]);
}

#[tokio::test(start_paused = true)]
async fn new_filters_reach_the_next_episode() {
    let r = rig();
    let opener = r.episode(3000.0, true).await;
    r.engine().set_filters(without("nothing"));
    r.at(2700.0).await;
    let context = opener.opened.lock().unwrap()[0].1.clone();
    assert_eq!(context.filters, without("nothing"));
    // Also when its sources are already here.
    r.engine().set_filters(without("1080p g"));
    r.engine().play_next();
    wait_ms(2000).await;
    assert_eq!(r.loaded(), ["first", "next-x"]);
}

#[tokio::test(start_paused = true)]
async fn play_next_works_before_anything_was_prepared() {
    let r = rig();
    let opener = r.episode(3000.0, true).await;
    r.at(100.0).await;
    r.engine().play_next();
    wait_ms(100).await;
    assert_eq!(opener.count(), 1);
    assert_eq!(r.loaded(), ["first", "next-g"]);
    r.engine().play_next();
    wait_ms(100).await;
    assert_eq!(r.loaded().len(), 2, "there is no third episode");
}

#[tokio::test(start_paused = true)]
async fn autoplay_off_offers_without_countdown() {
    let r = rig();
    r.episode(3000.0, false).await;
    r.at(2999.0).await;
    r.end().await;
    wait_ms(20_000).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Ended, 1));
    assert!(r.now().next.is_some() && r.countdown().is_none());
}

#[tokio::test(start_paused = true)]
async fn early_connection_loss_does_not_advance() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.at(1000.0).await;
    r.end().await;
    assert_eq!((r.now().phase, r.countdown()), (Phase::Reconnecting, None));
    assert_eq!(r.loaded(), ["first", "first"]);
}

#[tokio::test(start_paused = true)]
async fn short_episode_prepares_at_start() {
    let r = rig();
    let opener = r.episode(240.0, true).await;
    r.at(0.5).await;
    assert_eq!(opener.count(), 1);
}

#[tokio::test(start_paused = true)]
async fn another_title_forgets_the_series() {
    let r = rig();
    let opener = r.episode(3000.0, true).await;
    r.at(2900.0).await;
    r.play(&["1080p"]).await;
    r.first_frame().await;
    r.duration(3000.0).await;
    r.at(2999.0).await;
    r.end().await;
    wait_ms(11_000).await;
    assert!(r.now().next.is_none());
    assert_eq!((r.now().phase, opener.count()), (Phase::Ended, 1));
}

#[tokio::test(start_paused = true)]
async fn seeking_back_after_the_end_plays_again() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.at(2999.0).await;
    r.end().await;
    r.engine().seek_to(1200.0);
    settle().await;
    assert_eq!(r.loaded(), ["first", "first"]);
    assert_eq!(r.last_start(), 1200.0);
    assert_eq!((r.now().phase, r.countdown()), (Phase::Opening, None));
    r.first_frame().await;
    wait_ms(11_000).await;
    assert_eq!(r.now().phase, Phase::Playing);
}

#[tokio::test(start_paused = true)]
async fn choosing_a_source_after_the_end_stops_the_countdown() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.at(2999.0).await;
    r.end().await;
    let id = r.now().stream_id.unwrap();
    r.engine().switch_stream(&id);
    settle().await;
    assert_eq!(r.countdown(), None);
    r.first_frame().await;
    wait_ms(11_000).await;
    assert_eq!(r.loaded(), ["first", "first"]);
}

#[tokio::test(start_paused = true)]
async fn placeholder_does_not_lose_the_place() {
    // After a lost connection.
    let r = rig();
    r.playing(&["1080p a", "1080p b"], 3000.0).await;
    r.fail().await;
    r.duration(60.0).await;
    assert_eq!((r.loaded().len(), r.last_start()), (3, 3000.0));

    // After a quality switch.
    let r = rig();
    r.playing(&["1080p", "720p"], 3000.0).await;
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(200).await;
    r.duration(60.0).await;
    assert_eq!(r.loaded(), ["1080p", "720p", "1080p"]);
    assert_eq!(r.last_start(), 3000.0);

    // After a seek while starting.
    let r = rig();
    r.play(&["1080p a", "1080p b"]).await;
    r.engine().seek_to(300.0);
    settle().await;
    r.duration(60.0).await;
    assert_eq!((r.loaded().len(), r.last_start()), (2, 300.0));
}

#[tokio::test(start_paused = true)]
async fn changing_back_during_a_switch_returns_to_the_old_source() {
    for back in [Quality::Auto, Quality::Fixed(1080)] {
        let r = rig();
        r.playing(&["1080p", "720p"], 600.0).await;
        r.engine().set_quality(Quality::Fixed(720));
        wait_ms(200).await;
        assert_eq!(r.loaded(), ["1080p", "720p"]);
        r.engine().set_quality(back);
        wait_ms(200).await;
        assert_eq!(r.loaded(), ["1080p", "720p", "1080p"]);
        assert_eq!((r.last_start(), r.now().quality), (600.0, back));
    }
}

#[tokio::test(start_paused = true)]
async fn a_replaced_source_can_be_used_again() {
    let r = rig();
    let title = r.simple(&["1080p", "720p"]);
    settle().await;
    let id = id_of(&title, "720p");
    r.engine().play_best(title, 0.0);
    settle().await;
    r.first_frame().await;
    r.engine().switch_stream(&id);
    wait_ms(200).await;
    r.first_frame().await;
    // Again, and then the addon's own link instead of the tested address.
    for _ in 0..3 {
        r.fail().await;
    }
    assert_eq!(r.now().phase, Phase::Failed);
    r.engine().try_next();
    settle().await;
    assert_eq!(r.loaded().last().unwrap(), "1080p");
}

/// Never finds anyone to download from; counts requests still running.
#[derive(Default)]
struct EmptyTorrents(Arc<()>);

#[async_trait]
impl TorrentSource for EmptyTorrents {
    async fn open(&self, _: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        let _running = self.0.clone();
        std::future::pending().await
    }

    fn progress(&self, _: &str) -> Option<TorrentActivity> {
        None
    }
}

#[tokio::test(start_paused = true)]
async fn switching_to_a_torrent_without_peers_gives_up() {
    let torrents = Arc::new(EmptyTorrents::default());
    let r = rig_with(Some(torrents.clone()));
    r.engine().set_torrent_use(TorrentUse::On);
    let mut context = context();
    context.filters.allow_torrents = true;
    let reply = json!({"streams": [
        {"name": "1080p", "url": "https://c.example/film"}, {"name": "720p", "infoHash": HASH}
    ]});
    let title = r.title_in(
        vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))],
        context,
    );
    settle().await;
    r.engine().play_best(title, 0.0);
    settle().await;
    r.first_frame().await;
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(19_000).await;
    assert_eq!(r.now().phase, Phase::Switching);
    wait_ms(1100).await;
    assert_eq!(r.now().phase, Phase::Playing);
    assert!(r.now().notice.is_some());

    // Changing one's mind stops the search.
    r.engine().set_quality(Quality::Fixed(720));
    settle().await;
    assert_eq!(Arc::strong_count(&torrents.0), 2);
    r.engine().set_quality(Quality::Auto);
    settle().await;
    assert_eq!(Arc::strong_count(&torrents.0), 1);
}

#[tokio::test(start_paused = true)]
async fn sources_can_be_tried_again_after_an_outage() {
    for by_quality in [false, true] {
        let r = rig();
        r.playing(&["1080p", "720p"], 600.0).await;
        for _ in 0..4 {
            r.fail().await;
        }
        assert_eq!((r.now().phase, r.loaded().len()), (Phase::Failed, 4));
        assert_eq!(r.now().failures.len(), 2);
        assert!(r.now().offered_stream_id.is_some());
        if by_quality {
            r.engine().set_quality(Quality::Fixed(720));
        } else {
            r.engine().try_next();
        }
        settle().await;
        let want = if by_quality { "720p" } else { "1080p" };
        assert_eq!(r.loaded().last().unwrap(), want);
        assert_eq!(r.last_start(), 600.0);
        r.first_frame().await;
        assert_eq!(r.now().phase, Phase::Playing);
        assert_eq!(r.now().failures.len(), 1, "this one works after all");
    }
}

#[tokio::test(start_paused = true)]
async fn retrying_lists_each_source_once() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.fail().await;
    r.engine().try_next();
    settle().await;
    r.fail().await;
    assert_eq!((r.loaded().len(), r.now().failures.len()), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn choosing_an_unplayable_source_does_not_interrupt() {
    let r = rig();
    let reply = json!({"streams": [
        {"name": "1080p", "url": "https://c.example/film"}, {"name": "720p", "ytId": "abcdefghijk"}
    ]});
    let title = r.title(vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))]);
    settle().await;
    let id = id_of(&title, "720p");
    r.engine().play_best(title, 0.0);
    settle().await;
    r.first_frame().await;
    r.engine().switch_stream(&id);
    wait_ms(200).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Playing, 1));
    assert!(r.now().notice.is_some());
}

#[tokio::test(start_paused = true)]
async fn placeholder_during_a_switch_goes_to_the_new_source() {
    let r = rig();
    r.prober.answer("720p", 5000, Err(FailReason::TimedOut));
    r.play(&["1080p", "720p"]).await;
    r.first_frame().await;
    r.engine().set_quality(Quality::Fixed(720));
    settle().await;
    r.duration(60.0).await;
    assert_eq!(r.loaded(), ["1080p", "720p"]);
    r.first_frame().await;
    assert_eq!(r.now().phase, Phase::Playing);
}

#[tokio::test(start_paused = true)]
async fn ending_twice_at_the_same_place_is_the_end() {
    // The file claims 3000 s. Only near the end may a second stop count as the end.
    for (at, shown, ended) in [
        (2950.0, true, true),
        (2950.0, false, true),
        (1000.0, true, false),
    ] {
        let r = rig();
        r.episode(3000.0, true).await;
        r.at(at).await;
        r.end().await;
        assert_eq!(r.now().phase, Phase::Reconnecting);
        r.duration(3000.0).await;
        if shown {
            r.first_frame().await;
            r.at(at + 1.0).await;
        }
        r.end().await;
        assert_eq!(r.now().phase == Phase::Ended, ended, "{at} {shown}");
        assert_eq!(r.countdown().is_some(), ended);
    }
}

#[tokio::test(start_paused = true)]
async fn pausing_during_a_switch_is_visible() {
    let r = rig();
    r.prober.answer("720p", 1000, Err(FailReason::Refused));
    r.playing(&["1080p", "720p"], 600.0).await;
    r.engine().set_quality(Quality::Fixed(720));
    r.send(Event::Paused { paused: true });
    settle().await;
    assert_eq!((r.now().phase, r.now().paused), (Phase::Switching, true));
}

#[tokio::test(start_paused = true)]
async fn unlisted_source_is_explained() {
    let r = rig();
    let title = r.simple(&["1080p"]);
    settle().await;
    r.engine().play_stream(title, "nope", 0.0);
    settle().await;
    assert_eq!(r.now().phase, Phase::Failed);
    let notice = r.now().notice.unwrap();
    assert_eq!(notice, "That source is no longer listed.");
}

#[tokio::test(start_paused = true)]
async fn quality_chosen_after_the_end_is_used() {
    let r = rig();
    r.playing(&["1080p", "720p"], 5990.0).await;
    r.end().await;
    r.engine().set_quality(Quality::Fixed(720));
    r.engine().seek_to(60.0);
    settle().await;
    assert_eq!(r.loaded(), ["1080p", "720p"]);
    assert_eq!(r.last_start(), 60.0);
}

#[tokio::test(start_paused = true)]
async fn reopening_waits_briefly() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.send(Event::Ended { load_id: 1 });
    settle().await;
    wait_ms(490).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Reconnecting, 1));
    wait_ms(20).await;
    assert_eq!(r.loaded().len(), 2);
    // Stopping during the wait cancels it.
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.send(Event::Ended { load_id: 1 });
    settle().await;
    r.engine().stop();
    wait_ms(1000).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Idle, 1));
}

fn track(kind: TrackKind, id: i64, language: &str, selected: bool) -> Track {
    Track {
        id,
        kind,
        label: format!("{language} {id}"),
        language: (!language.is_empty()).then(|| language.to_owned()),
        selected,
        file: None,
    }
}

impl Rig {
    fn calls(&self) -> Vec<String> {
        self.player.calls.lock().unwrap().clone()
    }

    /// Reports the latest load's tracks: English and German sound, English subtitles.
    async fn tracks(&self) {
        let load_id = self.loaded().len() as u64;
        let tracks = vec![
            track(TrackKind::Audio, 1, "eng", true),
            track(TrackKind::Audio, 2, "deu", false),
            track(TrackKind::Subtitle, 1, "eng", true),
        ];
        self.send(Event::Tracks { load_id, tracks });
        settle().await;
    }
}

#[tokio::test(start_paused = true)]
async fn controls_reach_the_player_and_snapshot() {
    let r = rig();
    let start = r.now();
    assert_eq!((start.volume, start.muted, start.speed), (100, false, 1.0));
    r.engine().set_volume(40);
    r.engine().set_muted(true);
    settle().await;
    r.playing(&["1080p"], 5.0).await;
    r.tracks().await;
    r.engine().set_speed(1.5);
    r.engine().select_track(TrackKind::Audio, Some(2));
    r.engine().select_track(TrackKind::Subtitle, None);
    settle().await;
    let want = [
        "volume 40",
        "muted true",
        "speed 1.5",
        "Audio Some(2)",
        "Subtitle None",
    ];
    assert_eq!(r.calls(), want);
    r.send(Event::Volume { percent: 41 });
    r.send(Event::Muted { muted: true });
    r.send(Event::Speed { speed: 1.5 });
    settle().await;
    let now = r.now();
    assert_eq!((now.volume, now.muted, now.speed), (41, true, 1.5));
    assert_eq!(now.tracks.len(), 3);
}

#[tokio::test(start_paused = true)]
async fn out_of_range_values_are_limited() {
    let r = rig();
    r.engine().set_volume(150);
    for speed in [9.0, 0.01, f64::NAN] {
        r.engine().set_speed(speed);
    }
    settle().await;
    assert_eq!(
        r.calls(),
        ["volume 100", "speed 4", "speed 0.25", "speed 1"]
    );
}

#[tokio::test(start_paused = true)]
async fn speed_resets_for_a_new_title() {
    let r = rig();
    r.playing(&["1080p", "720p"], 600.0).await;
    r.send(Event::Speed { speed: 2.0 });
    r.fail().await;
    r.first_frame().await;
    r.engine().set_quality(Quality::Fixed(720));
    wait_ms(500).await;
    assert!(
        !r.calls().iter().any(|c| c.starts_with("speed")),
        "same title"
    );
    r.play(&["1080p"]).await;
    assert!(r.calls().contains(&"speed 1".to_owned()));

    // The next episode is part of the same evening.
    let r = rig();
    r.episode(3000.0, true).await;
    r.send(Event::Speed { speed: 2.0 });
    r.engine().play_next();
    wait_ms(100).await;
    assert_eq!(r.loaded().len(), 2);
    assert!(!r.calls().iter().any(|c| c.starts_with("speed")));
}

#[tokio::test(start_paused = true)]
async fn chosen_languages_survive_a_source_change() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.tracks().await;
    r.engine().select_track(TrackKind::Audio, Some(2));
    r.engine().select_track(TrackKind::Subtitle, None);
    settle().await;
    let chosen = ["Audio Some(2)", "Subtitle None"];
    let picks = |r: &Rig| -> Vec<String> {
        let calls = r.calls().into_iter();
        calls
            .filter(|c| c.starts_with("Audio") || c.starts_with("Subtitle"))
            .collect()
    };
    r.fail().await;
    r.tracks().await;
    r.tracks().await;
    assert_eq!(picks(&r), [chosen, chosen].concat(), "once per file");
    r.first_frame().await;
    r.engine().play_next();
    wait_ms(100).await;
    r.tracks().await;
    assert_eq!(picks(&r), [chosen, chosen, chosen].concat());
    // The episode before this one, too.
    r.first_frame().await;
    r.engine().play_episode(r.simple(&["1080p"]));
    settle().await;
    r.tracks().await;
    assert_eq!(picks(&r).len(), 8);
    // Another title starts fresh.
    r.play(&["1080p"]).await;
    r.tracks().await;
    assert_eq!(picks(&r).len(), 8);
}

fn subtitle_file(name: &str, language: &str) -> SubtitleFile {
    SubtitleFile {
        path: name.into(),
        label: name.into(),
        language: Some(language.into()),
    }
}

impl Rig {
    /// The calls about sound, subtitles and how they look.
    fn picks(&self) -> Vec<String> {
        let about = ["Audio", "Subtitle", "add", "delay", "scale"];
        let mut calls = self.calls();
        calls.retain(|call| about.iter().any(|start| call.starts_with(start)));
        calls
    }

    /// Reports sound, and subtitles in these languages.
    async fn subtitles(&self, languages: &[&str]) {
        let mut tracks = vec![track(TrackKind::Audio, 1, "eng", true)];
        let numbered = (1..).zip(languages);
        tracks.extend(numbered.map(|(id, l)| track(TrackKind::Subtitle, id, l, false)));
        self.report(tracks).await;
    }

    async fn report(&self, tracks: Vec<Track>) {
        let load_id = self.loaded().len() as u64;
        self.send(Event::Tracks { load_id, tracks });
        settle().await;
    }
}

#[tokio::test(start_paused = true)]
async fn a_file_is_added_again_after_a_switch() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.subtitles(&["eng"]).await;
    r.engine()
        .select_subtitle_file(subtitle_file("a.srt", "eng"));
    settle().await;
    assert_eq!(r.picks(), ["add a.srt"]);
    r.fail().await;
    assert_eq!(r.picks().len(), 1, "the new file is not open yet");
    r.subtitles(&["eng"]).await;
    r.first_frame().await;
    assert_eq!(r.picks(), ["add a.srt", "add a.srt"]);
}

#[tokio::test(start_paused = true)]
async fn a_file_picked_twice_is_added_once() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    let file = subtitle_file("a.srt", "eng");
    r.engine().select_subtitle_file(file.clone());
    settle().await;
    let mut added = track(TrackKind::Subtitle, 7, "eng", true);
    added.file = Some("a.srt".into());
    r.report(vec![track(TrackKind::Subtitle, 1, "eng", false), added])
        .await;
    r.engine().select_track(TrackKind::Subtitle, Some(1));
    r.engine().select_subtitle_file(file);
    settle().await;
    let want = ["add a.srt", "Subtitle Some(1)", "Subtitle Some(7)"];
    assert_eq!(r.picks(), want);
    // Picking its track in the list means the file as well.
    r.engine().select_track(TrackKind::Subtitle, Some(1));
    r.engine().select_track(TrackKind::Subtitle, Some(7));
    settle().await;
    r.fail().await;
    r.subtitles(&["eng"]).await;
    assert_eq!(r.picks().last().unwrap(), "add a.srt");
}

#[tokio::test(start_paused = true)]
async fn a_file_waits_for_the_video() {
    let r = rig();
    r.play(&["1080p"]).await;
    r.engine()
        .select_subtitle_file(subtitle_file("a.srt", "eng"));
    settle().await;
    assert!(r.picks().is_empty());
    // This video has neither sound nor subtitles of its own.
    r.first_frame().await;
    assert_eq!(r.picks(), ["add a.srt"]);
}

#[tokio::test(start_paused = true)]
async fn the_next_episode_keeps_only_the_language() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.subtitles(&["eng"]).await;
    r.engine()
        .select_subtitle_file(subtitle_file("a.srt", "de"));
    settle().await;
    r.engine().play_next();
    wait_ms(100).await;
    r.subtitles(&["eng", "ger"]).await;
    assert_eq!(r.picks(), ["add a.srt", "Subtitle Some(2)"]);
}

#[tokio::test(start_paused = true)]
async fn turning_subtitles_off_drops_the_file() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.subtitles(&["eng"]).await;
    r.engine()
        .select_subtitle_file(subtitle_file("a.srt", "eng"));
    r.engine().select_track(TrackKind::Subtitle, None);
    settle().await;
    r.fail().await;
    r.subtitles(&["eng"]).await;
    assert_eq!(r.picks(), ["add a.srt", "Subtitle None", "Subtitle None"]);
}

#[tokio::test(start_paused = true)]
async fn preferred_languages_apply_to_a_new_title() {
    let r = rig();
    let german = languages(&["deu"]);
    r.engine().prefer(None, german);
    r.playing(&["1080p"], 600.0).await;
    r.subtitles(&["eng", "ger"]).await;
    assert_eq!(r.picks(), ["Subtitle Some(2)"]);
    // A choice for this title is stronger.
    r.engine().select_track(TrackKind::Subtitle, Some(1));
    settle().await;
    r.fail().await;
    r.subtitles(&["eng", "ger"]).await;
    assert_eq!(r.picks()[1..], ["Subtitle Some(1)", "Subtitle Some(1)"]);
    r.engine().prefer(None, Some(TrackPreference::Off));
    r.play(&["1080p"]).await;
    r.subtitles(&["eng", "ger"]).await;
    assert_eq!(r.picks().last().unwrap(), "Subtitle None");
}

fn languages(codes: &[&str]) -> Option<TrackPreference> {
    let codes = codes.iter().map(|&code| code.to_owned()).collect();
    Some(TrackPreference::Languages(codes))
}

#[tokio::test(start_paused = true)]
async fn the_first_language_on_the_list_wins() {
    for (wanted, picks) in [
        (["dan", "eng"], &["Subtitle Some(2)"][..]),
        (["fra", "eng"], &["Subtitle Some(1)"]),
        (["fra", "spa"], &[]),
    ] {
        let r = rig();
        r.engine().prefer(None, languages(&wanted));
        r.playing(&["1080p"], 600.0).await;
        r.subtitles(&["eng", "dan"]).await;
        assert_eq!(r.picks(), picks, "{wanted:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn turning_autoplay_off_stops_a_countdown() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.at(2999.0).await;
    r.end().await;
    assert!(r.countdown().is_some());
    r.engine().set_autoplay(Autoplay::Never);
    settle().await;
    assert!(r.now().next.is_some() && r.countdown().is_none());
    // This end is over, so turning it on again starts nothing.
    r.engine().set_autoplay(Autoplay::AtTheEnd);
    wait_ms(30_000).await;
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Ended, 1));
}

#[tokio::test(start_paused = true)]
async fn decoding_and_style_reach_the_player() {
    let r = rig();
    r.engine().set_hardware_decoding(false);
    let style = SubtitleStyle {
        yellow: true,
        boxed: false,
    };
    r.engine().set_subtitle_style(style);
    settle().await;
    assert_eq!(r.calls(), ["hardware false", "yellow true boxed false"]);
}

#[tokio::test(start_paused = true)]
async fn delay_is_per_video_and_size_stays() {
    let r = rig();
    r.episode(3000.0, true).await;
    r.engine().set_subtitle_delay(-90.0);
    r.engine().set_subtitle_scale(9.0);
    settle().await;
    let now = r.now();
    assert_eq!((now.subtitle_delay, now.subtitle_scale), (-60.0, 3.0));
    r.engine().play_next();
    wait_ms(100).await;
    assert_eq!(r.picks(), ["delay -60", "scale 3", "delay 0"]);
    let now = r.now();
    assert_eq!((now.subtitle_delay, now.subtitle_scale), (0.0, 3.0));
}

#[tokio::test(start_paused = true)]
async fn delay_survives_a_source_change() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.engine().set_subtitle_delay(1.5);
    settle().await;
    r.fail().await;
    r.first_frame().await;
    assert_eq!(r.picks(), ["delay 1.5"]);
    assert_eq!(r.now().subtitle_delay, 1.5);
}

#[tokio::test(start_paused = true)]
async fn missing_language_keeps_the_files_default() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.tracks().await;
    r.engine().select_track(TrackKind::Audio, Some(2));
    settle().await;
    r.fail().await;
    let load_id = r.loaded().len() as u64;
    let tracks = vec![track(TrackKind::Audio, 1, "eng", true)];
    r.send(Event::Tracks { load_id, tracks });
    settle().await;
    assert_eq!(
        r.calls().iter().filter(|c| c.starts_with("Audio")).count(),
        1
    );
    assert_eq!(r.now().tracks.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn no_choice_means_no_track_command() {
    let r = rig();
    r.playing(&["1080p"], 600.0).await;
    r.tracks().await;
    r.fail().await;
    r.tracks().await;
    assert!(r.calls().is_empty(), "{:?}", r.calls());
}

#[tokio::test(start_paused = true)]
async fn buffer_updates_share_the_position_limit() {
    let r = rig();
    r.playing(&["1080p"], 1.0).await;
    let before = r.now().revision;
    for n in 0..100 {
        let until_seconds = 10.0 + f64::from(n);
        r.send(Event::Buffered {
            load_id: 1,
            until_seconds,
        });
        wait_ms(10).await;
    }
    let updates = r.now().revision - before;
    assert!((3..=5).contains(&updates), "{updates}");
    assert!(r.now().buffered_ms > 80_000);
    r.send(Event::Buffering {
        load_id: 1,
        buffering: true,
    });
    r.send(Event::BufferingPercent {
        load_id: 1,
        percent: 30,
    });
    wait_ms(260).await;
    assert_eq!(r.now().buffering_percent, Some(30));
    r.send(Event::Buffering {
        load_id: 1,
        buffering: false,
    });
    settle().await;
    assert_eq!(r.now().buffering_percent, None);
}

/// With torrents, and what the user said about them.
fn torrent_rig(said: TorrentUse) -> (Rig, Arc<FakeTorrents>) {
    let torrents = Arc::new(FakeTorrents::default());
    let r = rig_with(Some(torrents.clone()));
    r.engine().set_torrent_use(said);
    (r, torrents)
}

/// Names that begin with "t" are torrents, the others links.
async fn mixed(r: &Rig, names: &[&str]) -> OpenTitle {
    let streams: Vec<_> = names
        .iter()
        .enumerate()
        .map(|(n, name)| match name.starts_with('t') {
            true => {
                json!({"name": name, "infoHash": format!("{n:040}"), "description": "1080p cached"})
            }
            false => json!({"name": name, "url": format!("https://c.example/{name}")}),
        })
        .collect();
    let mut context = context();
    context.filters.allow_torrents = true;
    let reply = Ok(json!({ "streams": streams }));
    let title = r.title_in(vec![addon("p", Tier::Primary, &fake(0, reply))], context);
    settle().await;
    title
}

fn hash(n: u32) -> String {
    format!("{n:040}")
}

#[tokio::test(start_paused = true)]
async fn play_passes_over_torrents_until_accepted() {
    let (r, torrents) = torrent_rig(TorrentUse::Ask);
    r.engine().play_best(mixed(&r, &["t1", "480p"]).await, 0.0);
    wait_ms(2000).await;
    assert_eq!(r.loaded(), ["480p"]);
    assert_eq!(r.now().torrent_notice, None);
    assert_eq!(r.now().torrent, None);
    assert_eq!(torrents.counts(), (0, 0));

    let (r, _) = torrent_rig(TorrentUse::On);
    r.engine().play_best(mixed(&r, &["t1", "480p"]).await, 0.0);
    wait_ms(1100).await;
    assert_eq!(r.loaded(), [hash(0)]);
}

#[tokio::test(start_paused = true)]
async fn asks_when_only_torrents_are_left() {
    let (r, torrents) = torrent_rig(TorrentUse::Ask);
    r.engine()
        .play_best(mixed(&r, &["1080p", "t1"]).await, 30.0);
    settle().await;
    assert_eq!(r.now().torrent_notice, None);
    r.fail().await;
    let now = r.now();
    assert_eq!(now.torrent_notice, Some(TorrentNotice { stream_id: None }));
    assert_eq!(now.phase, Phase::Fallback);
    wait_ms(60_000).await;
    assert_eq!(r.now().phase, Phase::Fallback, "it waits for the answer");
    assert_eq!(torrents.counts(), (0, 0));

    r.engine().set_torrent_use(TorrentUse::On);
    wait_ms(1100).await;
    assert_eq!(r.loaded(), ["1080p", &hash(1)]);
    assert_eq!(r.now().torrent_notice, None);
    assert_eq!(r.player.loads.lock().unwrap()[1].1.start_seconds, 30.0);
}

#[tokio::test(start_paused = true)]
async fn asks_when_a_torrent_is_picked() {
    let (r, torrents) = torrent_rig(TorrentUse::Ask);
    let title = mixed(&r, &["1080p", "t1"]).await;
    let id = id_of(&title, "t1");
    r.engine().play_stream(title, &id, 0.0);
    wait_ms(30_000).await;
    let stream_id = Some(id.clone());
    assert_eq!(r.now().torrent_notice, Some(TorrentNotice { stream_id }));
    assert_eq!(r.now().phase, Phase::Choosing);
    assert_eq!((r.loaded().len(), torrents.counts()), (0, (0, 0)));

    // Its 20 seconds begin with the answer.
    r.engine().set_torrent_use(TorrentUse::On);
    wait_ms(19_900).await;
    assert_eq!(r.loaded(), [hash(1)]);
    assert_eq!(r.now().phase, Phase::Opening);
    assert_eq!(r.now().timing.unwrap().load_sent_ms, 1000);
    wait_ms(200).await;
    assert_eq!(r.now().phase, Phase::Failed);
}

#[tokio::test(start_paused = true)]
async fn declining_ends_the_wait() {
    let (r, torrents) = torrent_rig(TorrentUse::Ask);
    let title = mixed(&r, &["1080p", "t1"]).await;
    let (link, id) = (id_of(&title, "1080p"), id_of(&title, "t1"));
    r.engine().play_stream(title, &id, 0.0);
    settle().await;
    r.engine().set_torrent_use(TorrentUse::Off);
    settle().await;
    let now = r.now();
    assert_eq!((now.phase, now.torrent_notice), (Phase::Failed, None));
    assert_eq!(r.messages(), ["Torrents are turned off."]);
    assert_eq!(now.offered_stream_id, Some(link));

    let (r, _) = torrent_rig(TorrentUse::Ask);
    r.engine().play_best(mixed(&r, &["t1"]).await, 0.0);
    settle().await;
    assert!(r.now().torrent_notice.is_some());
    r.engine().set_torrent_use(TorrentUse::Off);
    settle().await;
    assert_eq!(r.now().phase, Phase::Failed);
    let told = r.now().notice;
    assert_eq!(told.as_deref(), Some("Torrents are turned off."));
    assert_eq!(torrents.counts(), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_pick_during_playback_does_not_interrupt() {
    let (r, torrents) = torrent_rig(TorrentUse::Ask);
    let title = mixed(&r, &["1080p", "t1"]).await;
    let id = id_of(&title, "t1");
    r.engine().play_best(title, 0.0);
    settle().await;
    r.first_frame().await;
    r.engine().switch_stream(&id);
    settle().await;
    let now = r.now();
    let asked = Some(TorrentNotice {
        stream_id: Some(id.clone()),
    });
    assert_eq!((now.phase, now.torrent_notice), (Phase::Playing, asked));

    // Not now, which is no answer.
    r.engine().dismiss_torrent_notice();
    settle().await;
    let now = r.now();
    assert_eq!((now.phase, now.torrent_notice), (Phase::Playing, None));

    r.engine().switch_stream(&id);
    settle().await;
    r.engine().set_torrent_use(TorrentUse::On);
    settle().await;
    assert_eq!(r.now().phase, Phase::Switching);
    assert_eq!(r.loaded(), ["1080p"]);
    wait_ms(1000).await;
    assert_eq!(r.loaded(), ["1080p", &hash(1)]);
    assert_eq!(torrents.counts(), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn stopping_while_asked_forgets_the_question() {
    for dismiss in [false, true] {
        let (r, torrents) = torrent_rig(TorrentUse::Ask);
        r.engine().play_best(mixed(&r, &["t1"]).await, 0.0);
        settle().await;
        if dismiss {
            r.engine().dismiss_torrent_notice();
        } else {
            r.engine().stop();
        }
        settle().await;
        assert_eq!(r.now().torrent_notice, None);
        assert_eq!(r.now().phase, Phase::Idle);
        r.engine().set_torrent_use(TorrentUse::On);
        wait_ms(5000).await;
        assert_eq!((r.loaded().len(), torrents.counts()), (0, (0, 0)));
    }
}

#[tokio::test(start_paused = true)]
async fn a_new_choice_replaces_the_question() {
    let (r, torrents) = torrent_rig(TorrentUse::Ask);
    let title = mixed(&r, &["1080p", "t1"]).await;
    let (link, id) = (id_of(&title, "1080p"), id_of(&title, "t1"));
    r.engine().play_stream(title, &id, 0.0);
    settle().await;
    r.engine().switch_stream(&link);
    settle().await;
    assert_eq!(r.now().torrent_notice, None);
    assert_eq!(r.loaded(), ["1080p"]);
    r.engine().set_torrent_use(TorrentUse::On);
    wait_ms(1100).await;
    assert_eq!(torrents.counts(), (0, 0));
}

#[tokio::test(start_paused = true)]
async fn a_torrent_is_closed_whenever_it_is_done() {
    for how in ["stop", "end", "failure", "fallback", "stop while opening"] {
        let (r, torrents) = torrent_rig(TorrentUse::On);
        r.engine().play_best(mixed(&r, &["t1", "480p"]).await, 0.0);
        settle().await;
        if how == "stop while opening" {
            r.engine().stop();
            settle().await;
            assert_eq!(torrents.counts(), (1, 1), "{how}");
            continue;
        }
        wait_ms(1000).await;
        assert_eq!(torrents.counts(), (1, 0), "{how}");
        let load_id = 1;
        match how {
            "stop" => r.engine().stop(),
            "end" => {
                r.first_frame().await;
                r.send(Event::Ended { load_id });
            }
            "failure" => r.fail().await,
            _ => wait_ms(20_000).await,
        }
        settle().await;
        assert_eq!(torrents.counts(), (1, 1), "{how}");
    }
}

#[tokio::test(start_paused = true)]
async fn switching_closes_the_old_one_after_the_new() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    let title = mixed(&r, &["t1", "t2"]).await;
    let ids = ["t1", "t2"].map(|name| id_of(&title, name));
    r.engine().play_stream(title, &ids[0], 0.0);
    wait_ms(1100).await;
    r.first_frame().await;
    r.engine().switch_stream(&ids[1]);
    wait_ms(900).await;
    assert_eq!(torrents.counts(), (2, 0), "the old one plays on");
    wait_ms(200).await;
    assert_eq!(r.loaded().len(), 2);
    assert_eq!(torrents.counts(), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn turning_off_stops_a_playing_torrent() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    let title = mixed(&r, &["t1", "480p"]).await;
    let id = id_of(&title, "t1");
    r.engine().play_stream(title, &id, 0.0);
    wait_ms(1100).await;
    r.first_frame().await;
    r.at(600.0).await;
    r.engine().set_torrent_use(TorrentUse::Off);
    settle().await;
    assert_eq!(torrents.counts(), (1, 1));
    assert_eq!(r.now().phase, Phase::Failed);
    assert_eq!(r.messages(), ["Torrents are turned off."]);
    r.engine().try_next();
    settle().await;
    assert_eq!(r.loaded().last().unwrap(), "480p");
    assert_eq!(r.last_start(), 600.0);
}

#[tokio::test(start_paused = true)]
async fn reports_activity_once_a_second() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    let title = mixed(&r, &["t1", "t2"]).await;
    r.engine().play_best(title, 0.0);
    settle().await;
    let none = TorrentActivity::default();
    assert_eq!(r.now().torrent, Some(none), "still looking");
    wait_ms(1100).await;
    let some = TorrentActivity {
        peers: 3,
        download_bps: 5,
        upload_bps: 7,
    };
    *torrents.activity.lock().unwrap() = some;
    wait_ms(1000).await;
    assert_eq!(r.now().torrent, Some(some));
    let mut updates = r.engine().updates();
    updates.borrow_and_update();
    wait_ms(5000).await;
    assert!(!updates.has_changed().unwrap(), "nothing changed");
    r.engine().stop();
    settle().await;
    assert_eq!(r.now().torrent, None);
}

#[tokio::test(start_paused = true)]
async fn torrents_are_loaded_patiently() {
    let (r, _) = torrent_rig(TorrentUse::On);
    r.engine().play_best(mixed(&r, &["t1", "480p"]).await, 0.0);
    wait_ms(1100).await;
    r.fail().await;
    let patient: Vec<_> = {
        let loads = r.player.loads.lock().unwrap();
        loads.iter().map(|(_, request)| request.patient).collect()
    };
    assert_eq!(patient, [true, false]);
}

/// Offers the next episode as a torrent only.
struct TorrentOpener;

impl TitleOpener for TorrentOpener {
    fn open(&self, video_id: &str, mut context: RankContext) -> OpenTitle {
        context.filters.allow_torrents = true;
        let reply = json!({"streams": [{"name": "1080p", "infoHash": hash(7)}]});
        let addons = vec![addon("p", Tier::Primary, &fake(0, Ok(reply)))];
        let router = media_core::router::StreamRouter::new();
        let session = Arc::new(router.open("movie", video_id, addons, context.clone()));
        OpenTitle {
            preparer: Preparer::new(session.clone(), Arc::<FakeProber>::default(), true),
            session,
            runtime: None,
            context,
            resume_at: 0.0,
        }
    }
}

#[tokio::test(start_paused = true)]
async fn next_episode_is_never_opened_early() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    r.engine().play_best(mixed(&r, &["1080p"]).await, 0.0);
    let videos = vec![
        video("tt1", Some(1), Some(1), None),
        video("tt1:2", Some(1), Some(2), None),
    ];
    r.engine()
        .set_series(videos, Arc::new(TorrentOpener), "2026-12-24");
    settle().await;
    r.first_frame().await;
    r.duration(3000.0).await;
    r.at(2995.0).await;
    r.send(Event::Ended { load_id: 1 });
    wait_ms(9900).await;
    assert!(r.countdown().is_some());
    assert_eq!(torrents.counts(), (0, 0));
    wait_ms(1300).await;
    assert_eq!(torrents.counts(), (1, 0));
}

#[tokio::test(start_paused = true)]
async fn turning_off_ends_a_switch_to_a_torrent() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    let title = mixed(&r, &["1080p", "t1"]).await;
    let (link, id) = (id_of(&title, "1080p"), id_of(&title, "t1"));
    r.engine().play_stream(title, &link, 0.0);
    settle().await;
    r.first_frame().await;
    r.engine().switch_stream(&id);
    wait_ms(500).await;
    r.engine().set_torrent_use(TorrentUse::Off);
    settle().await;
    assert_eq!(torrents.counts(), (1, 1));
    let now = r.now();
    assert_eq!(now.phase, Phase::Playing);
    assert_eq!(now.notice.as_deref(), Some("Torrents are turned off."));

    r.engine().switch_stream(&id);
    wait_ms(2000).await;
    assert_eq!(torrents.counts(), (1, 1));
    assert_eq!(r.loaded(), ["1080p"]);
}

#[tokio::test(start_paused = true)]
async fn asking_again_during_a_search_goes_on_with_the_old_video() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    let title = mixed(&r, &["1080p", "t1"]).await;
    let (link, id) = (id_of(&title, "1080p"), id_of(&title, "t1"));
    r.engine().play_stream(title, &link, 0.0);
    settle().await;
    r.first_frame().await;
    r.engine().switch_stream(&id);
    wait_ms(500).await;
    r.engine().set_torrent_use(TorrentUse::Ask);
    wait_ms(30_000).await;
    assert_eq!(torrents.counts(), (1, 1), "the search ended");
    let now = r.now();
    assert_eq!(now.phase, Phase::Playing);
    assert!(
        now.torrent_notice.is_some(),
        "it was picked, so it is asked about"
    );
    assert_eq!(r.loaded(), ["1080p"]);

    r.engine().set_torrent_use(TorrentUse::On);
    wait_ms(2000).await;
    assert_eq!(torrents.counts(), (2, 1));
}

#[tokio::test(start_paused = true)]
async fn losing_the_video_behind_the_notice_keeps_the_question() {
    for accept in [true, false] {
        let (r, _) = torrent_rig(TorrentUse::Ask);
        let title = mixed(&r, &["1080p", "480p", "t1"]).await;
        let id = id_of(&title, "t1");
        r.engine().play_best(title, 0.0);
        settle().await;
        r.first_frame().await;
        r.engine().switch_stream(&id);
        settle().await;
        r.fail().await;
        while r.now().phase == Phase::Reconnecting {
            r.fail().await;
        }
        assert!(r.now().torrent_notice.is_some());
        assert_eq!(r.now().phase, Phase::Fallback);
        if accept {
            r.engine().set_torrent_use(TorrentUse::On);
            wait_ms(1100).await;
            assert_eq!(r.loaded().last().unwrap(), &hash(2));
        } else {
            r.engine().dismiss_torrent_notice();
            settle().await;
            assert_eq!(r.loaded().last().unwrap(), "480p");
        }
    }
}

/// The player waits for data, or goes on.
async fn waiting(r: &Rig, buffering: bool) {
    let load_id = r.loaded().len() as u64;
    r.send(Event::Buffering { load_id, buffering });
    settle().await;
}

/// Plays the first of these, up to one minute into it.
async fn a_minute_in(r: &Rig, names: &[&str]) {
    r.engine().play_best(mixed(r, names).await, 0.0);
    wait_ms(1100).await;
    r.first_frame().await;
    r.at(60.0).await;
}

#[tokio::test(start_paused = true)]
async fn a_stalled_torrent_is_opened_again_then_replaced() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    a_minute_in(&r, &["t1", "480p"]).await;
    waiting(&r, true).await;
    wait_ms(14_900).await;
    assert_eq!(r.now().phase, Phase::Buffering);
    wait_ms(110).await;
    assert_eq!(r.now().phase, Phase::Reconnecting);
    wait_ms(1600).await;
    assert_eq!(r.loaded(), [hash(0), hash(0)]);
    assert_eq!(torrents.counts(), (2, 1));
    r.first_frame().await;
    waiting(&r, true).await;
    wait_ms(15_010).await;
    assert_eq!(r.loaded(), [&hash(0), &hash(0), "480p"]);
    let last = r.player.loads.lock().unwrap()[2].1.start_seconds;
    assert_eq!(last, 60.0);
    assert_eq!(r.messages(), ["No more of the video arrived."]);
}

#[tokio::test(start_paused = true)]
async fn a_stalled_link_goes_on_to_a_torrent() {
    let (r, _) = torrent_rig(TorrentUse::On);
    let title = mixed(&r, &["1080p", "t1"]).await;
    // The torrent stands first, so the link must have failed to lead.
    let link = id_of(&title, "1080p");
    r.engine().play_stream(title, &link, 0.0);
    settle().await;
    r.first_frame().await;
    r.at(60.0).await;
    waiting(&r, true).await;
    wait_ms(15_600).await;
    r.first_frame().await;
    waiting(&r, true).await;
    wait_ms(15_010).await;
    assert_eq!(
        r.now().phase,
        Phase::Failed,
        "a picked source is not replaced"
    );
    assert!(r.now().offered_stream_id.is_some());
    assert_eq!(r.loaded(), ["1080p", "1080p"]);
    r.engine().try_next();
    wait_ms(1100).await;
    assert_eq!(r.loaded().last().unwrap(), &hash(1));
    let last = r.player.loads.lock().unwrap()[2].1.start_seconds;
    assert_eq!(last, 60.0);
}

#[tokio::test(start_paused = true)]
async fn data_that_trickles_is_not_a_stall() {
    let (r, torrents) = torrent_rig(TorrentUse::On);
    a_minute_in(&r, &["t1", "480p"]).await;
    waiting(&r, true).await;
    for n in 0..6 {
        wait_ms(10_000).await;
        r.send(Event::BufferingPercent {
            load_id: 1,
            percent: n,
        });
        wait_ms(10_000).await;
        r.send(Event::Buffered {
            load_id: 1,
            until_seconds: 61.0 + f64::from(n),
        });
    }
    settle().await;
    assert_eq!(r.now().phase, Phase::Buffering);
    // Other parts of the video arrive first.
    torrents.activity.lock().unwrap().download_bps = 1000;
    wait_ms(60_000).await;
    assert_eq!(r.now().phase, Phase::Buffering);
    torrents.activity.lock().unwrap().download_bps = 0;
    wait_ms(17_000).await;
    assert_eq!(r.loaded().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_paused_video_does_not_stall() {
    let (r, _) = torrent_rig(TorrentUse::On);
    a_minute_in(&r, &["t1", "480p"]).await;
    waiting(&r, true).await;
    wait_ms(10_000).await;
    r.engine().set_paused(true);
    wait_ms(60_000).await;
    assert_eq!(r.loaded().len(), 1);
    r.engine().set_paused(false);
    wait_ms(14_900).await;
    assert_eq!(r.now().phase, Phase::Buffering);
    wait_ms(200).await;
    assert_eq!(r.now().phase, Phase::Reconnecting);
}

#[tokio::test(start_paused = true)]
async fn a_jump_gets_its_own_time() {
    let (r, _) = torrent_rig(TorrentUse::On);
    a_minute_in(&r, &["t1", "480p"]).await;
    waiting(&r, true).await;
    wait_ms(14_000).await;
    r.engine().seek_to(100.0);
    wait_ms(14_900).await;
    assert_eq!(r.now().phase, Phase::Buffering);
    wait_ms(200).await;
    assert_eq!(r.now().phase, Phase::Reconnecting);
}

/// The player does not call this buffering.
#[tokio::test(start_paused = true)]
async fn a_jump_that_leads_nowhere_is_a_stall() {
    let (r, _) = torrent_rig(TorrentUse::On);
    a_minute_in(&r, &["t1", "480p"]).await;
    let seeking = |seeking| {
        r.send(Event::Seeking {
            load_id: 1,
            seeking,
        });
    };
    // Usual jumps are over before anyone has to be told.
    for _ in 0..3 {
        seeking(true);
        wait_ms(400).await;
        assert_eq!(r.now().phase, Phase::Playing);
        seeking(false);
        wait_ms(9000).await;
        assert_eq!(r.now().phase, Phase::Playing);
    }
    r.engine().seek_to(100.0);
    seeking(true);
    wait_ms(510).await;
    assert_eq!(r.now().phase, Phase::Buffering);
    wait_ms(14_400).await;
    assert_eq!(r.now().phase, Phase::Buffering);
    wait_ms(200).await;
    assert_eq!(r.now().phase, Phase::Reconnecting);
}

#[tokio::test(start_paused = true)]
async fn waiting_that_ends_in_time_changes_nothing() {
    let (r, _) = torrent_rig(TorrentUse::On);
    a_minute_in(&r, &["t1", "480p"]).await;
    for _ in 0..4 {
        waiting(&r, true).await;
        wait_ms(9000).await;
        waiting(&r, false).await;
        wait_ms(1000).await;
    }
    assert_eq!((r.now().phase, r.loaded().len()), (Phase::Playing, 1));
}

/// An episode of 50 minutes whose credits begin at 2850 s, and what comes next.
async fn episode_with_credits(r: &Rig, autoplay: Autoplay) {
    r.episode(3000.0, true).await;
    r.engine().set_autoplay(autoplay);
    r.send(Event::Chapters {
        load_id: 1,
        chapters: [("Story", 0.0), ("Credits", 2850.0)]
            .map(|(title, seconds)| Chapter {
                title: title.into(),
                seconds,
            })
            .to_vec(),
    });
    r.at(2849.0).await;
    assert!(!r.offers_next() && r.countdown().is_none());
}

#[tokio::test(start_paused = true)]
async fn the_next_episode_starts_during_the_credits() {
    let r = rig();
    episode_with_credits(&r, Autoplay::DuringCredits).await;
    r.at(2850.0).await;
    assert!(r.offers_next());
    assert!((9900..=10_000).contains(&r.countdown().unwrap()));
    assert_eq!(r.now().phase, Phase::Playing);
    wait_ms(9000).await;
    assert_eq!(r.loaded().len(), 1);
    wait_ms(1100).await;
    assert_eq!(r.loaded(), ["first", "next-g"]);
}

#[tokio::test(start_paused = true)]
async fn its_links_were_tested_before_the_credits() {
    let r = rig();
    let opener = r.episode(3000.0, true).await;
    r.engine().set_autoplay(Autoplay::DuringCredits);
    r.at(2899.0).await;
    wait_ms(1000).await;
    assert!(opener.prober.calls().is_empty());
    r.at(2900.0).await;
    wait_ms(1000).await;
    assert_eq!(opener.prober.calls()[0], "next-g");
}

#[tokio::test(start_paused = true)]
async fn a_break_stops_the_count() {
    let r = rig();
    episode_with_credits(&r, Autoplay::DuringCredits).await;
    r.at(2850.0).await;
    wait_ms(4000).await;
    let load_id = 1;
    r.engine().set_paused(true);
    wait_ms(60_000).await;
    let left = 5900..=6000;
    assert!(
        left.contains(&r.countdown().unwrap()),
        "{:?}",
        r.countdown()
    );
    r.engine().set_paused(false);
    for buffering in [true, false] {
        r.send(Event::Buffering { load_id, buffering });
        wait_ms(if buffering { 8000 } else { 0 }).await;
    }
    assert!(
        left.contains(&r.countdown().unwrap()),
        "{:?}",
        r.countdown()
    );
    assert_eq!(r.loaded().len(), 1);
    wait_ms(6100).await;
    assert_eq!(r.loaded().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn going_back_takes_the_offer_away() {
    let r = rig();
    episode_with_credits(&r, Autoplay::DuringCredits).await;
    r.at(2860.0).await;
    r.at(2000.0).await;
    assert!(!r.offers_next() && r.countdown().is_none());
    wait_ms(20_000).await;
    assert_eq!(r.loaded().len(), 1);
    r.at(2860.0).await;
    assert!(r.offers_next());
    assert!((9900..=10_000).contains(&r.countdown().unwrap()));
}

#[tokio::test(start_paused = true)]
async fn the_credits_can_be_watched() {
    let r = rig();
    episode_with_credits(&r, Autoplay::DuringCredits).await;
    r.at(2850.0).await;
    r.engine().cancel_next();
    wait_ms(20_000).await;
    r.at(2900.0).await;
    assert!(!r.offers_next() && r.countdown().is_none());
    assert_eq!(r.loaded().len(), 1);
    r.at(2999.0).await;
    r.end().await;
    assert!(r.countdown().is_some(), "as after every other end");
}

#[tokio::test(start_paused = true)]
async fn an_offer_alone_starts_nothing() {
    for autoplay in [Autoplay::AtTheEnd, Autoplay::Never] {
        let r = rig();
        episode_with_credits(&r, autoplay).await;
        r.at(2850.0).await;
        assert!(r.offers_next() && r.countdown().is_none());
        wait_ms(20_000).await;
        r.at(2999.0).await;
        assert_eq!(r.loaded().len(), 1);
        r.end().await;
        assert!(!r.offers_next(), "the page of the end has its own button");
        assert_eq!(r.countdown().is_some(), autoplay == Autoplay::AtTheEnd);
    }
}

#[tokio::test(start_paused = true)]
async fn the_end_does_not_start_the_count_anew() {
    let r = rig();
    episode_with_credits(&r, Autoplay::DuringCredits).await;
    r.at(2995.0).await;
    wait_ms(4000).await;
    r.at(2999.0).await;
    r.end().await;
    let left = r.countdown().unwrap();
    assert!(left <= 6000, "{left}");
}

#[tokio::test(start_paused = true)]
async fn a_lost_source_does_not_end_the_episode() {
    let r = rig();
    episode_with_credits(&r, Autoplay::DuringCredits).await;
    r.at(2850.0).await;
    wait_ms(8000).await;
    r.send(Event::Failed {
        load_id: 1,
        reason: FailReason::ConnectionLost,
    });
    wait_ms(5000).await;
    assert_eq!(r.loaded(), ["first", "first"]);
}

#[tokio::test(start_paused = true)]
async fn a_film_offers_nothing() {
    let r = rig();
    r.playing(&["1080p a"], 5.0).await;
    r.duration(6000.0).await;
    r.at(5990.0).await;
    assert!(!r.offers_next());
}

/// Some addons show one while a file is missing.
#[tokio::test(start_paused = true)]
async fn a_short_clip_has_no_credits() {
    let r = rig();
    r.episode(175.0, true).await;
    r.engine().set_autoplay(Autoplay::DuringCredits);
    r.at(170.0).await;
    assert!(!r.offers_next() && r.countdown().is_none());
}
