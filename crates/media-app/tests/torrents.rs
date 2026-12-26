//! Torrents: the answer, the limits, and what the interface learns.

mod common;

use std::{
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use common::{Addon, HASH, Rig, play::*, rig, rig_in};
use media_app::api::{
    AppEvent, ErrorCode, PlayerPhase, Settings, SourceStatus, StreamKind, StreamSessionView,
    TorrentProxyState, TorrentSettings, TorrentState, TorrentUse,
};
use media_core::{
    database::Database,
    player::{Proxy, TorrentRoute},
};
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
async fn finishing_shuts_torrents_down() {
    let r = rig();
    // Asked once, and stopped before it can wait for anything.
    let _ = timeout(Duration::ZERO, r.app.finish(Duration::from_millis(700))).await;
    assert_eq!(
        calls(&r)[calls(&r).len() - 2..],
        ["shut down", "delete all"]
    );
}

/// After it, the player still needs time to stop, and all of that has to be over soon.
#[tokio::test]
async fn finishing_does_not_wait_longer_for_a_slow_disk() {
    let r = rig();
    r.torrents.disk_hangs.store(true, Ordering::SeqCst);
    let began = Instant::now();
    r.app.finish(Duration::from_millis(300)).await;
    let took = began.elapsed().as_millis();
    assert!((300..450).contains(&took), "{took}");
}

#[tokio::test]
async fn an_older_yes_is_asked_again() {
    let r = rig();
    let database = Database::open(&r.dir.path().join("app.db")).unwrap();
    let old = r#"{"torrents":{"useTorrents":"on","uploadLimitKb":null,"diskLimitGb":40}}"#;
    database.set_setting("settings", old).unwrap();
    let r = rig_in(r.dir.clone());
    let now = torrents(&r).await;
    assert_eq!(now.use_torrents, TorrentUse::Ask);
    assert_eq!((now.upload_limit_kb, now.disk_limit_gb), (None, 40));
}

#[tokio::test]
async fn accepting_saves_the_notice_version() {
    let r = rig();
    answer(&r, true).await;
    let database = Database::open(&r.dir.path().join("app.db")).unwrap();
    let saved = database.setting("settings").unwrap().unwrap();
    assert!(saved.contains(r#""acceptedNotice":3"#), "{saved}");
}

#[tokio::test]
async fn an_open_page_starts_testing_once_accepted() {
    let r = rig();
    let (_addon, id) = film(&r).await;
    a_while().await;
    let torrent = torrent_id(&r, &id).await;
    let test = json!({"type": "testSource", "sessionId": id, "streamId": torrent});
    let error = r.error(test.clone()).await;
    assert_eq!(error.message, "Torrents are turned off.");
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(opened(&r), 0);

    answer(&r, true).await;
    let status = |s: &StreamSessionView| {
        let mut streams = s.streams.iter();
        let torrent = streams.find(|s| s.stream_id == torrent).unwrap();
        (torrent.status, torrent.peers)
    };
    let done = (SourceStatus::Slow, Some(3));
    session(&r, &id, |s| status(s) == done).await;
    assert_eq!(opened(&r), 1);
    // By hand it is tested once more, also after it was played.
    r.ok(test.clone()).await;
    r.play(&id).await;
    r.ok(json!({"type": "stop"})).await;
    a_while().await;
    let before = opened(&r);
    r.ok(test).await;
    session(&r, &id, |s| status(s) == done && opened(&r) == before + 1).await;
}

#[tokio::test]
async fn play_uses_the_test_of_a_torrent() {
    let r = rig();
    answer(&r, true).await;
    let (_addon, id) = film(&r).await;
    session(&r, &id, |s| {
        let mut streams = s.streams.iter();
        streams.any(|s| s.kind == StreamKind::Torrent && s.first_piece_ms.is_some())
    })
    .await;
    pick_torrent(&r, &id).await;
    player(&r, |_| !loaded(&r).is_empty()).await;
    assert_eq!(opened(&r), 1);
}

fn proxy(password: Option<&str>) -> serde_json::Value {
    json!({"type": "setTorrentProxy", "host": "Proxy.example", "port": 1080, "user": "me",
        "password": password})
}

async fn state(r: &Rig) -> TorrentState {
    r.snapshot().await.torrents
}

async fn proxy_is(r: &Rig, want: TorrentProxyState) -> TorrentState {
    let wait = async {
        loop {
            let now = state(r).await;
            if now.proxy == want {
                return now;
            }
            a_while().await;
        }
    };
    let now = timeout(Duration::from_secs(5), wait).await;
    now.expect("the proxy never got there")
}

fn route(r: &Rig) -> TorrentRoute {
    r.torrents.routes.lock().unwrap().last().unwrap().clone()
}

fn set_up() -> TorrentRoute {
    TorrentRoute::Proxy(Proxy {
        host: "proxy.example".into(),
        port: 1080,
        login: Some(("me".into(), "SECRET-word".into())),
    })
}

#[tokio::test]
async fn the_password_is_sealed_and_never_shown() {
    let r = rig();
    assert_eq!(route(&r), TorrentRoute::Direct);
    r.ok(proxy(Some("SECRET-word"))).await;
    let now = proxy_is(&r, TorrentProxyState::Works).await;
    assert_eq!(now.proxy_host.as_deref(), Some("proxy.example"));
    assert_eq!((now.proxy_port, now.has_password), (Some(1080), true));
    assert_eq!(now.proxy_user.as_deref(), Some("me"));
    assert_eq!(route(&r), set_up());
    // Snapshots, replies and events are all checked for "SECRET" by the rig.
    let told = r.events().into_iter().any(
        |event| matches!(event, AppEvent::TorrentStateChanged { state } if state.has_password),
    );
    assert!(told);
    // Without a new password, the old one stays.
    r.ok(proxy(None)).await;
    assert_eq!(route(&r), set_up());
    r.ok(json!({"type": "exportLog"})).await;
    for file in walk(r.dir.path()) {
        let data = std::fs::read(&file).unwrap();
        let text = String::from_utf8_lossy(&data);
        assert!(!text.contains("SECRET-word"), "{file:?}");
        assert!(!text.contains("proxy.example"), "{file:?}");
    }
    // The next start goes through it from the beginning, without asking it.
    let r = rig_in(r.dir.clone());
    assert_eq!(*r.torrents.routes.lock().unwrap(), [set_up()]);
    assert_eq!(state(&r).await.proxy, TorrentProxyState::NotTested);
    r.ok(json!({"type": "removeTorrentProxy"})).await;
    assert_eq!(route(&r), TorrentRoute::Direct);
    let r = rig_in(r.dir.clone());
    assert_eq!(route(&r), TorrentRoute::Direct);
    let error = r.error(json!({"type": "testTorrentProxy"})).await;
    assert_eq!(error.code, ErrorCode::NotFound);
}

fn walk(folder: &std::path::Path) -> Vec<std::path::PathBuf> {
    let entries = std::fs::read_dir(folder).unwrap().flatten();
    let (folders, mut files): (Vec<_>, Vec<_>) = entries
        .map(|entry| entry.path())
        .partition(|path| path.is_dir());
    files.extend(folders.iter().flat_map(|folder| walk(folder)));
    files
}

#[tokio::test]
async fn a_proxy_that_makes_no_sense_is_not_saved() {
    let r = rig();
    for (part, wrong) in [
        ("host", json!("")),
        ("host", json!("socks5://proxy.example")),
        ("host", json!("me:SECRET@proxy.example")),
        ("port", json!(0)),
        ("password", json!(null)),
        ("password", json!("x".repeat(256))),
    ] {
        let mut command = proxy(Some("word"));
        command[part] = wrong;
        let error = r.error(command).await;
        assert_eq!(error.code, ErrorCode::InvalidValue);
        assert!(!error.message.contains("SECRET"));
    }
    assert_eq!(state(&r).await.proxy, TorrentProxyState::Off);
}

#[tokio::test]
async fn a_failing_proxy_can_be_tested_again() {
    let r = rig();
    r.torrents.proxy_fails.store(true, Ordering::Relaxed);
    r.ok(proxy(Some("word"))).await;
    proxy_is(&r, TorrentProxyState::Fails).await;
    r.torrents.proxy_fails.store(false, Ordering::Relaxed);
    r.ok(json!({"type": "testTorrentProxy"})).await;
    assert_eq!(state(&r).await.proxy, TorrentProxyState::Works);
}

#[tokio::test]
async fn a_proxy_that_cannot_be_read_blocks_torrents() {
    for damaged in ["zz", "00", "abc", "€€"] {
        let r = rig();
        let database = Database::open(&r.dir.path().join("app.db")).unwrap();
        database.set_setting("torrent_proxy", damaged).unwrap();
        let r = rig_in(r.dir.clone());
        assert_eq!(*r.torrents.routes.lock().unwrap(), [TorrentRoute::Blocked]);
        let now = state(&r).await;
        assert_eq!(
            (now.proxy, now.proxy_host),
            (TorrentProxyState::Fails, None)
        );
    }
}

#[tokio::test]
async fn changing_the_proxy_stops_a_torrent_but_not_a_direct_link() {
    let r = rig();
    answer(&r, true).await;
    let (_addon, id) = film(&r).await;
    r.play(&id).await;
    r.show().await;
    player(&r, |p| p.phase == PlayerPhase::Playing).await;
    r.ok(proxy(Some("word"))).await;
    a_while().await;
    assert_eq!(player(&r, |_| true).await.phase, PlayerPhase::Playing);

    r.ok(json!({"type": "stop"})).await;
    pick_torrent(&r, &id).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    r.show().await;
    player(&r, |p| p.phase == PlayerPhase::Playing).await;
    r.ok(json!({"type": "removeTorrentProxy"})).await;
    let failed = player(&r, |p| p.phase == PlayerPhase::Failed).await;
    assert_eq!(
        failed.failures[0].message,
        "The proxy for torrents was changed."
    );
}

#[tokio::test]
async fn deleting_all_data_removes_the_proxy() {
    let r = rig();
    r.ok(proxy(Some("SECRET-word"))).await;
    r.ok(json!({"type": "deleteAllData"})).await;
    assert_eq!(route(&r), TorrentRoute::Direct);
    assert_eq!(state(&r).await.proxy, TorrentProxyState::Off);
    let r = rig_in(r.dir.clone());
    assert_eq!(route(&r), TorrentRoute::Direct);
}
