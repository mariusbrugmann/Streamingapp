//! Torrents: the answer, the limits, and what the interface learns.

mod common;

use std::time::Duration;

use common::{Addon, HASH, Rig, play::*, rig, rig_in};
use media_app::api::{
    AppEvent, ErrorCode, PlayerPhase, Settings, StreamKind, TorrentSettings, TorrentUse,
};
use media_core::database::Database;
use serde_json::json;
use tokio::time::timeout;

async fn torrents(r: &Rig) -> TorrentSettings {
    r.snapshot().await.settings.torrents
}

async fn update(r: &Rig, use_torrents: &str, upload: Option<u32>, disk: u32) {
    r.ok(settings(use_torrents, upload, disk)).await;
}

fn settings(use_torrents: &str, upload: Option<u32>, disk: u32) -> serde_json::Value {
    json!({"type": "updateSettings", "settings": {"torrents": {
        "useTorrents": use_torrents, "uploadLimitKb": upload, "diskLimitGb": disk}}})
}

async fn answer(r: &Rig, accept: bool) {
    r.ok(json!({"type": "answerTorrentNotice", "accept": accept}))
        .await;
}

fn calls(r: &Rig) -> Vec<String> {
    r.torrents.calls.lock().unwrap().clone()
}

fn opened(r: &Rig) -> usize {
    r.torrents.opened.lock().unwrap().len()
}

/// The film with one link and one torrent, opened. Returns the session.
async fn film(r: &Rig) -> (Addon, String) {
    let addon = library(r).await;
    let list = json!({"streams": [
        {"name": "720p", "url": "https://cdn.example/SECRET/720p"},
        {"name": "1080p", "infoHash": HASH, "fileIdx": 2,
            "sources": ["tracker:udp://SECRET.example:1/announce"],
            "behaviorHints": {"filename": "Film.mkv"}},
    ]});
    addon.reply("/stream/movie/m.json", list).await;
    let id = open(r, "movie", "m", None).await.session_id;
    complete(r, &id).await;
    (addon, id)
}

async fn torrent_id(r: &Rig, session_id: &str) -> String {
    let now = complete(r, session_id).await;
    let mut streams = now.streams.into_iter();
    let torrent = streams.find(|s| s.kind == StreamKind::Torrent).unwrap();
    assert_eq!(torrent.unsupported_reason, None);
    torrent.stream_id
}

async fn pick_torrent(r: &Rig, session_id: &str) -> String {
    let id = torrent_id(r, session_id).await;
    r.ok(json!({"type": "playStream", "sessionId": session_id, "streamId": id}))
        .await;
    id
}

#[tokio::test]
async fn asks_on_a_new_pc() {
    let r = rig();
    let want = TorrentSettings {
        use_torrents: TorrentUse::Ask,
        upload_limit_kb: Some(1000),
        disk_limit_gb: 10,
    };
    assert_eq!(torrents(&r).await, want);
    assert_eq!(calls(&r), ["limits Some(1000) 10"]);
}

#[tokio::test]
async fn settings_survive_a_restart() {
    let r = rig();
    update(&r, "on", None, 500).await;
    let now = torrents(&r).await;
    assert_eq!(calls(&r).last().unwrap(), "limits None 500");
    let told = r.events().into_iter().find_map(|event| match event {
        AppEvent::SettingsChanged { settings } => Some(settings),
        _ => None,
    });
    let want = Settings {
        torrents: now.clone(),
        ..Settings::default()
    };
    assert_eq!(told, Some(want));
    let dir = r.dir.clone();
    drop(r);
    let r = rig_in(dir);
    assert_eq!(torrents(&r).await, now);
    assert_eq!(now.use_torrents, TorrentUse::On);
    assert_eq!(calls(&r), ["limits None 500"]);
}

#[tokio::test]
async fn damaged_settings_count_as_new() {
    for damaged in [
        "",
        "{",
        r#"{"torrents":{"useTorrents":"on"}}"#,
        r#"{"torrents":{"useTorrents":"on","uploadLimitKb":0,"diskLimitGb":10}}"#,
    ] {
        let r = rig();
        let database = Database::open(&r.dir.path().join("app.db")).unwrap();
        database.set_setting("settings", damaged).unwrap();
        let r = rig_in(r.dir.clone());
        let now = torrents(&r).await;
        assert_eq!(now.use_torrents, TorrentUse::Ask, "{damaged}");
        assert_eq!(now.disk_limit_gb, 10);
    }
}

#[tokio::test]
async fn refuses_limits_out_of_range() {
    let r = rig();
    let before = torrents(&r).await;
    for (upload, disk) in [(63, 10), (100_001, 10), (0, 10), (1000, 0), (1000, 501)] {
        let error = r.error(settings("on", Some(upload), disk)).await;
        assert_eq!(error.code, ErrorCode::InvalidValue);
    }
    assert_eq!(torrents(&r).await, before);
    assert_eq!(calls(&r).len(), 1);
    for (upload, disk) in [(64, 1), (100_000, 500)] {
        update(&r, "ask", Some(upload), disk).await;
    }
}

#[tokio::test]
async fn the_answer_is_saved_before_playing() {
    let r = rig();
    let (_addon, id) = film(&r).await;
    let picked = pick_torrent(&r, &id).await;
    let now = player(&r, |p| p.torrent_notice.is_some()).await;
    assert_eq!(now.torrent_notice.unwrap().stream_id, Some(picked));
    assert_eq!(opened(&r), 0);

    answer(&r, true).await;
    let other = rig_in(r.dir.clone());
    assert_eq!(torrents(&other).await.use_torrents, TorrentUse::On);
    player(&r, |_| !loaded(&r).is_empty()).await;
    let load = r.player.loads.lock().unwrap()[0].clone();
    assert!(load.patient);
    let request = r.torrents.opened.lock().unwrap()[0].clone();
    assert_eq!(
        (request.info_hash.as_str(), request.file_idx),
        (HASH, Some(2))
    );
    assert_eq!(request.filename.as_deref(), Some("Film.mkv"));
    assert_eq!(request.trackers, ["udp://SECRET.example:1/announce"]);

    r.show().await;
    let now = player(&r, |p| p.torrent.as_ref().is_some_and(|t| t.peers == 3)).await;
    assert_eq!(now.torrent_notice, None);
    let activity = now.torrent.unwrap();
    assert_eq!(
        (activity.download_bps, activity.upload_bps),
        (1_200_000, 40_000)
    );
}

#[tokio::test]
async fn declining_hides_torrents() {
    let r = rig();
    let (_addon, id) = film(&r).await;
    pick_torrent(&r, &id).await;
    player(&r, |p| p.torrent_notice.is_some()).await;
    answer(&r, false).await;
    let failed = player(&r, |p| p.phase == PlayerPhase::Failed).await;
    assert!(failed.offered_stream_id.is_some());
    let now = session(&r, &id, |s| s.hidden_count == 1).await;
    let hidden = now.streams.iter().find_map(|s| s.hidden_by.clone());
    assert_eq!(hidden.as_deref(), Some("Torrents are off"));
    assert_eq!(torrents(&r).await.use_torrents, TorrentUse::Off);
    // Their network is of no use any more.
    let calls = r.torrents.calls.lock().unwrap().clone();
    assert_eq!(calls.last().unwrap(), "leave");
    // Titles opened later have it from the start, and so has a new run.
    let r = rig_in(r.dir.clone());
    let id = open(&r, "movie", "m", None).await.session_id;
    assert_eq!(complete(&r, &id).await.hidden_count, 1);
    assert_eq!(opened(&r), 0);
}

#[tokio::test]
async fn torrents_are_listed_while_unanswered() {
    let r = rig();
    let (_addon, id) = film(&r).await;
    torrent_id(&r, &id).await;
    let now = complete(&r, &id).await;
    assert_eq!(now.hidden_count, 0);
    // Play passes over it, and so does what the page announces.
    let picked = now.picked_stream_id.unwrap();
    let picked = now.streams.iter().find(|s| s.stream_id == picked).unwrap();
    assert_eq!(picked.kind, StreamKind::Direct);
    r.play(&id).await;
    assert_eq!(loaded(&r), ["720p"]);
}

#[tokio::test]
async fn closing_the_notice_answers_nothing() {
    let r = rig();
    let (_addon, id) = film(&r).await;
    pick_torrent(&r, &id).await;
    player(&r, |p| p.torrent_notice.is_some()).await;
    r.ok(json!({"type": "dismissTorrentNotice"})).await;
    player(&r, |p| p.phase == PlayerPhase::Idle).await;
    assert_eq!(torrents(&r).await.use_torrents, TorrentUse::Ask);
    pick_torrent(&r, &id).await;
    player(&r, |p| p.torrent_notice.is_some()).await;
}

#[tokio::test]
async fn turning_off_applies_to_open_pages() {
    let r = rig();
    update(&r, "on", Some(1000), 10).await;
    let (_addon, id) = film(&r).await;
    pick_torrent(&r, &id).await;
    player(&r, |_| !loaded(&r).is_empty()).await;
    r.show().await;
    update(&r, "off", Some(1000), 10).await;
    session(&r, &id, |s| s.hidden_count == 1).await;
    let now = player(&r, |p| p.phase == PlayerPhase::Failed).await;
    assert_eq!(now.failures[0].message, "Torrents are turned off.");
    // Filters set later must not bring them back.
    r.take_events();
    r.ok(json!({"type": "setFilters", "filters": {"blockedWords": ["dub"]}}))
        .await;
    a_while().await;
    let last = r.events().into_iter().rev().find_map(|event| match event {
        AppEvent::StreamSessionChanged { session } => Some(session.hidden_count),
        _ => None,
    });
    assert!(last.is_none_or(|hidden| hidden == 1));
    update(&r, "on", Some(1000), 10).await;
    session(&r, &id, |s| s.hidden_count == 0).await;
}

#[tokio::test]
async fn data_can_be_cleared() {
    let r = rig();
    r.ok(json!({"type": "clearTorrentData"})).await;
    assert_eq!(calls(&r).last().unwrap(), "clear");
}

#[tokio::test]
async fn finishing_shuts_torrents_down() {
    let r = rig();
    // Asked once, and stopped before it can wait for anything.
    let _ = timeout(Duration::ZERO, r.app.finish(Duration::from_millis(700))).await;
    assert_eq!(calls(&r).last().unwrap(), "shut down");
}
