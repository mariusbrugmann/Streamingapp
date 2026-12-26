//! What the user sets for the whole app, and what it does.

mod common;

use std::sync::Arc;

use common::{Rig, play::*, rig, rig_in};
use media_app::api::{
    AppEvent, Command, ErrorCode, PlayerPhase, Settings, SourceStatus, StreamSessionView,
    TorrentSettings, TorrentUse,
};
use media_core::{database::Database, player::PlayerEvent};
use serde_json::json;
use tempfile::TempDir;

async fn settings(r: &Rig) -> Settings {
    r.snapshot().await.settings
}

fn calls(r: &Rig) -> Vec<String> {
    r.player.calls.lock().unwrap().clone()
}

#[tokio::test]
async fn play_uses_the_default_quality() {
    let r = rig();
    let _addon = library(&r).await;
    r.set(json!({"playback": {"quality": 720}})).await.unwrap();
    let id = open(&r, "movie", "m", None).await.session_id;
    let tested = |s: &StreamSessionView| s.streams.iter().any(|s| s.status == SourceStatus::Fast);
    session(&r, &id, tested).await;
    assert_eq!(r.tested.lock().unwrap()[0], "720p");
    r.play(&id).await;
    assert_eq!(loaded(&r), ["720p"]);
    // A choice for this title is stronger.
    r.ok(json!({"type": "playBest", "sessionId": id, "quality": "auto"}))
        .await;
    player(&r, |_| loaded(&r).len() == 2).await;
    assert_eq!(loaded(&r)[1], "1080p");
}

#[tokio::test]
async fn link_testing_can_be_turned_off() {
    let r = rig();
    let _addon = library(&r).await;
    r.set(json!({"playback": {"testLinks": false}}))
        .await
        .unwrap();
    let id = open(&r, "series", "s", None).await.session_id;
    let list = complete(&r, &id).await.streams;
    r.play(&id).await;
    r.show().await;
    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": list[0].stream_id}))
        .await;
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    a_while().await;
    assert!(r.tested.lock().unwrap().is_empty());
}

#[tokio::test]
async fn autoplay_off_offers_the_next_episode_only() {
    let r = rig();
    let _addon = library(&r).await;
    r.set(json!({"playback": {"autoplayNext": false}}))
        .await
        .unwrap();
    let id = open(&r, "series", "s", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    let load_id = 1;
    r.say(PlayerEvent::Position {
        load_id,
        seconds: 5999.0,
    });
    r.say(PlayerEvent::Ended { load_id });
    let ended = player(&r, |p| p.phase == PlayerPhase::Ended).await;
    assert_eq!(ended.next.unwrap().starts_in_ms, None);
}

#[tokio::test]
async fn decoding_and_style_apply_at_once_and_after_a_restart() {
    let r = rig();
    a_while().await;
    assert_eq!(calls(&r), ["hardware true", "yellow false boxed false"]);
    r.set(json!({"playback": {"hardwareDecoding": false}, "subtitleStyle": {"yellow": true}}))
        .await
        .unwrap();
    a_while().await;
    let want = ["hardware false", "yellow true boxed false"];
    assert_eq!(calls(&r)[2..], want);
    let dir = r.dir.clone();
    drop(r);
    let r = rig_in(dir);
    a_while().await;
    assert_eq!(calls(&r), want);
}

#[tokio::test]
async fn bad_settings_are_refused_whole() {
    let r = rig();
    r.set(json!({"languages": {"audio": ["ja", "eng", "jpn"]}}))
        .await
        .unwrap();
    let before = settings(&r).await;
    assert_eq!(before.languages.audio, ["jpn", "eng"]);
    let many = [
        "ara", "ben", "bul", "ces", "dan", "deu", "ell", "eng", "est", "fas", "fin",
    ];
    for wrong in [
        json!({"languages": {"subtitles": many}}),
        json!({"languages": {"subtitles": ["xx1"]}}),
        json!({"torrents": {"diskLimitGb": 0}}),
    ] {
        let mut all = json!({"playback": {"autoplayNext": false}});
        all.as_object_mut()
            .unwrap()
            .extend(wrong.as_object().unwrap().clone());
        assert_eq!(r.set(all).await.unwrap_err().code, ErrorCode::InvalidValue);
        assert_eq!(settings(&r).await, before);
    }
    // This does not even count as a command.
    let quality = json!({"type": "updateSettings", "settings": {"playback": {"quality": 3000}}});
    assert!(serde_json::from_value::<Command>(quality).is_err());
}

#[tokio::test(flavor = "multi_thread")]
async fn settings_apply_in_the_order_they_were_sent() {
    let r = rig();
    let base = settings(&r).await;
    let runtime = tokio::runtime::Handle::current();
    std::thread::scope(|threads| {
        for yellow in [true, false] {
            let (r, base, runtime) = (&r, &base, &runtime);
            threads.spawn(move || {
                for n in 0..25 {
                    let mut settings = base.clone();
                    settings.subtitle_style.yellow = yellow;
                    settings.subtitle_style.boxed = n % 2 == 0;
                    let change = r.app.dispatch(Command::UpdateSettings { settings });
                    runtime.block_on(change).unwrap();
                }
            });
        }
    });
    a_while().await;
    let last = r.events().into_iter().rev().find_map(|event| match event {
        AppEvent::SettingsChanged { settings } => Some(settings),
        _ => None,
    });
    let now = settings(&r).await;
    assert_eq!(last.as_ref(), Some(&now));
    let style = now.subtitle_style;
    let told = format!("yellow {} boxed {}", style.yellow, style.boxed);
    assert_eq!(calls(&r).last(), Some(&told));
    let r = rig_in(r.dir.clone());
    assert_eq!(settings(&r).await, now);
}

/// Starts the app with what an earlier version or a damaged file left behind.
fn left_behind(saved: &[(&str, &str)]) -> Rig {
    let dir = Arc::new(TempDir::new().unwrap());
    let database = Database::open(&dir.path().join("app.db")).unwrap();
    for (name, value) in saved {
        database.set_setting(name, value).unwrap();
    }
    rig_in(dir)
}

#[tokio::test]
async fn settings_of_stage_6_are_kept() {
    let stage_6 = r#"{"torrents":{"useTorrents":"on","uploadLimitKb":500,"diskLimitGb":20}}"#;
    let r = left_behind(&[("settings", stage_6), ("audio_language", "jpn")]);
    let now = settings(&r).await;
    let torrents = TorrentSettings {
        // It agreed to less than what torrents do now.
        use_torrents: TorrentUse::Ask,
        upload_limit_kb: Some(500),
        disk_limit_gb: 20,
    };
    assert_eq!(now.torrents, torrents);
    assert_eq!(now.playback, Settings::default().playback);
    assert_eq!(now.languages.audio, ["jpn"]);
}

#[tokio::test]
async fn one_unreadable_part_does_not_lose_the_others() {
    let good = r#""torrents":{"useTorrents":"on","acceptedNotice":3,"uploadLimitKb":500,
        "diskLimitGb":20}"#;
    for bad in [r#"{"audio":7}"#, r#"{"subtitles":["xx1"]}"#, "null"] {
        let r = left_behind(&[("settings", &format!(r#"{{"languages":{bad},{good}}}"#))]);
        let now = settings(&r).await;
        assert_eq!(now.torrents.use_torrents, TorrentUse::On, "{bad}");
        assert_eq!(now.languages, Settings::default().languages);
    }
    // That notice promised fewer tests.
    let old = r#"{"torrents":{"useTorrents":"on","acceptedNotice":2}}"#;
    let now = settings(&left_behind(&[("settings", old)])).await;
    assert_eq!(now.torrents.use_torrents, TorrentUse::Ask);
    let bad = r#"{"torrents":{"useTorrents":"on"},"playback":{"quality":720,"new":1}}"#;
    let now = settings(&left_behind(&[("settings", bad)])).await;
    assert_eq!(now.torrents.use_torrents, TorrentUse::Ask);
    assert_eq!(serde_json::to_value(now.playback.quality).unwrap(), 720);
}

#[tokio::test]
async fn remembered_languages_become_settings() {
    let r = left_behind(&[("audio_language", "jpn"), ("subtitle_language", "eng")]);
    let now = settings(&r).await.languages;
    assert_eq!(
        (now.audio, now.subtitles),
        (vec!["jpn".into()], vec!["eng".into()])
    );
    assert!(now.show_subtitles);
    // Once they are saved, what was remembered no longer counts.
    r.set(json!({"languages": {"audio": [], "subtitles": ["dan"]}}))
        .await
        .unwrap();
    let now = settings(&rig_in(r.dir.clone())).await.languages;
    assert_eq!((now.audio, now.subtitles), (vec![], vec!["dan".into()]));

    let r = left_behind(&[("subtitle_language", "off")]);
    let now = settings(&r).await.languages;
    assert!(!now.show_subtitles && now.subtitles.is_empty());
}
