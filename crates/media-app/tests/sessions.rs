//! Sources and playback, with a scripted player.

mod common;

use std::time::Duration;

use common::{Addon, Rig, manifest, rig, rig_in};
use media_app::api::{
    AddonStatus, AppEvent, ErrorCode, PlayerPhase, PlayerSnapshot, ProbeState, Reply, StreamKind,
    StreamPhase, StreamSessionView,
};
use media_core::player::{FailReason, PlayerEvent, Track, TrackKind};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

fn sources(names: &[&str]) -> Value {
    let list: Vec<Value> = names
        .iter()
        .map(|name| {
            json!({"name": name, "url": format!("https://cdn.example/SECRET/{name}"),
                "behaviorHints": {"proxyHeaders": {"request": {"X-Key": "SECRET"}}}})
        })
        .collect();
    json!({"streams": list})
}

/// An addon with a film `m` and a series `s`.
async fn library(r: &Rig) -> Addon {
    let addon = Addon::start(manifest("Library", json!({}))).await;
    let film = json!({"id": "m", "type": "movie", "name": "Film", "runtime": "100 min",
        "background": "https://img.example/b.jpg"});
    addon
        .reply("/meta/movie/m.json", json!({"meta": film}))
        .await;
    let video = |id: &str, season: u32, episode: u32, released: &str| {
        json!({"id": id, "title": format!("Part {id}"), "season": season, "episode": episode,
            "released": released})
    };
    let series = json!({"id": "s", "type": "series", "name": "Series", "videos": [
        video("s0", 0, 1, "2020-01-01"),
        video("s3", 1, 3, "2999-01-01"),
        video("s1", 1, 1, "2020-01-01T00:00:00Z"),
        video("s2", 1, 2, "2020-01-08"),
    ]});
    addon
        .reply("/meta/series/s.json", json!({"meta": series}))
        .await;
    addon
        .reply("/stream/movie/m.json", sources(&["1080p", "720p"]))
        .await;
    for id in ["s0", "s1", "s2", "s3"] {
        addon
            .reply(&format!("/stream/series/{id}.json"), sources(&["1080p"]))
            .await;
    }
    r.install(&addon.address()).await;
    addon
}

async fn open(r: &Rig, kind: &str, id: &str, video: Option<&str>) -> StreamSessionView {
    let command = json!({"type": "openStreamSession", "metaKind": kind, "metaId": id,
        "videoId": video, "name": "Known name"});
    match r.ok(command).await {
        Reply::Session { session } => session,
        other => panic!("{other:?}"),
    }
}

/// The latest state of a session once it is as wanted.
async fn session(
    r: &Rig,
    id: &str,
    wanted: impl Fn(&StreamSessionView) -> bool,
) -> StreamSessionView {
    r.event(|event| match event {
        AppEvent::StreamSessionChanged { session } if session.session_id == id => {
            wanted(session).then(|| session.clone())
        }
        _ => None,
    })
    .await
}

async fn complete(r: &Rig, session_id: &str) -> StreamSessionView {
    session(r, session_id, |s| s.phase == StreamPhase::Complete).await
}

async fn player(r: &Rig, wanted: impl Fn(&PlayerSnapshot) -> bool) -> PlayerSnapshot {
    for _ in 0..500 {
        let now = r.snapshot().await.player;
        if wanted(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{:#?}", r.snapshot().await.player);
}

fn loaded(r: &Rig) -> Vec<String> {
    let loads = r.player.loads.lock().unwrap();
    loads
        .iter()
        .map(|load| load.url.path().trim_start_matches("/SECRET/").to_owned())
        .collect()
}

impl Rig {
    fn say(&self, event: PlayerEvent) {
        self.player_events.send(event).unwrap();
    }

    /// Lets the latest load show its first picture.
    async fn show(&self) -> PlayerSnapshot {
        let load_id = loaded(self).len() as u64;
        self.say(PlayerEvent::Opened { load_id });
        self.say(PlayerEvent::Duration {
            load_id,
            seconds: 6000.0,
        });
        self.say(PlayerEvent::FirstFrame { load_id });
        player(self, |p| p.phase == PlayerPhase::Playing).await
    }

    async fn play(&self, session_id: &str) {
        self.ok(json!({"type": "playBest", "sessionId": session_id, "quality": null}))
            .await;
        player(self, |p| p.phase == PlayerPhase::Opening).await;
    }
}

#[tokio::test]
async fn opening_a_title_streams_its_sources() {
    let r = rig();
    let library = library(&r).await;
    let mut list = sources(&["Film 1080p HEVC", "720p"]);
    list["streams"][0]["description"] =
        json!("💾 9 GB 🇬🇧\u{202e}\nhttps://a.example/SECRET\n👤 12");
    library.reply("/stream/movie/m.json", list).await;
    let first = open(&r, "movie", "m", None).await;
    assert_eq!(
        (first.video_id.as_str(), first.phase),
        ("m", StreamPhase::Fetching)
    );
    assert_eq!(first.addons[0].status, AddonStatus::Waiting);
    let tested = |s: &StreamSessionView| s.streams.iter().any(|s| s.probe == ProbeState::Ok);
    let done = session(&r, &first.session_id, tested).await;
    assert_eq!(
        (done.phase, done.addons[0].count),
        (StreamPhase::Complete, 2)
    );
    let best = &done.streams[0];
    assert_eq!(done.picked_stream_id.as_ref(), Some(&best.stream_id));
    assert_eq!(
        (best.kind, best.resolution),
        (StreamKind::Direct, Some(1080))
    );
    assert_eq!(
        best.description.as_deref(),
        Some("💾 9 GB 🇬🇧\n[link]\n👤 12")
    );
    assert_eq!(best.video_codec.as_deref(), Some("HEVC"));
    assert_eq!(best.languages, ["eng"]);
    assert_eq!(
        (best.size_bytes, best.bitrate_mbps),
        (Some(9_000_000_000), Some(12.0))
    );
    assert_eq!(best.reasons, ["1080p", "Link tested"]);
    assert_eq!(best.addon_names, ["Library"]);
    let revisions: Vec<u64> = r
        .events()
        .iter()
        .filter_map(|e| match e {
            AppEvent::StreamSessionChanged { session } => Some(session.revision),
            _ => None,
        })
        .collect();
    assert!(revisions.is_sorted_by(|a, b| a < b), "{revisions:?}");
}

#[tokio::test]
async fn series_opens_first_released_episode() {
    let r = rig();
    let library = library(&r).await;
    assert_eq!(open(&r, "series", "s", None).await.video_id, "s1");
    assert_eq!(open(&r, "series", "s", Some("s2")).await.video_id, "s2");
    let details = json!({"meta": {"id": "d", "type": "series", "name": "D",
        "behaviorHints": {"defaultVideoId": "d9"},
        "videos": [{"id": "d1", "season": 1, "episode": 1}]}});
    library.reply("/meta/series/d.json", details).await;
    assert_eq!(open(&r, "series", "d", None).await.video_id, "d9");
    // Without details the title itself is asked for.
    assert_eq!(open(&r, "movie", "unknown", None).await.video_id, "unknown");
}

#[tokio::test]
async fn failed_details_are_not_asked_for_twice() {
    let r = rig();
    let library = library(&r).await;
    let get = json!({"type": "getMeta", "kind": "movie", "id": "gone"});
    r.error(get.clone()).await;
    let asked = library.asked().await.len();
    open(&r, "movie", "gone", None).await;
    let after = library.asked().await;
    assert!(
        !after[asked..].iter().any(|at| at.starts_with("/meta")),
        "{after:?}"
    );
    // Asking for them again is a new try.
    let details = json!({"meta": {"id": "gone", "type": "movie", "name": "Back"}});
    library.reply("/meta/movie/gone.json", details).await;
    assert!(matches!(r.ok(get).await, Reply::Meta { meta } if meta.preview.name == "Back"));
}

#[tokio::test]
async fn embedded_streams_ask_no_addon() {
    let r = rig();
    let library = library(&r).await;
    let own = sources(&["480p"])["streams"].clone();
    let details = json!({"meta": {"id": "e", "type": "movie", "name": "E",
        "videos": [{"id": "e1", "streams": own}]}});
    library.reply("/meta/movie/e.json", details).await;
    let opened = open(&r, "movie", "e", None).await;
    assert_eq!(
        (opened.streams.len(), opened.phase),
        (1, StreamPhase::Complete)
    );
    r.play(&opened.session_id).await;
    assert_eq!(loaded(&r), ["480p"]);
    let asked = library.asked().await;
    assert!(
        !asked.iter().any(|at| at.starts_with("/stream")),
        "{asked:?}"
    );
}

#[tokio::test]
async fn unsupported_kinds_say_why() {
    let r = rig();
    let library = library(&r).await;
    let hash = "abcdef0123456789abcdef0123456789abcdef01";
    let list = json!({"streams": [
        {"name": "2160p", "infoHash": hash}, {"name": "1080p", "ytId": "x"},
        {"name": "1080p", "externalUrl": "https://a.example/SECRET"},
        {"name": "1080p", "nzbUrl": "https://a.example/SECRET"},
    ]});
    library.reply("/stream/movie/m.json", list).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    let done = complete(&r, &id).await;
    assert_eq!(
        (
            done.streams.len(),
            done.hidden_count,
            &done.picked_stream_id
        ),
        (4, 0, &None)
    );
    for item in &done.streams {
        let why = item.unsupported_reason.as_deref().unwrap();
        let want = if item.kind == StreamKind::Unsupported {
            "Usenet sources are not supported."
        } else {
            "Not available in this version yet."
        };
        assert_eq!(why, want);
    }
    r.ok(json!({"type": "playBest", "sessionId": id, "quality": null}))
        .await;
    let failed = player(&r, |p| p.phase == PlayerPhase::Failed).await;
    assert_eq!(failed.error.unwrap().code, ErrorCode::NothingToPlay);
}

#[tokio::test]
async fn no_stream_addon_differs_from_no_results() {
    let r = rig();
    let details = Addon::start(manifest("Details", json!({"resources": ["meta"]}))).await;
    r.install(&details.address()).await;
    assert!(open(&r, "movie", "m", None).await.addons.is_empty());
    let more = json!({"resources": [{"name": "stream", "types": ["series"]}]});
    let other = Addon::start(manifest("Series only", more)).await;
    r.install(&other.address()).await;
    let opened = open(&r, "movie", "m", None).await;
    assert_eq!(opened.addons[0].status, AddonStatus::Unsupported);
    assert_eq!(opened.phase, StreamPhase::Complete);
    let empty = Addon::start(manifest("Empty", json!({}))).await;
    empty
        .reply("/stream/movie/m.json", json!({"streams": []}))
        .await;
    r.install(&empty.address()).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    let done = complete(&r, &id).await;
    assert_eq!(done.addons[1].status, AddonStatus::Empty);
}

#[tokio::test]
async fn failed_addon_can_be_asked_again() {
    let r = rig();
    let library = library(&r).await;
    library
        .answer("/stream/movie/m.json", ResponseTemplate::new(500))
        .await;
    let id = open(&r, "movie", "m", None).await.session_id;
    let done = complete(&r, &id).await;
    assert_eq!(done.addons[0].status, AddonStatus::Error);
    library
        .reply("/stream/movie/m.json", sources(&["1080p"]))
        .await;
    let install_id = &done.addons[0].install_id;
    r.ok(json!({"type": "retryAddon", "sessionId": id, "installId": install_id}))
        .await;
    session(&r, &id, |s| s.addons[0].status == AddonStatus::Done).await;
}

#[tokio::test]
async fn play_best_then_choose_from_the_list() {
    let r = rig();
    let _library = library(&r).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    let done = complete(&r, &id).await;
    r.play(&id).await;
    let playing = r.show().await;
    let title = playing.title.unwrap();
    assert_eq!(
        (title.name.as_str(), title.meta_id.as_str(), title.label),
        ("Film", "m", None)
    );
    assert_eq!(title.artwork.as_deref(), Some("https://img.example/b.jpg"));
    assert!(playing.timing.unwrap().first_frame_ms.is_some());
    assert_eq!(playing.session_id.as_ref(), Some(&id));
    r.say(PlayerEvent::Position {
        load_id: 1,
        seconds: 600.0,
    });
    let tracks = vec![Track {
        id: 1,
        kind: TrackKind::Audio,
        label: "Eng\u{202e}lish".into(),
        language: Some("eng".into()),
        selected: true,
    }];
    r.say(PlayerEvent::Tracks { load_id: 1, tracks });
    let now = player(&r, |p| {
        p.position_ms == 600_000 && !p.audio_tracks.is_empty()
    })
    .await;
    assert_eq!(now.audio_tracks[0].label, "English");
    assert_eq!(now.qualities.iter().filter(|q| q.available).count(), 3);

    let other = done
        .streams
        .iter()
        .find(|s| s.name.as_deref() == Some("720p"))
        .unwrap();
    let choose = json!({"type": "playStream", "sessionId": id, "streamId": other.stream_id});
    r.ok(choose).await;
    player(&r, |p| p.stream_id.as_ref() == Some(&other.stream_id)).await;
    assert_eq!(loaded(&r), ["1080p", "720p"]);
    assert_eq!(r.player.loads.lock().unwrap()[1].start_seconds, 600.0);
}

#[tokio::test]
async fn a_failure_says_whether_the_user_chose_the_source() {
    let r = rig();
    library(&r).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    let first = complete(&r, &id).await.streams[0].stream_id.clone();
    let fail = async |load_id: u64| {
        for _ in 0..400 {
            if loaded(&r).len() as u64 >= load_id {
                let reason = FailReason::HttpStatus(404);
                r.say(PlayerEvent::Failed { load_id, reason });
                return;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("load {load_id} never came");
    };
    r.play(&id).await;
    fail(1).await;
    fail(2).await;
    let gave_up = player(&r, |p| p.phase == PlayerPhase::Failed).await;
    // Something is offered in both cases, so that alone does not tell them apart.
    assert!(gave_up.offered_stream_id.is_some());
    assert!(!gave_up.chosen_by_user);

    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": first}))
        .await;
    fail(3).await;
    player(&r, |p| p.phase == PlayerPhase::Failed && p.chosen_by_user).await;
}

#[tokio::test]
async fn controls_reach_the_player() {
    let r = rig();
    let _library = library(&r).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    for command in [
        json!({"type": "setPaused", "paused": true}),
        json!({"type": "seek", "positionMs": 61500}),
        json!({"type": "setSpeed", "speed": 1.5}),
        json!({"type": "selectAudio", "trackId": 2}),
        json!({"type": "selectSubtitle", "trackId": null}),
        json!({"type": "setVolume", "percent": 200}),
    ] {
        r.ok(command).await;
    }
    player(&r, |p| p.volume == 100 && p.speed == 1.5).await;
    let calls = r.player.calls.lock().unwrap().clone();
    let want = [
        "paused true",
        "seek 61.5",
        "speed 1.5",
        "Audio Some(2)",
        "Subtitle None",
        "volume 100",
    ];
    assert!(calls.ends_with(&want.map(str::to_owned)), "{calls:?}");
    r.ok(json!({"type": "setQuality", "quality": 720})).await;
    player(&r, |_| loaded(&r) == ["1080p", "720p"]).await;
}

#[tokio::test]
async fn play_again_after_stop() {
    let r = rig();
    let _library = library(&r).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    let play = json!({"type": "playBest", "sessionId": id, "quality": 720});
    r.ok(play).await;
    player(&r, |_| loaded(&r) == ["720p"]).await;
    r.show().await;
    r.ok(json!({"type": "stop"})).await;
    let idle = player(&r, |p| p.phase == PlayerPhase::Idle).await;
    assert_eq!((idle.title, idle.session_id), (None, None));
    // The quality belonged to the last time.
    r.play(&id).await;
    assert_eq!(loaded(&r), ["720p", "1080p"]);
}

#[tokio::test]
async fn closing_the_page_keeps_playing_title_alive() {
    let r = rig();
    let _library = library(&r).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    let done = complete(&r, &id).await;
    let other = open(&r, "series", "s", None).await.session_id;
    r.play(&id).await;
    for id in [&id, &other] {
        r.ok(json!({"type": "closeStreamSession", "sessionId": id}))
            .await;
    }
    assert_eq!(r.show().await.title.unwrap().name, "Film");
    let choose = |session: &str| {
        json!({"type": "playStream", "sessionId": session,
            "streamId": done.streams[1].stream_id})
    };
    r.ok(choose(&id)).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    assert_eq!(r.error(choose(&other)).await.code, ErrorCode::NotFound);
    r.ok(json!({"type": "stop"})).await;
    assert_eq!(r.error(choose(&id)).await.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn stop_during_start_leaves_nothing_running() {
    let r = rig();
    let library = library(&r).await;
    let slow = ResponseTemplate::new(200)
        .set_body_json(sources(&["1080p"]))
        .set_delay(Duration::from_millis(200));
    library.answer("/stream/movie/m.json", slow).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    r.ok(json!({"type": "playBest", "sessionId": id, "quality": null}))
        .await;
    r.ok(json!({"type": "stop"})).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(loaded(&r).is_empty());
    assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Idle);
}

#[tokio::test]
async fn another_title_replaces_the_first() {
    let r = rig();
    let _library = library(&r).await;
    let film = open(&r, "movie", "m", None).await.session_id;
    let series = open(&r, "series", "s", None).await.session_id;
    complete(&r, &film).await;
    complete(&r, &series).await;
    r.play(&film).await;
    r.play(&series).await;
    let now = player(&r, |p| p.session_id.as_ref() == Some(&series)).await;
    assert_eq!(now.title.unwrap().label.as_deref(), Some("S1 E1 · Part s1"));
    // News about the film's load is ignored.
    r.say(PlayerEvent::FirstFrame { load_id: 1 });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Opening);
}

#[tokio::test]
async fn next_episode_uses_the_apps_opener() {
    let r = rig();
    let _library = library(&r).await;
    let first = open(&r, "series", "s", None).await.session_id;
    complete(&r, &first).await;
    r.play(&first).await;
    r.show().await;
    // The page was left while watching.
    r.ok(json!({"type": "closeStreamSession", "sessionId": first}))
        .await;
    // Near the end, the next episode is prepared.
    r.say(PlayerEvent::Position {
        load_id: 1,
        seconds: 5900.0,
    });
    let next = player(&r, |p| p.next.is_some()).await.next.unwrap();
    assert_eq!(
        (next.video_id.as_str(), next.label.as_str()),
        ("s2", "S1 E2 · Part s2")
    );
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    let now = r.show().await;
    let second = now.session_id.clone().unwrap();
    assert_ne!(second, first);
    assert_eq!(now.title.unwrap().video_id, "s2");
    assert_eq!(now.previous.unwrap().video_id, "s1");
    assert_eq!(session(&r, &second, |_| true).await.video_id, "s2");
    // Its sources can be chosen like any other's.
    let command = json!({"type": "loadRemaining", "sessionId": second});
    r.ok(command).await;
    let gone = json!({"type": "loadRemaining", "sessionId": first});
    assert_eq!(r.error(gone).await.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn previous_episode() {
    let r = rig();
    let _library = library(&r).await;
    let id = open(&r, "series", "s", Some("s2")).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    r.ok(json!({"type": "playPrevious"})).await;
    let now = player(&r, |p| p.title.as_ref().is_some_and(|t| t.video_id == "s1")).await;
    assert!(now.previous.is_none());
    player(&r, |_| loaded(&r).len() == 2).await;
    let next = r.show().await.next;
    assert!(next.is_none() || next.unwrap().video_id == "s2");
    let error = r.error(json!({"type": "playPrevious"})).await;
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test]
async fn volume_is_restored_on_next_launch() {
    let r = rig();
    r.ok(json!({"type": "setVolume", "percent": 35})).await;
    r.ok(json!({"type": "setMuted", "muted": true})).await;
    let again = rig_in(r.dir.clone());
    let now = player(&again, |p| p.muted).await;
    assert_eq!(now.volume, 35);
    assert_eq!(
        *again.player.calls.lock().unwrap(),
        ["volume 35", "muted true"]
    );
}

#[tokio::test]
async fn unknown_session_is_not_found() {
    let r = rig();
    for command in [
        json!({"type": "playBest", "sessionId": "x", "quality": "lower"}),
        json!({"type": "playStream", "sessionId": "x", "streamId": "y"}),
        json!({"type": "loadRemaining", "sessionId": "x"}),
        json!({"type": "retryAddon", "sessionId": "x", "installId": "y"}),
        json!({"type": "playPrevious"}),
    ] {
        assert_eq!(r.error(command).await.code, ErrorCode::NotFound);
    }
    r.ok(json!({"type": "closeStreamSession", "sessionId": "x"}))
        .await;
}
