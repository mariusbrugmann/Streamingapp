//! What stays: positions, watched marks and the library.

mod common;

use std::{path::Path, sync::Arc, time::Duration};

use common::{FakeBox, Rig, play::*, rig, rig_in};
use media_app::api::{AppEvent, LibraryItem, PlayerPhase, Progress, Reply, StreamPhase, WatchItem};
use media_core::{
    database::Database,
    library::{Library, TitleInfo, WatchState},
    model::PosterShape,
    player::{FailReason, PlayerEvent},
};
use serde_json::{Value, json};
use tempfile::TempDir;
use wiremock::ResponseTemplate;

/// What is on disk about one video.
fn saved(dir: &TempDir, kind: &str, id: &str, video_id: &str) -> Option<WatchState> {
    let db = Database::open(&Path::new(dir.path()).join("app.db")).unwrap();
    let title = Library::new(db, Arc::new(FakeBox))
        .title(kind, id)
        .unwrap()?;
    title.watch.into_iter().find(|w| w.video_id == video_id)
}

fn seconds(state: Option<WatchState>) -> u64 {
    state.map_or(0, |state| state.position_ms / 1000)
}

/// Opens a title and shows its first picture. The clock stands still from here on, apart
/// from what the test waits for.
async fn start(r: &Rig, kind: &str, id: &str) -> String {
    let opened = open(r, kind, id, None).await;
    if opened.phase != StreamPhase::Complete {
        complete(r, &opened.session_id).await;
    }
    r.play(&opened.session_id).await;
    tokio::time::pause();
    r.show().await;
    opened.session_id
}

async fn stop(r: &Rig) {
    r.ok(json!({"type": "stop"})).await;
}

/// Where the last load began, in seconds.
fn began(r: &Rig) -> f64 {
    r.player.loads.lock().unwrap().last().unwrap().start_seconds
}

/// Watches a film from its beginning to this second.
async fn watched_to(r: &Rig, second: u32) {
    start(r, "movie", "m").await;
    r.watch(second - 40, second).await;
    stop(r).await;
}

#[tokio::test]
async fn resumes_after_a_restart() {
    let r = rig();
    let _addon = library(&r).await;
    watched_to(&r, 60).await;
    let dir = r.dir.clone();
    drop(r);
    tokio::time::resume();
    let r = rig_in(dir);
    start(&r, "movie", "m").await;
    assert_eq!(began(&r), 60.0);
}

#[tokio::test]
async fn from_start_begins_at_zero() {
    let r = rig();
    let _addon = library(&r).await;
    watched_to(&r, 60).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    r.ok(json!({"type": "playBest", "sessionId": id, "quality": null, "fromStart": true}))
        .await;
    player(&r, |p| p.phase == PlayerPhase::Opening).await;
    assert_eq!(began(&r), 0.0);
}

#[tokio::test]
async fn playing_a_chosen_source_resumes_too() {
    let r = rig();
    let _addon = library(&r).await;
    watched_to(&r, 60).await;
    tokio::time::resume();
    let id = open(&r, "movie", "m", None).await.session_id;
    let stream = complete(&r, &id).await.streams[1].stream_id.clone();
    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": stream}))
        .await;
    player(&r, |p| p.phase == PlayerPhase::Opening).await;
    assert_eq!(began(&r), 60.0);
}

#[tokio::test]
async fn a_short_look_changes_nothing() {
    let r = rig();
    let _addon = library(&r).await;
    watched_to(&r, 2400).await;
    tokio::time::resume();
    start(&r, "movie", "m").await;
    r.watch(1, 10).await;
    stop(&r).await;
    assert_eq!(seconds(saved(&r.dir, "movie", "m", "m")), 2400);
}

#[tokio::test]
async fn saves_every_10_s() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "movie", "m").await;
    r.watch(1, 25).await;
    assert_eq!(saved(&r.dir, "movie", "m", "m"), None);
    r.watch(26, 45).await;
    let dir = r.dir.clone();
    // As if the PC had lost power.
    drop(r);
    assert!((35..=45).contains(&seconds(saved(&dir, "movie", "m", "m"))));
}

#[tokio::test]
async fn pausing_saves_at_once() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "movie", "m").await;
    r.watch(1, 37).await;
    r.say(PlayerEvent::Paused { paused: true });
    player(&r, |p| p.phase == PlayerPhase::Paused).await;
    assert_eq!(seconds(saved(&r.dir, "movie", "m", "m")), 37);
}

#[tokio::test]
async fn finishing_marks_watched() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "movie", "m").await;
    r.watch(1, 5).await;
    // The film is 6000 s long.
    r.watch(5400, 5407).await;
    assert_eq!(
        saved(&r.dir, "movie", "m", "m"),
        None,
        "it may be a passing look"
    );
    stop(&r).await;
    let state = saved(&r.dir, "movie", "m", "m").unwrap();
    assert!(state.watched && state.position_ms == 0, "{state:?}");
}

#[tokio::test]
async fn a_short_clip_is_not_watched() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "movie", "m").await;
    r.say(PlayerEvent::Duration {
        load_id: 1,
        seconds: 175.0,
    });
    // The details promise 100 minutes, so this is a failed source. For a title without a
    // stated length it could only be told by being short.
    player(&r, |p| p.phase != PlayerPhase::Playing).await;
    stop(&r).await;
    assert_eq!(saved(&r.dir, "movie", "m", "m"), None);
    tokio::time::resume();
    start(&r, "series", "s").await;
    let load_id = loaded(&r).len() as u64;
    r.say(PlayerEvent::Duration {
        load_id,
        seconds: 175.0,
    });
    r.watch(1, 174).await;
    r.say(PlayerEvent::Ended { load_id });
    player(&r, |p| p.phase == PlayerPhase::Ended).await;
    stop(&r).await;
    assert_eq!(saved(&r.dir, "series", "s", "s1"), None);
}

#[tokio::test]
async fn live_channels_are_not_saved() {
    let r = rig();
    let addon = library(&r).await;
    addon
        .reply(
            "/manifest.json",
            common::manifest("Library", json!({"types": ["tv"]})),
        )
        .await;
    let addons = r.addons().await;
    r.ok(json!({"type": "refreshAddon", "installId": addons[0].install_id}))
        .await;
    addon.reply("/stream/tv/c.json", sources(&["1080p"])).await;
    start(&r, "tv", "c").await;
    r.watch(1, 60).await;
    stop(&r).await;
    assert_eq!(saved(&r.dir, "tv", "c", "c"), None);
}

#[tokio::test]
async fn changing_source_keeps_one_position() {
    let r = rig();
    let _addon = library(&r).await;
    let id = start(&r, "movie", "m").await;
    r.watch(260, 300).await;
    let stream = r.snapshot().await.player.stream_id.unwrap();
    let list = complete(&r, &id).await.streams;
    let other = list.iter().find(|s| s.stream_id != stream).unwrap();
    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": other.stream_id}))
        .await;
    for _ in 0..50 {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(began(&r), 300.0);
    // Closed before the new source showed anything.
    stop(&r).await;
    assert_eq!(seconds(saved(&r.dir, "movie", "m", "m")), 300);
}

#[tokio::test]
async fn the_next_episode_gets_its_own_position() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "series", "s").await;
    r.watch(5000, 5040).await;
    // The next episode is prepared near the end, and its addon needs a running clock.
    tokio::time::resume();
    r.take_events();
    r.say(PlayerEvent::Position {
        load_id: 1,
        seconds: 5999.0,
    });
    r.say(PlayerEvent::Ended { load_id: 1 });
    player(&r, |p| p.phase == PlayerPhase::Ended).await;
    // The lists know at once, not only when the player is closed.
    assert_eq!(heard(&r)[0].1[0].video_id, "s2");
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |p| p.phase == PlayerPhase::Opening).await;
    tokio::time::pause();
    r.show().await;
    r.watch(1, 40).await;
    stop(&r).await;
    let first = saved(&r.dir, "series", "s", "s1").unwrap();
    assert!(first.watched && first.position_ms == 0);
    let second = saved(&r.dir, "series", "s", "s2").unwrap();
    assert!(
        !second.watched && second.position_ms == 40_000,
        "{second:?}"
    );
    // And that is the one to go on with.
    assert_eq!(open(&r, "series", "s", None).await.video_id, "s2");
}

#[tokio::test]
async fn a_started_next_episode_resumes() {
    let r = rig();
    let _addon = library(&r).await;
    let id = open(&r, "series", "s", Some("s2")).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    tokio::time::pause();
    r.show().await;
    r.watch(100, 140).await;
    stop(&r).await;
    tokio::time::resume();
    let id = open(&r, "series", "s", Some("s1")).await.session_id;
    r.play(&id).await;
    r.show().await;
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |p| p.phase == PlayerPhase::Opening).await;
    assert_eq!(began(&r), 140.0);
}

#[tokio::test]
async fn a_failed_source_does_not_lose_the_position() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "movie", "m").await;
    r.watch(60, 100).await;
    for _ in 0..8 {
        let load_id = loaded(&r).len() as u64;
        r.say(PlayerEvent::Failed {
            load_id,
            reason: FailReason::ConnectionLost,
        });
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    player(&r, |p| p.phase == PlayerPhase::Failed).await;
    stop(&r).await;
    assert_eq!(seconds(saved(&r.dir, "movie", "m", "m")), 100);
}

/// What mpv really reports when it has to begin after the end of a file.
fn too_short(r: &Rig) {
    let load_id = loaded(r).len() as u64;
    r.say(PlayerEvent::Opened { load_id });
    r.say(PlayerEvent::Position {
        load_id,
        seconds: 5000.0,
    });
    r.say(PlayerEvent::Duration {
        load_id,
        seconds: 4800.0,
    });
    r.say(PlayerEvent::FirstFrame { load_id });
    r.say(PlayerEvent::Ended { load_id });
}

#[tokio::test]
async fn a_shorter_cut_does_not_lose_the_position() {
    for all_are_short in [true, false] {
        let r = rig();
        let _addon = library(&r).await;
        watched_to(&r, 5000).await;
        tokio::time::resume();
        let id = open(&r, "movie", "m", None).await.session_id;
        complete(&r, &id).await;
        r.play(&id).await;
        too_short(&r);
        player(&r, |p| p.phase != PlayerPhase::Opening).await;
        if all_are_short {
            for _ in 0..8 {
                too_short(&r);
                a_while().await;
            }
            player(&r, |p| p.phase == PlayerPhase::Failed).await;
        }
        stop(&r).await;
        let state = saved(&r.dir, "movie", "m", "m").unwrap();
        assert_eq!((state.watched, state.position_ms), (false, 5_000_000));
    }
}

/// The real app has several threads, on which two commands and the news can meet.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn playing_twice_at_once_does_not_block() {
    let r = rig();
    let _addon = library(&r).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    let (done, finished) = std::sync::mpsc::channel();
    // A blocked app would also block a timer in the same runtime.
    std::thread::spawn(move || {
        let limit = Duration::from_secs(20);
        if finished.recv_timeout(limit) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
            eprintln!("the app is stuck");
            std::process::exit(1);
        }
    });
    for _ in 0..1500 {
        r.ok(json!({"type": "playBest", "sessionId": id, "quality": null}))
            .await;
    }
    done.send(()).unwrap();
}

const FILM: &str = r#"{"metaKind": "movie", "metaId": "m"}"#;

/// A command about the film or the series.
fn about(command: &str, series: bool, more: Value) -> Value {
    let mut all: Value = serde_json::from_str(FILM).unwrap();
    if series {
        all = json!({"metaKind": "series", "metaId": "s"});
    }
    all["type"] = json!(command);
    for (key, value) in more.as_object().unwrap() {
        all[key] = value.clone();
    }
    all
}

async fn add(r: &Rig, series: bool, in_library: bool) {
    let more = json!({"name": "Known name", "inLibrary": in_library});
    r.ok(about("setInLibrary", series, more)).await;
}

async fn mark(r: &Rig, ids: &[&str], watched: bool) {
    let more = json!({"name": "Known name", "videoIds": ids, "watched": watched});
    r.ok(about("setWatched", true, more)).await;
}

/// Every time the interface heard of a new library: its titles, and what to continue.
fn heard(r: &Rig) -> Vec<(Vec<LibraryItem>, Vec<WatchItem>)> {
    let events = r.take_events().into_iter();
    events
        .filter_map(|event| match event {
            AppEvent::LibraryChanged {
                library,
                continue_watching,
            } => Some((library, continue_watching)),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn adding_and_removing() {
    let r = rig();
    let _addon = library(&r).await;
    add(&r, false, true).await;
    let changes = heard(&r);
    assert_eq!(changes.len(), 1);
    let item = &changes[0].0[0];
    assert_eq!(
        (item.meta.name.as_str(), item.progress),
        ("Film", Progress::New)
    );
    let now = r.snapshot().await;
    assert_eq!(
        (&now.library, &now.continue_watching),
        (&changes[0].0, &vec![])
    );
    let state = about("getTitleState", false, json!({}));
    assert!(matches!(r.ok(state).await, Reply::TitleState { state } if state.in_library));
    add(&r, false, false).await;
    assert!(heard(&r)[0].0.is_empty() && r.snapshot().await.library.is_empty());
}

#[tokio::test]
async fn a_title_survives_its_addon() {
    let r = rig();
    let _addon = library(&r).await;
    add(&r, true, true).await;
    let before = r.snapshot().await.library;
    let id = r.addons().await[0].install_id.clone();
    r.ok(json!({"type": "removeAddon", "installId": id})).await;
    let dir = r.dir.clone();
    drop(r);
    let r = rig_in(dir);
    let item = r.snapshot().await.library.remove(0);
    assert_eq!(item, before[0]);
    assert_eq!(item.meta.name, "Series");
    assert_eq!(item.next_label.as_deref(), Some("S1 E1 · Part s1"));
    add(&r, true, false).await;
    assert!(r.snapshot().await.library.is_empty());
}

#[tokio::test]
async fn works_without_details() {
    let r = rig();
    let addon = library(&r).await;
    addon
        .answer("/meta/movie/m.json", ResponseTemplate::new(500))
        .await;
    add(&r, false, true).await;
    assert_eq!(r.snapshot().await.library[0].meta.name, "Known name");
}

#[tokio::test]
async fn marking_a_season() {
    let r = rig();
    let _addon = library(&r).await;
    mark(&r, &["s1", "s2"], true).await;
    let events = r.take_events();
    let states: Vec<_> = events
        .iter()
        .filter_map(|event| match event {
            AppEvent::TitleStateChanged { state } => Some(state),
            _ => None,
        })
        .collect();
    assert_eq!(states.len(), 1);
    assert_eq!(
        (states[0].meta_id.as_str(), states[0].in_library),
        ("s", false)
    );
    let watched: Vec<_> = states[0]
        .videos
        .iter()
        .map(|(id, w)| (id.as_str(), w.watched))
        .collect();
    assert_eq!(watched, [("s1", true), ("s2", true)]);
    // Everything released was watched, so there is nothing to continue.
    assert!(r.snapshot().await.continue_watching.is_empty());
    mark(&r, &["s2"], false).await;
    let next = &r.snapshot().await.continue_watching[0];
    assert_eq!(
        (next.video_id.as_str(), next.label.as_deref()),
        ("s2", Some("S1 E2 · Part s2"))
    );
    assert_eq!(next.watch, None);
}

#[tokio::test]
async fn stopping_moves_a_title_to_the_front() {
    let r = rig();
    let _addon = library(&r).await;
    mark(&r, &["s1"], true).await;
    start(&r, "movie", "m").await;
    r.watch(1, 40).await;
    assert_eq!(r.snapshot().await.continue_watching.len(), 2);
    r.take_events();
    stop(&r).await;
    let changes = heard(&r);
    let ids: Vec<_> = changes[0]
        .1
        .iter()
        .map(|item| item.meta.id.as_str())
        .collect();
    assert_eq!((changes.len(), ids), (1, vec!["m", "s"]));
    let watch = changes[0].1[0].watch.as_ref().unwrap();
    assert_eq!(
        (watch.position_ms, watch.duration_ms),
        (40_000, Some(6_000_000))
    );
}

#[tokio::test]
async fn removing_from_continue_keeps_the_position() {
    let r = rig();
    let _addon = library(&r).await;
    watched_to(&r, 60).await;
    tokio::time::sleep(Duration::from_millis(5)).await;
    r.ok(about("removeFromContinue", false, json!({}))).await;
    assert!(r.snapshot().await.continue_watching.is_empty());
    assert_eq!(seconds(saved(&r.dir, "movie", "m", "m")), 60);
}

#[tokio::test]
async fn new_episodes_appear() {
    let r = rig();
    let addon = library(&r).await;
    mark(&r, &["s1", "s2"], true).await;
    let videos: Vec<Value> = [1, 2, 3]
        .iter()
        .map(|n| json!({"id": format!("s{n}"), "season": 1, "episode": n, "title": "New"}))
        .collect();
    let series = json!({"id": "s", "type": "series", "name": "Series", "videos": videos});
    addon
        .reply("/meta/series/s.json", json!({"meta": series}))
        .await;
    tokio::time::pause();
    // Until then the earlier reply is used again.
    tokio::time::advance(Duration::from_secs(301)).await;
    tokio::time::resume();
    r.take_events();
    r.ok(json!({"type": "getMeta", "kind": "series", "id": "s"}))
        .await;
    let changes = heard(&r);
    assert_eq!(
        (changes.len(), changes[0].1[0].video_id.as_str()),
        (1, "s3")
    );
    // The same again is no news.
    r.ok(json!({"type": "getMeta", "kind": "series", "id": "s"}))
        .await;
    assert!(heard(&r).is_empty());
}

#[tokio::test]
async fn saving_does_not_flood() {
    let r = rig();
    let _addon = library(&r).await;
    start(&r, "movie", "m").await;
    r.take_events();
    r.watch(1, 60).await;
    assert!(heard(&r).is_empty());
}

#[tokio::test]
async fn at_most_50_to_continue_and_text_is_cleaned() {
    let r = rig();
    let db = Database::open(&Path::new(r.dir.path()).join("app.db")).unwrap();
    let store = Library::new(db, Arc::new(FakeBox));
    for n in 0..60 {
        let id = format!("f{n}");
        store
            .remember(&TitleInfo {
                kind: "movie".into(),
                id: id.clone(),
                name: "Odd\u{202e} name\u{7}".into(),
                release_info: None,
                poster: Some("file:///x.png".into()),
                poster_shape: PosterShape::Poster,
                videos: Vec::new(),
            })
            .unwrap();
        let state = WatchState {
            video_id: id.clone(),
            position_ms: 1000,
            duration_ms: None,
            watched: false,
            updated_at: n,
        };
        store.record("movie", &id, &state).unwrap();
    }
    let items = r.snapshot().await.continue_watching;
    assert_eq!((items.len(), items[0].video_id.as_str()), (50, "f59"));
    assert_eq!(
        (items[0].meta.name.as_str(), &items[0].meta.poster),
        ("Odd name", &None)
    );
}

#[tokio::test]
async fn a_series_opens_at_the_right_episode() {
    let r = rig();
    let _addon = library(&r).await;
    mark(&r, &["s1"], true).await;
    assert_eq!(open(&r, "series", "s", None).await.video_id, "s2");
    // Asking for one still wins.
    assert_eq!(open(&r, "series", "s", Some("s1")).await.video_id, "s1");
}
