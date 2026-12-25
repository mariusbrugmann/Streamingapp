//! Subtitles from the video, the source, addons and the user.

mod common;

use std::{path::PathBuf, time::Duration};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use common::{Addon, Rig, manifest, play::*, rig, rig_in};
use media_app::api::{ErrorCode, PlayerPhase, PlayerSnapshot, Track, TrackState};
use media_core::player::{self, PlayerEvent, TrackKind};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

const LINES: &str = "1\n00:00:00,000 --> 00:01:00,000\nHello\n";

/// An addon that only has subtitles: a language and a file name for each.
async fn subtitle_addon(r: &Rig, name: &str, offers: &[(&str, &str)]) -> Addon {
    let addon = Addon::start(manifest(name, json!({"resources": ["subtitles"]}))).await;
    addon
        .reply("/subtitles/movie/m.json", offered(&addon, offers))
        .await;
    for (_, file) in offers {
        let found = ResponseTemplate::new(200).set_body_string(LINES);
        addon.answer(&format!("/files/{file}"), found).await;
    }
    r.install(&addon.address()).await;
    addon
}

fn offered(addon: &Addon, offers: &[(&str, &str)]) -> Value {
    let base = addon.address().replace("manifest.json", "files/");
    let list = offers.iter().map(|(lang, file)| {
        json!({"id": file, "lang": lang, "url": format!("{base}{file}"),
            "label": format!("From {file}")})
    });
    json!({"subtitles": list.collect::<Vec<_>>()})
}

/// Plays the film, whose file holds subtitles in these languages.
async fn start(r: &Rig, inside: &[&str]) {
    start_title(r, "movie", "m", inside).await;
}

async fn start_title(r: &Rig, kind: &str, id: &str, inside: &[&str]) -> String {
    let opened = open(r, kind, id, None).await;
    complete(r, &opened.session_id).await;
    r.play(&opened.session_id).await;
    report(r, inside, None);
    r.show().await;
    opened.session_id
}

/// The player's own list. `selected` is a number in it.
fn report(r: &Rig, inside: &[&str], selected: Option<i64>) {
    let mut tracks = vec![
        track(TrackKind::Audio, 1, "eng"),
        track(TrackKind::Audio, 2, "ger"),
    ];
    tracks.extend(
        (1..)
            .zip(inside)
            .map(|(id, l)| track(TrackKind::Subtitle, id, l)),
    );
    for file in r.player.subtitles.lock().unwrap().iter() {
        let id = i64::try_from(tracks.len()).unwrap() - 1;
        let mut added = track(TrackKind::Subtitle, id, "");
        added.file = Some(file.path.clone());
        tracks.push(added);
    }
    for track in &mut tracks {
        track.selected = track.kind == TrackKind::Subtitle && Some(track.id) == selected;
    }
    r.say(PlayerEvent::Tracks {
        load_id: loaded(r).len() as u64,
        tracks,
    });
}

fn track(kind: TrackKind, id: i64, language: &str) -> player::Track {
    player::Track {
        id,
        kind,
        label: format!("{language} {id}"),
        language: (!language.is_empty()).then(|| language.to_owned()),
        selected: false,
        file: None,
    }
}

async fn subtitles(r: &Rig, wanted: impl Fn(&[Track]) -> bool) -> Vec<Track> {
    player(r, |p| wanted(&p.subtitle_tracks))
        .await
        .subtitle_tracks
}

async fn pick(r: &Rig, track: &Track) {
    r.ok(json!({"type": "selectSubtitle", "trackId": track.id}))
        .await;
}

/// What the player was told about subtitles.
fn told(r: &Rig) -> Vec<String> {
    let calls = r.player.calls.lock().unwrap();
    let about = |call: &&String| call.starts_with("add") || call.starts_with("Subtitle");
    calls.iter().filter(about).cloned().collect()
}

async fn told_soon(r: &Rig, wanted: &[&str]) {
    for _ in 0..300 {
        if told(r) == wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(told(r), wanted);
}

async fn requests(addon: &Addon, about: &str) -> Vec<String> {
    let mut asked = addon.asked().await;
    asked.retain(|at| at.starts_with(about));
    asked
}

fn files(r: &Rig) -> Vec<PathBuf> {
    let folder = std::fs::read_dir(r.dir.path().join("cache/subtitles"));
    let entries = folder.into_iter().flatten().flatten();
    entries.map(|entry| entry.path()).collect()
}

#[tokio::test]
async fn subtitles_come_after_the_picture() {
    let r = rig();
    let addon = library(&r).await;
    let hints = json!({"videoHash": "abc", "videoSize": 123, "filename": "film.mkv"});
    let source = json!({"name": "1080p", "url": "https://cdn.example/SECRET/a",
        "behaviorHints": hints,
        "subtitles": [{"id": "own", "lang": "nld", "url": "https://cdn.example/SECRET/o.srt"}]});
    addon
        .reply("/stream/movie/m.json", json!({"streams": [source]}))
        .await;
    let other = subtitle_addon(&r, "Lines", &[]).await;
    let at = "/subtitles/movie/m/videoHash=abc&videoSize=123&filename=film.mkv.json";
    other.reply(at, offered(&other, &[("en", "a.srt")])).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    report(&r, &["fre"], None);
    a_while().await;
    assert!(requests(&other, "/subtitles").await.is_empty());
    r.show().await;
    let all = subtitles(&r, |t| t.len() == 3).await;
    assert_eq!(requests(&other, "/subtitles").await, [at]);
    let about: Vec<_> = all
        .iter()
        .map(|t| (t.source.as_str(), t.language.as_deref()))
        .collect();
    assert_eq!(
        about,
        [
            ("file", Some("fre")),
            ("Library", Some("nld")),
            ("Lines", Some("eng"))
        ]
    );
    assert_eq!(all[2].label, "From a.srt");
    assert!(
        all.iter()
            .all(|t| t.state == TrackState::Ready && !t.selected)
    );
}

#[tokio::test]
async fn unknown_values_are_left_out() {
    let r = rig();
    let _addon = library(&r).await;
    let other = subtitle_addon(&r, "Lines", &[("en", "a.srt")]).await;
    start(&r, &[]).await;
    subtitles(&r, |t| t.len() == 1).await;
    assert_eq!(
        requests(&other, "/subtitles").await,
        ["/subtitles/movie/m.json"]
    );
}

#[tokio::test]
async fn one_slow_addon_does_not_hide_others() {
    let r = rig();
    let _addon = library(&r).await;
    let slow = subtitle_addon(&r, "Slow", &[]).await;
    let _fast = subtitle_addon(&r, "Fast", &[("en", "a.srt")]).await;
    let late = ResponseTemplate::new(200)
        .set_body_json(offered(&slow, &[("nl", "b.srt")]))
        .set_delay(Duration::from_millis(400));
    slow.answer("/subtitles/movie/m.json", late).await;
    start(&r, &[]).await;
    subtitles(&r, |t| t.len() == 1 && t[0].source == "Fast").await;
    skip(5).await;
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(r.snapshot().await.player.subtitle_tracks.len(), 1);
}

#[tokio::test]
async fn picking_shows_loading_then_selected() {
    let r = rig();
    let _addon = library(&r).await;
    let other = subtitle_addon(&r, "Lines", &[("en", "a.srt")]).await;
    let slowly = ResponseTemplate::new(200)
        .set_body_string(LINES)
        .set_delay(Duration::from_millis(100));
    other.answer("/files/a.srt", slowly).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 1).await;
    a_while().await;
    assert!(
        requests(&other, "/files").await.is_empty(),
        "nobody asked for it"
    );
    pick(&r, &all[0]).await;
    subtitles(&r, |t| t[0].state == TrackState::Loading && !t[0].selected).await;
    told_soon(&r, &["add From a.srt"]).await;
    let added = r.player.subtitles.lock().unwrap()[0].clone();
    assert_eq!(std::fs::read_to_string(&added.path).unwrap(), LINES);
    assert_eq!(added.language.as_deref(), Some("eng"));
    report(&r, &[], Some(1));
    let now = subtitles(&r, |t| t[0].selected).await;
    assert_eq!((now.len(), now[0].state), (1, TrackState::Ready));
    assert_eq!(now[0].id, all[0].id);
    // It is here now, so picking it again needs no second request.
    r.ok(json!({"type": "selectSubtitle", "trackId": null}))
        .await;
    pick(&r, &all[0]).await;
    told_soon(&r, &["add From a.srt", "Subtitle None", "Subtitle Some(1)"]).await;
    assert_eq!(requests(&other, "/files").await.len(), 1);
}

#[tokio::test]
async fn a_failed_download_is_shown() {
    let r = rig();
    let _addon = library(&r).await;
    let names = ["gone", "large", "page", "slow", "good"];
    let other = subtitle_addon(&r, "Lines", &names.map(|name| ("en", name))).await;
    let large = ResponseTemplate::new(200).set_body_string(LINES.repeat(150_000));
    let page = ResponseTemplate::new(200).set_body_string("<html>Log in</html>");
    let slow = ResponseTemplate::new(200)
        .set_body_string(LINES)
        .set_delay(Duration::from_millis(400));
    other
        .answer("/files/gone", ResponseTemplate::new(404))
        .await;
    other.answer("/files/large", large).await;
    other.answer("/files/page", page).await;
    other.answer("/files/slow", slow).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 5).await;
    for n in 0..3 {
        pick(&r, &all[n]).await;
        subtitles(&r, |t| t[n].state == TrackState::Failed).await;
    }
    pick(&r, &all[3]).await;
    a_while().await;
    skip(10).await;
    subtitles(&r, |t| t[3].state == TrackState::Failed).await;
    assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Playing);
    assert!(told(&r).is_empty() && files(&r).is_empty());
    // It may work the next time.
    let found = ResponseTemplate::new(200).set_body_string(LINES);
    other.answer("/files/gone", found).await;
    pick(&r, &all[0]).await;
    told_soon(&r, &["add From gone"]).await;
}

#[tokio::test]
async fn a_failed_pick_is_not_replaced() {
    let r = rig();
    let _addon = library(&r).await;
    let other = subtitle_addon(&r, "Lines", &[("en", "bad"), ("en", "good")]).await;
    other.answer("/files/bad", ResponseTemplate::new(404)).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 2).await;
    pick(&r, &all[0]).await;
    subtitles(&r, |t| t[0].state == TrackState::Failed).await;
    a_while().await;
    assert_eq!(requests(&other, "/files").await, ["/files/bad"]);
}

#[tokio::test]
async fn hostile_content_never_reaches_the_player() {
    let r = rig();
    let _addon = library(&r).await;
    let other = subtitle_addon(&r, "Lines", &[("en", "a.srt")]).await;
    let hostile = format!("# mpv EDL v0\nhttp://127.0.0.1:1/x\n{LINES}");
    let hostile = ResponseTemplate::new(200).set_body_string(hostile);
    other.answer("/files/a.srt", hostile).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 1).await;
    pick(&r, &all[0]).await;
    subtitles(&r, |t| t[0].state == TrackState::Failed).await;
    assert!(told(&r).is_empty() && files(&r).is_empty());
}

#[tokio::test]
async fn only_the_last_pick_counts() {
    let r = rig();
    let _addon = library(&r).await;
    let offers = [("en", "slow.srt"), ("nl", "fast.srt")];
    let other = subtitle_addon(&r, "Lines", &offers).await;
    let slow = ResponseTemplate::new(200)
        .set_body_string(LINES)
        .set_delay(Duration::from_millis(100));
    other.answer("/files/slow.srt", slow).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 2).await;
    pick(&r, &all[0]).await;
    pick(&r, &all[1]).await;
    subtitles(&r, |t| t.iter().all(|t| t.state == TrackState::Ready)).await;
    a_while().await;
    assert_eq!(told(&r), ["add From fast.srt"]);
}

/// Starts the app again with the same data.
fn restart(r: Rig) -> Rig {
    let dir = r.dir.clone();
    drop(r);
    rig_in(dir)
}

async fn wish(r: &Rig, subtitles: &[&str]) {
    r.set(json!({"languages": {"subtitles": subtitles}}))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_wanted_language_is_fetched_by_itself() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["ger"]).await;
    let offers = [("en", "a.srt"), ("deu", "bad.srt"), ("de", "b.srt")];
    let other = subtitle_addon(&r, "Lines", &offers).await;
    other
        .answer("/files/bad.srt", ResponseTemplate::new(500))
        .await;
    start(&r, &["eng"]).await;
    told_soon(&r, &["add From b.srt"]).await;
    assert_eq!(
        requests(&other, "/files").await,
        ["/files/bad.srt", "/files/b.srt"]
    );
}

#[tokio::test]
async fn an_earlier_language_from_an_addon_replaces_a_later_one_in_the_video() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["dan", "eng", "ger"]).await;
    let other = subtitle_addon(&r, "Lines", &[("en", "a.srt"), ("da", "b.srt")]).await;
    start(&r, &["ger", "eng"]).await;
    told_soon(&r, &["Subtitle Some(2)", "add From b.srt"]).await;
    a_while().await;
    assert_eq!(requests(&other, "/files").await, ["/files/b.srt"]);
}

#[tokio::test]
async fn a_failed_language_leaves_the_next_one() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["dan", "eng"]).await;
    let other = subtitle_addon(&r, "Lines", &[("da", "bad.srt"), ("en", "a.srt")]).await;
    other
        .answer("/files/bad.srt", ResponseTemplate::new(500))
        .await;
    start(&r, &[]).await;
    told_soon(&r, &["add From a.srt"]).await;
}

#[tokio::test]
async fn a_track_in_the_video_wins() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["ger"]).await;
    let other = subtitle_addon(&r, "Lines", &[("de", "a.srt")]).await;
    start(&r, &["eng", "ger"]).await;
    subtitles(&r, |t| t.len() == 3).await;
    a_while().await;
    assert!(requests(&other, "/files").await.is_empty());
    assert_eq!(told(&r), ["Subtitle Some(2)"]);
}

#[tokio::test]
async fn nothing_is_fetched_when_subtitles_are_off() {
    let r = rig();
    let _addon = library(&r).await;
    r.set(json!({"languages": {"showSubtitles": false, "subtitles": ["eng"]}}))
        .await
        .unwrap();
    let other = subtitle_addon(&r, "Lines", &[("en", "a.srt")]).await;
    start(&r, &["eng"]).await;
    subtitles(&r, |t| t.len() == 2).await;
    a_while().await;
    assert_eq!(told(&r), ["Subtitle None"]);
    assert!(requests(&other, "/files").await.is_empty());
}

#[tokio::test]
async fn a_choice_in_the_player_is_not_saved() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["ger"]).await;
    let before = r.snapshot().await.settings;
    start(&r, &["eng", "ger"]).await;
    let now = player(&r, |p| p.audio_tracks.len() == 2).await;
    pick(&r, &now.subtitle_tracks[0]).await;
    r.ok(json!({"type": "selectAudio", "trackId": now.audio_tracks[1].id}))
        .await;
    told_soon(&r, &["Subtitle Some(2)", "Subtitle Some(1)"]).await;
    assert_eq!(r.snapshot().await.settings, before);
    // Another start of the film goes by the settings again.
    stop(&r).await;
    start(&r, &["eng", "ger"]).await;
    told_soon(
        &r,
        &["Subtitle Some(2)", "Subtitle Some(1)", "Subtitle Some(2)"],
    )
    .await;
}

#[tokio::test]
async fn a_choice_counts_for_later_episodes() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["eng"]).await;
    let other = subtitle_addon(&r, "Lines", &[]).await;
    for (video, file) in [("s1", "one.srt"), ("s2", "two.srt")] {
        let list = offered(&other, &[("en", "a.srt"), ("de", file)]);
        other
            .reply(&format!("/subtitles/series/{video}.json"), list)
            .await;
    }
    for file in ["a.srt", "one.srt", "two.srt"] {
        let found = ResponseTemplate::new(200).set_body_string(LINES);
        other.answer(&format!("/files/{file}"), found).await;
    }
    start_title(&r, "series", "s", &[]).await;
    told_soon(&r, &["add From a.srt"]).await;
    let all = subtitles(&r, |t| t.len() == 2).await;
    pick(&r, &all[1]).await;
    told_soon(&r, &["add From a.srt", "add From one.srt"]).await;
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |p| {
        p.phase == PlayerPhase::Opening && p.title.as_ref().is_some_and(|t| t.video_id == "s2")
    })
    .await;
    r.show().await;
    told_soon(
        &r,
        &["add From a.srt", "add From one.srt", "add From two.srt"],
    )
    .await;
}

#[tokio::test]
async fn what_was_fetched_unasked_is_no_choice() {
    let r = rig();
    let _addon = library(&r).await;
    wish(&r, &["dan", "eng"]).await;
    let other = subtitle_addon(&r, "Lines", &[]).await;
    for (video, offers) in [
        ("s1", &[("en", "a.srt")][..]),
        ("s2", &[("en", "a.srt"), ("da", "b.srt")]),
    ] {
        let at = format!("/subtitles/series/{video}.json");
        other.reply(&at, offered(&other, offers)).await;
    }
    for file in ["a.srt", "b.srt"] {
        let found = ResponseTemplate::new(200).set_body_string(LINES);
        other.answer(&format!("/files/{file}"), found).await;
    }
    start_title(&r, "series", "s", &[]).await;
    told_soon(&r, &["add From a.srt"]).await;
    r.ok(json!({"type": "playNext"})).await;
    player(&r, |p| p.phase == PlayerPhase::Opening).await;
    r.show().await;
    told_soon(&r, &["add From a.srt", "add From b.srt"]).await;
}

#[tokio::test]
async fn size_is_remembered_and_delay_is_not() {
    let r = rig();
    r.ok(json!({"type": "setSubtitleSize", "percent": 150}))
        .await;
    r.ok(json!({"type": "setSubtitleDelay", "delayMs": -1500}))
        .await;
    let set = |p: &PlayerSnapshot| (p.subtitle_size, p.subtitle_delay_ms) == (150, -1500);
    player(&r, set).await;
    let r = restart(r);
    let now = player(&r, |p| p.subtitle_size == 150).await;
    assert_eq!(now.subtitle_delay_ms, 0);
    assert!(
        r.player
            .calls
            .lock()
            .unwrap()
            .contains(&"scale 1.5".to_owned())
    );
}

#[tokio::test]
async fn own_file_is_added() {
    let r = rig();
    let _addon = library(&r).await;
    let own = |name: &str, content: &[u8]| {
        json!({"type": "addSubtitleFile", "name": name,
            "content": BASE64_STANDARD.encode(content)})
    };
    let early = r.error(own("a.srt", LINES.as_bytes())).await;
    assert_eq!(early.code, ErrorCode::NotFound);
    start(&r, &[]).await;
    let video = r.error(own("Film.srt", b"\x1a\x45\xdf\xa3 video")).await;
    assert_eq!(video.code, ErrorCode::InvalidValue);
    let large = r
        .error(own("Film.srt", LINES.repeat(150_000).as_bytes()))
        .await;
    assert_eq!(large.code, ErrorCode::InvalidValue);
    let broken = json!({"type": "addSubtitleFile", "name": "a.srt", "content": "%"});
    assert_eq!(r.error(broken).await.code, ErrorCode::InvalidValue);
    assert!(told(&r).is_empty() && files(&r).is_empty());
    r.ok(own("Film\u{202e}.nl.srt", LINES.as_bytes())).await;
    told_soon(&r, &["add Film.nl.srt"]).await;
    report(&r, &[], Some(1));
    let mine = subtitles(&r, |t| t.len() == 1 && t[0].selected).await;
    assert_eq!(
        (mine[0].source.as_str(), mine[0].language.as_deref()),
        ("yours", Some("nld"))
    );
}

#[tokio::test]
async fn new_source_asks_again_when_it_differs() {
    let r = rig();
    let addon = library(&r).await;
    let named = |name: &str, file: &str| {
        json!({"name": name, "url": format!("https://cdn.example/SECRET/{name}"),
            "behaviorHints": {"filename": file}})
    };
    let list = json!({"streams": [named("1080p", "one"), named("720p", "two")]});
    addon.reply("/stream/movie/m.json", list).await;
    let other = subtitle_addon(&r, "Lines", &[("en", "a.srt"), ("nl", "b.srt")]).await;
    let first = offered(&other, &[("en", "a.srt"), ("nl", "b.srt")]);
    other
        .reply("/subtitles/movie/m/filename=one.json", first)
        .await;
    let second = offered(&other, &[("en", "c.srt"), ("en", "a.srt")]);
    other
        .reply("/subtitles/movie/m/filename=two.json", second)
        .await;
    let id = start_title(&r, "movie", "m", &[]).await;
    let all = subtitles(&r, |t| t.len() == 2).await;
    pick(&r, &all[0]).await;
    told_soon(&r, &["add From a.srt"]).await;
    let list = complete(&r, &id).await.streams;
    let next = list
        .iter()
        .find(|s| s.name.as_deref() == Some("720p"))
        .unwrap();
    r.ok(json!({"type": "playStream", "sessionId": id, "streamId": next.stream_id}))
        .await;
    player(&r, |p| p.stream_id.as_ref() == Some(&next.stream_id)).await;
    r.show().await;
    let now = subtitles(&r, |t| t.iter().any(|t| t.label == "From c.srt")).await;
    let labels: Vec<_> = now.iter().map(|t| t.label.as_str()).collect();
    // The chosen one is still there, once; the other belonged to the old source.
    assert_eq!(labels, ["From a.srt", "From c.srt"]);
    told_soon(&r, &["add From a.srt", "add From a.srt"]).await;
    assert_eq!(requests(&other, "/subtitles").await.len(), 2);
}

#[tokio::test]
async fn at_most_300_offers_and_no_repeats() {
    let r = rig();
    let _addon = library(&r).await;
    let other = subtitle_addon(&r, "Lines", &[]).await;
    let names: Vec<String> = (0..400).map(|n| format!("{}.srt", n / 2)).collect();
    let mut offers: Vec<_> = names.iter().map(|name| ("en", name.as_str())).collect();
    other
        .reply("/subtitles/movie/m.json", offered(&other, &offers))
        .await;
    start(&r, &[]).await;
    subtitles(&r, |t| t.len() == 200).await;
    stop(&r).await;
    let more: Vec<String> = (0..400).map(|n| format!("x{n}.srt")).collect();
    offers = more.iter().map(|name| ("en", name.as_str())).collect();
    other
        .reply("/subtitles/movie/m.json", offered(&other, &offers))
        .await;
    start(&r, &[]).await;
    subtitles(&r, |t| t.len() == 300).await;
}

async fn stop(r: &Rig) {
    r.ok(json!({"type": "stop"})).await;
    player(r, |p| p.phase == PlayerPhase::Idle).await;
}

#[tokio::test]
async fn files_are_removed() {
    let r = rig();
    let _addon = library(&r).await;
    let _other = subtitle_addon(&r, "Lines", &[("en", "a.srt")]).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 1).await;
    pick(&r, &all[0]).await;
    told_soon(&r, &["add From a.srt"]).await;
    assert_eq!(files(&r).len(), 1);
    stop(&r).await;
    assert!(files(&r).is_empty());
    assert!(r.snapshot().await.player.subtitle_tracks.is_empty());
    std::fs::write(r.dir.path().join("cache/subtitles/left.srt"), LINES).unwrap();
    let r = restart(r);
    assert!(files(&r).is_empty());
}

#[tokio::test]
async fn no_address_leaks() {
    let r = rig();
    let _addon = library(&r).await;
    let base = "http://127.0.0.1:1/SECRET.srt";
    let other = subtitle_addon(&r, "Lines", &[("en", "private.srt")]).await;
    let mut list = offered(&other, &[("en", "private.srt")]);
    // Without a label, nothing else may be used that could hold a key.
    list["subtitles"][0]["label"] = json!(null);
    list["subtitles"][0]["id"] = json!(base);
    other.reply("/subtitles/movie/m.json", list).await;
    start(&r, &[]).await;
    let all = subtitles(&r, |t| t.len() == 1).await;
    assert_eq!(all[0].label, "");
    pick(&r, &all[0]).await;
    told_soon(&r, &["add eng"]).await;
    let names = format!("{:?}", files(&r));
    assert!(
        !names.contains("SECRET") && !names.contains("private"),
        "{names}"
    );
    let data = std::fs::read(r.dir.path().join("app.db")).unwrap();
    assert!(!String::from_utf8_lossy(&data).contains("SECRET"));
}

#[tokio::test]
async fn news_about_subtitles_is_newer() {
    let r = rig();
    let _addon = library(&r).await;
    let _other = subtitle_addon(&r, "Lines", &[("en", "a.srt")]).await;
    start(&r, &[]).await;
    subtitles(&r, |t| t.len() == 1).await;
    let revisions: Vec<u64> = r
        .events()
        .iter()
        .filter_map(|event| match event {
            media_app::api::AppEvent::PlayerChanged { player } => Some(player.revision),
            _ => None,
        })
        .collect();
    assert!(revisions.is_sorted_by(|a, b| a < b), "{revisions:?}");
    assert!(r.snapshot().await.player.revision > *revisions.last().unwrap());
}
