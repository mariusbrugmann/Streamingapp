//! What stays: positions, watched marks and the library.

mod common;

use std::{path::Path, sync::Arc, time::Duration};

use common::{FakeBox, Rig, play::*, rig, rig_in};
use media_app::api::{PlayerPhase, StreamPhase};
use media_core::{
    database::Database,
    library::{Library, WatchState},
    player::{FailReason, PlayerEvent},
};
use serde_json::json;
use tempfile::TempDir;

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
    r.watch(5950, 5999).await;
    r.say(PlayerEvent::Ended { load_id: 1 });
    player(&r, |p| p.phase == PlayerPhase::Ended).await;
    tokio::time::resume();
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
