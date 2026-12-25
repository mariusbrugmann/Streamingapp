//! Clearing what was saved, and a log that holds nothing private.

mod common;

use std::{fs, time::Duration};

use common::{Addon, HASH, Rig, manifest, play::*, rig, rig_in};
use media_app::api::{AppEvent, AppSnapshot, ErrorCode, PlayerPhase, RecentStart, Reply};
use media_core::player::{FailReason, PlayerEvent};
use serde_json::json;

async fn starts(r: &Rig) -> Vec<RecentStart> {
    match r.ok(json!({"type": "getRecentStarts"})).await {
        Reply::RecentStarts { starts } => starts,
        other => panic!("{other:?}"),
    }
}

async fn starts_soon(r: &Rig, count: usize) -> Vec<RecentStart> {
    for _ in 0..300 {
        let now = starts(r).await;
        if now.len() == count {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{:?}", starts(r).await);
}

async fn begin(r: &Rig, kind: &str, id: &str) -> String {
    let id = open(r, kind, id, None).await.session_id;
    complete(r, &id).await;
    r.play(&id).await;
    r.show().await;
    id
}

#[tokio::test]
async fn clearing_history_keeps_the_library() {
    let r = rig();
    let _addon = library(&r).await;
    r.ok(
        json!({"type": "setInLibrary", "metaKind": "movie", "metaId": "m", "name": "Film",
        "inLibrary": true}),
    )
    .await;
    r.ok(
        json!({"type": "setWatched", "metaKind": "series", "metaId": "s", "name": "Series",
        "videoIds": ["s1"], "watched": true}),
    )
    .await;
    begin(&r, "movie", "m").await;
    tokio::time::pause();
    r.watch(20, 60).await;
    r.take_events();

    r.ok(json!({"type": "clearHistory"})).await;
    let mut told: Vec<_> = r
        .events()
        .into_iter()
        .filter_map(|event| match event {
            AppEvent::TitleStateChanged { state } if state.videos.is_empty() => {
                Some((state.meta_id, state.in_library))
            }
            _ => None,
        })
        .collect();
    told.sort();
    assert_eq!(told, [("m".to_owned(), true), ("s".to_owned(), false)]);
    player(&r, |p| p.phase == PlayerPhase::Idle).await;
    tokio::time::advance(Duration::from_secs(60)).await;
    // Late news of the film that was playing.
    r.say(PlayerEvent::Position {
        load_id: 1,
        seconds: 61.0,
    });
    tokio::time::resume();
    a_while().await;
    let now = r.snapshot().await;
    assert!(now.continue_watching.is_empty());
    assert_eq!(now.library.len(), 1);
    assert_eq!(now.library[0].watch, None);
    let again = rig_in(r.dir.clone()).snapshot().await;
    assert_eq!(again.library, now.library);
}

#[tokio::test]
async fn clearing_timings_forgets_starts() {
    let r = rig();
    let _addon = library(&r).await;
    assert_eq!(starts(&r).await, []);
    for _ in 0..2 {
        begin(&r, "movie", "m").await;
        r.ok(json!({"type": "stop"})).await;
    }
    let found = starts_soon(&r, 2).await;
    let start = &found[0];
    assert_eq!(
        (start.addon_name.as_str(), start.host.as_str()),
        ("Library", "cdn.example")
    );
    assert!(start.first_frame_ms.is_some() && start.attempts == 1);
    assert!(start.at_ms > 1_700_000_000_000);
    let known = |r: AppSnapshot| r.settings;
    let before = known(r.snapshot().await);
    let id = open(&r, "movie", "m", None).await.session_id;
    let fast = |s: &media_app::api::StreamSessionView| {
        let mut reasons = s.streams.iter().flat_map(|s| &s.reasons);
        reasons.any(|reason| reason.contains("Usually starts"))
    };
    assert!(fast(&complete(&r, &id).await));
    r.take_events();
    r.ok(json!({"type": "clearTimings"})).await;
    session(&r, &id, |s| !fast(s)).await;
    assert_eq!(starts(&r).await, []);
    assert_eq!(known(r.snapshot().await), before);
}

/// The same for every start of the app.
fn comparable(mut snapshot: AppSnapshot) -> AppSnapshot {
    snapshot.player.revision = 0;
    snapshot
}

#[tokio::test]
async fn deleting_everything_leaves_a_fresh_app() {
    let fresh = comparable(rig().snapshot().await);
    let r = rig();
    let addon = library(&r).await;
    r.ok(json!({"type": "createProfile", "name": "PRIVATE-profile"}))
        .await;
    r.install(&addon.address()).await;
    r.set(
        json!({"playback": {"quality": 720}, "torrents": {"useTorrents": "on"},
        "languages": {"subtitles": ["ger"]}}),
    )
    .await
    .unwrap();
    for command in [
        json!({"type": "setVolume", "percent": 40}),
        json!({"type": "setMuted", "muted": true}),
        json!({"type": "setSpeed", "speed": 1.5}),
        json!({"type": "setSubtitleSize", "percent": 150}),
        json!({"type": "setSubtitleDelay", "delayMs": 500}),
        json!({"type": "setFilters", "filters": {"maxResolution": 1080}}),
        json!({"type": "setInLibrary", "metaKind": "movie", "metaId": "x",
            "name": "PRIVATE-title", "inLibrary": true}),
    ] {
        r.ok(command).await;
    }
    let old = begin(&r, "movie", "m").await;
    let data = || {
        let data = fs::read(r.dir.path().join("app.db")).unwrap();
        String::from_utf8_lossy(&data).into_owned()
    };
    assert!(data().contains("PRIVATE-title") && data().contains("PRIVATE-profile"));
    r.take_events();

    r.ok(json!({"type": "deleteAllData"})).await;
    let told = r.events().into_iter().find_map(|event| match event {
        AppEvent::Reset { snapshot } => Some(snapshot),
        _ => None,
    });
    player(&r, |p| {
        p.phase == PlayerPhase::Idle && p.volume == 100 && !p.muted
    })
    .await;
    a_while().await;
    assert_eq!(comparable(r.snapshot().await), fresh);
    let mut told = comparable(told.unwrap());
    // The player hears of it a moment later.
    told.player = fresh.player.clone();
    assert_eq!(told, fresh);
    assert!(!data().contains("PRIVATE"));
    assert!(r.torrents.calls.lock().unwrap().contains(&"forget".into()));
    assert_eq!(starts(&r).await, []);
    let gone = json!({"type": "playBest", "sessionId": old, "quality": null});
    assert_eq!(r.error(gone).await.code, ErrorCode::NotFound);

    r.install(&addon.address()).await;
    begin(&r, "movie", "m").await;
    let after = rig_in(r.dir.clone()).snapshot().await;
    assert_eq!((after.addons.len(), after.player.volume), (1, 100));
}

async fn log(r: &Rig) -> String {
    match r.ok(json!({"type": "exportLog"})).await {
        Reply::SavedFile { name } => {
            assert!(name.ends_with(".txt"), "{name}");
            fs::read_to_string(r.dir.path().join("downloads").join(name)).unwrap()
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn the_log_holds_nothing_private() {
    let r = rig();
    r.ok(json!({"type": "renameProfile", "profileId": "1", "name": "PRIVATE-profile"}))
        .await;
    let about = json!({"resources": ["stream", "meta", "catalog", "subtitles"],
        "catalogs": [{"type": "movie", "id": "all", "extra": [{"name": "search"}]}]});
    let addon = Addon::start(manifest("Library", about)).await;
    let film = json!({"id": "PRIVATE-id", "type": "movie", "name": "PRIVATE-title"});
    let source = |name: &str| {
        json!({"name": format!("PRIVATE-{name}"), "url": format!("https://cdn.example/SECRET/{name}"),
            "behaviorHints": {"filename": "PRIVATE-file.mkv",
                "proxyHeaders": {"request": {"X-Key": "SECRET"}}}})
    };
    let torrent = json!({"name": "PRIVATE-torrent", "infoHash": HASH,
        "sources": ["tracker:udp://SECRET.example:1/announce"]});
    let subtitles = json!({"id": "PRIVATE-sub", "lang": "eng",
        "url": addon.address().replace("manifest.json", "files/PRIVATE.srt")});
    for (at, body) in [
        ("/meta/movie/PRIVATE-id.json", json!({"meta": film})),
        (
            "/catalog/movie/all/search=PRIVATE-search.json",
            json!({"metas": [film]}),
        ),
        (
            "/stream/movie/PRIVATE-id.json",
            json!({"streams": [source("1080p"), source("720p"), torrent]}),
        ),
        (
            "/subtitles/movie/PRIVATE-id/filename=PRIVATE-file.mkv.json",
            json!({"subtitles": [subtitles]}),
        ),
    ] {
        addon.reply(at, body).await;
    }
    r.install(&addon.address()).await;
    r.ok(json!({"type": "search", "requestId": "1", "text": "PRIVATE-search"}))
        .await;
    let id = open(&r, "movie", "PRIVATE-id", None).await.session_id;
    let streams = complete(&r, &id).await.streams;
    r.play(&id).await;
    let failed = |load_id| PlayerEvent::Failed {
        load_id,
        reason: FailReason::ConnectionLost,
    };
    r.say(failed(1));
    player(&r, |_| loaded(&r).len() == 2).await;
    r.show().await;
    let wrong = json!({"type": "openLink", "target": {"type": "stream", "sessionId": id,
        "streamId": "PRIVATE-none"}});
    r.error(wrong).await;
    let torrent = streams
        .iter()
        .find(|s| s.kind == media_app::api::StreamKind::Torrent);
    r.set(json!({"torrents": {"useTorrents": "on"}}))
        .await
        .unwrap();
    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": torrent.unwrap().stream_id}))
        .await;
    player(&r, |_| loaded(&r).len() == 3).await;
    r.show().await;
    r.ok(json!({"type": "stop"})).await;
    r.ok(json!({"type": "createProfile", "name": "PRIVATE-second"}))
        .await;
    player(&r, |p| p.phase == PlayerPhase::Idle).await;
    let text = log(&r).await;
    for private in [
        "PRIVATE",
        "SECRET",
        HASH,
        "127.0.0.1/",
        r.dir.path().to_str().unwrap(),
    ] {
        assert!(!text.contains(private), "{private} in:\n{text}");
    }
    for wanted in [
        "9.8.7",
        "test player 6.5",
        "cdn.example",
        "Library",
        "The connection was lost.",
        "torrent",
        "NotFound",
    ] {
        assert!(text.contains(wanted), "no {wanted} in:\n{text}");
    }
}

#[tokio::test]
async fn a_reset_empties_the_log_too() {
    let r = rig();
    let _addon = library(&r).await;
    begin(&r, "movie", "m").await;
    assert!(log(&r).await.contains("cdn.example"));
    r.ok(json!({"type": "deleteAllData"})).await;
    a_while().await;
    let text = log(&r).await;
    assert!(!text.contains("cdn.example"), "{text}");
}

#[tokio::test]
async fn known_addons_are_recognised_after_a_reset_and_a_restart() {
    let r = rig();
    let addon = Addon::start(manifest("Library", json!({"resources": ["stream"]}))).await;
    r.ok(json!({"type": "deleteAllData"})).await;
    r.install(&addon.address()).await;
    let r = rig_in(r.dir.clone());
    let again =
        json!({"type": "installAddon", "target": {"type": "text", "text": addon.address()}});
    assert_eq!(r.error(again).await.code, ErrorCode::AlreadyInstalled);
}

#[tokio::test]
async fn nothing_that_was_under_way_comes_back_after_deleting_all_data() {
    let r = rig();
    let addon = library(&r).await;
    let other = Addon::start(manifest("Other", json!({"id": "other"}))).await;
    slowly(
        &other,
        "/manifest.json",
        manifest("Other", json!({"id": "other"})),
    )
    .await;
    let film = json!({"meta": {"id": "m", "type": "movie", "name": "Film"}});
    slowly(&addon, "/meta/movie/m.json", film).await;
    let (installed, added, watched, ()) = tokio::join!(
        r.send(
            json!({"type": "installAddon", "target": {"type": "text", "text": other.address()}})
        ),
        r.send(
            json!({"type": "setInLibrary", "metaKind": "movie", "metaId": "m", "name": "Film",
            "inLibrary": true})
        ),
        r.send(
            json!({"type": "setWatched", "metaKind": "movie", "metaId": "m", "name": "Film",
            "videoIds": ["m"], "watched": true})
        ),
        async {
            a_while().await;
            r.ok(json!({"type": "deleteAllData"})).await;
        }
    );
    for refused in [installed, added, watched] {
        assert_eq!(
            refused.unwrap_err().message,
            "All data was deleted in the meantime."
        );
    }
    let now = r.snapshot().await;
    assert!(now.addons.is_empty() && now.library.is_empty() && now.continue_watching.is_empty());
}
