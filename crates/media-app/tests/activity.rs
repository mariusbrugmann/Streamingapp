//! What addons hear about playback and the library, when the user allows it.

mod common;

use std::time::{Duration, Instant};

use common::{Addon, Rig, manifest, play::*, rig};
use media_app::api::PlayerPhase;
use media_core::player::PlayerEvent;
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

/// An addon that wants to hear about everything, with both switches as given.
async fn listener(r: &Rig, more: Value, playback: bool, library: bool) -> Addon {
    let mut about = json!({"resources": ["player", "library"]});
    for (key, value) in more.as_object().unwrap() {
        about[key] = value.clone();
    }
    let addon = Addon::start(manifest("Listener", about)).await;
    let id = r.install(&addon.address()).await.install_id;
    let patch = json!({"sharePlayback": playback, "shareLibrary": library});
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": patch}))
        .await;
    addon
}

/// The events so far, without the parts that are always the same.
async fn heard(addon: &Addon) -> Vec<String> {
    let asked = addon.asked().await;
    let events = asked.iter().filter(|at| *at != "/manifest.json");
    events
        .map(|at| {
            at.replace("&duration=6000000.json", "")
                .replace("currentTime=", "")
        })
        .collect()
}

async fn heard_soon(addon: &Addon, wanted: &[&str]) {
    for _ in 0..300 {
        if heard(addon).await == wanted {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // Nothing more may follow.
    a_while().await;
    assert_eq!(heard(addon).await, wanted);
}

async fn start(r: &Rig, kind: &str, id: &str) -> String {
    let id = open(r, kind, id, None).await.session_id;
    complete(r, &id).await;
    r.play(&id).await;
    r.show().await;
    id
}

async fn at(r: &Rig, seconds: f64) {
    let load_id = loaded(r).len() as u64;
    r.say(PlayerEvent::Position { load_id, seconds });
    let ms = (seconds * 1000.0) as u64;
    player(r, |p| p.position_ms == ms).await;
}

async fn pause(r: &Rig, paused: bool) {
    r.ok(json!({"type": "setPaused", "paused": paused})).await;
    player(r, |p| p.paused == paused).await;
}

async fn seek(r: &Rig, ms: u64) {
    r.ok(json!({"type": "seek", "positionMs": ms})).await;
    player(r, |p| p.position_ms == ms).await;
}

/// Plays, stops and saves a film.
async fn use_everything(r: &Rig) {
    start(r, "movie", "m").await;
    r.ok(
        json!({"type": "setInLibrary", "metaKind": "movie", "metaId": "m", "name": "Film",
        "inLibrary": true}),
    )
    .await;
    r.ok(json!({"type": "stop"})).await;
    a_while().await;
}

#[tokio::test]
async fn nothing_is_sent_by_default() {
    let r = rig();
    let _addon = library(&r).await;
    let quiet = listener(&r, json!({}), false, false).await;
    use_everything(&r).await;
    assert_eq!(heard(&quiet).await, [""; 0]);
}

#[tokio::test]
async fn other_types_and_switched_off_addons_get_nothing() {
    let r = rig();
    let _addon = library(&r).await;
    let off = listener(&r, json!({"id": "off"}), true, true).await;
    let id = r.addons().await.last().unwrap().install_id.clone();
    r.ok(json!({"type": "updateAddon", "installId": id, "patch": {"enabled": false}}))
        .await;
    let other = listener(&r, json!({"types": ["series"]}), true, true).await;
    let prefix = listener(&r, json!({"idPrefixes": ["tt"]}), true, true).await;
    use_everything(&r).await;
    for addon in [&off, &other, &prefix] {
        assert_eq!(heard(addon).await, [""; 0]);
    }
}

#[tokio::test]
async fn sends_start_pause_stop() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    start(&r, "movie", "m").await;
    at(&r, 1.0).await;
    pause(&r, true).await;
    pause(&r, false).await;
    at(&r, 2.5).await;
    r.ok(json!({"type": "stop"})).await;
    let want = [
        "/player/movie/m/action=start&0",
        "/player/movie/m/action=pause&1000",
        "/player/movie/m/action=start&1000",
        "/player/movie/m/action=stop&2500",
    ];
    heard_soon(&addon, &want).await;
}

#[tokio::test]
async fn the_end_is_a_stop() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    start(&r, "movie", "m").await;
    seek(&r, 5_999_000).await;
    let load_id = 1;
    r.say(PlayerEvent::Ended { load_id });
    player(&r, |p| p.phase == PlayerPhase::Ended).await;
    let want = [
        "/player/movie/m/action=start&0",
        "/player/movie/m/action=stop&5999000",
    ];
    heard_soon(&addon, &want).await;
    r.ok(json!({"type": "stop"})).await;
    heard_soon(&addon, &want).await;
}

#[tokio::test]
async fn a_seek_sends_the_state_again() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    start(&r, "movie", "m").await;
    pause(&r, true).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    seek(&r, 600_000).await;
    seek(&r, 700_000).await;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    seek(&r, 800_000).await;
    let want = [
        "/player/movie/m/action=start&0",
        "/player/movie/m/action=pause&0",
        "/player/movie/m/action=pause&600000",
        "/player/movie/m/action=pause&800000",
    ];
    heard_soon(&addon, &want).await;
}

#[tokio::test]
async fn changing_source_sends_nothing() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    let id = start(&r, "movie", "m").await;
    at(&r, 1.5).await;
    let playing = r.snapshot().await.player.stream_id;
    let list = complete(&r, &id).await.streams;
    let other = list
        .iter()
        .find(|s| Some(&s.stream_id) != playing.as_ref())
        .unwrap();
    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": other.stream_id}))
        .await;
    player(&r, |_| loaded(&r).len() == 2).await;
    r.show().await;
    at(&r, 2.0).await;
    heard_soon(&addon, &["/player/movie/m/action=start&0"]).await;
}

#[tokio::test]
async fn the_next_episode_stops_the_first() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, true).await;
    start(&r, "series", "s").await;
    seek(&r, 5_500_000).await;
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    r.show().await;
    // It was watched, but the addon can tell that from where it stopped.
    let want = [
        "/player/series/s1/action=start&0",
        "/player/series/s1/action=stop&5500000",
        "/player/series/s2/action=start&0",
    ];
    heard_soon(&addon, &want).await;
}

#[tokio::test]
async fn watched_by_itself_sends_no_library_event() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), false, true).await;
    start(&r, "movie", "m").await;
    seek(&r, 5_999_000).await;
    r.say(PlayerEvent::Ended { load_id: 1 });
    player(&r, |p| p.phase == PlayerPhase::Ended).await;
    let state = json!({"type": "getTitleState", "metaKind": "movie", "metaId": "m"});
    let state = serde_json::to_string(&r.ok(state).await).unwrap();
    assert!(state.contains("\"watched\":true"), "{state}");
    heard_soon(&addon, &[]).await;
}

#[tokio::test]
async fn library_changes_are_sent() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), false, true).await;
    let film = |command: &str, more: Value| {
        let mut all = json!({"type": command, "metaKind": "movie", "metaId": "m", "name": "Film"});
        for (key, value) in more.as_object().unwrap() {
            all[key] = value.clone();
        }
        all
    };
    r.ok(film("setInLibrary", json!({"inLibrary": true}))).await;
    r.ok(film("setInLibrary", json!({"inLibrary": false})))
        .await;
    r.ok(film(
        "setWatched",
        json!({"videoIds": ["m"], "watched": true}),
    ))
    .await;
    r.ok(film(
        "setWatched",
        json!({"videoIds": ["m"], "watched": false}),
    ))
    .await;
    let want = [
        "/library/movie/m/action=libraryAdd.json",
        "/library/movie/m/action=libraryRemove.json",
        "/library/movie/m/action=watched.json",
        "/library/movie/m/action=unwatched.json",
    ];
    heard_soon(&addon, &want).await;
}

#[tokio::test]
async fn marking_120_episodes_sends_two_events() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), false, true).await;
    let ids: Vec<String> = (0..120).map(|n| format!("e{n}")).collect();
    r.ok(
        json!({"type": "setWatched", "metaKind": "series", "metaId": "s", "name": "S",
        "videoIds": ids, "watched": true}),
    )
    .await;
    let event = |ids: &[String]| {
        let ids = ids.join("%2C");
        format!("/library/series/s/action=watched&videoId={ids}.json")
    };
    heard_soon(&addon, &[&event(&ids[..100]), &event(&ids[100..])]).await;
}

#[tokio::test]
async fn a_hanging_addon_does_not_mix_up_the_order() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    let at_start = "/player/movie/m/action=start&currentTime=0&duration=6000000.json";
    let never = ResponseTemplate::new(200).set_delay(Duration::from_secs(60));
    addon.answer(at_start, never).await;
    start(&r, "movie", "m").await;
    pause(&r, true).await;
    r.ok(json!({"type": "stop"})).await;
    heard_soon(&addon, &["/player/movie/m/action=start&0"]).await;
    skip(3).await;
    let want = [
        "/player/movie/m/action=start&0",
        "/player/movie/m/action=pause&0",
        "/player/movie/m/action=stop&0",
    ];
    heard_soon(&addon, &want).await;
}

#[tokio::test]
async fn finish_lets_the_last_event_out() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    start(&r, "movie", "m").await;
    at(&r, 1.0).await;
    r.app.finish(Duration::from_millis(700)).await;
    let last = heard(&addon).await.pop();
    assert_eq!(last.as_deref(), Some("/player/movie/m/action=stop&1000"));
}

#[tokio::test]
async fn finish_gives_up_in_time() {
    let r = rig();
    let _addon = library(&r).await;
    let addon = listener(&r, json!({}), true, false).await;
    let at_start = "/player/movie/m/action=start&currentTime=0&duration=6000000.json";
    let never = ResponseTemplate::new(200).set_delay(Duration::from_secs(60));
    addon.answer(at_start, never).await;
    start(&r, "movie", "m").await;
    let began = Instant::now();
    r.app.finish(Duration::from_millis(700)).await;
    let took = began.elapsed().as_millis();
    assert!((700..850).contains(&took), "{took}");
}
