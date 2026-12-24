//! Source filters: saved, applied at once, and never in the way of what plays.

mod common;

use common::{Rig, play::*, rig, rig_in};
use media_app::api::{AppEvent, ErrorCode, Filters, PlayerPhase, StreamPhase};
use serde_json::{Value, json};

async fn filter(r: &Rig, filters: Value) {
    r.ok(json!({"type": "setFilters", "filters": filters}))
        .await;
}

async fn filters(r: &Rig) -> Filters {
    r.snapshot().await.filters
}

#[tokio::test]
async fn filters_survive_a_restart() {
    let r = rig();
    assert_eq!(filters(&r).await, Filters::default());
    let all = json!({"minResolution": 720, "maxResolution": 2160, "maxSizeBytes": 9_000_000_000_u64,
        "minMbps": 1.5, "maxMbps": 40.0, "languages": ["de", "eng"], "hdr": "never",
        "blockedCodecs": ["AV1"], "blockedReleases": ["cam", "telesync"],
        "blockedWords": ["dubbed"]});
    filter(&r, all.clone()).await;
    let now = filters(&r).await;
    let mut want = all;
    want["languages"] = json!(["deu", "eng"]);
    assert_eq!(serde_json::to_value(&now).unwrap(), want);
    let told = r.events().into_iter().find_map(|event| match event {
        AppEvent::FiltersChanged { filters } => Some(filters),
        _ => None,
    });
    assert_eq!(told.as_ref(), Some(&now));
    let dir = r.dir.clone();
    drop(r);
    assert_eq!(filters(&rig_in(dir)).await, now);
}

#[tokio::test]
async fn open_titles_change_at_once() {
    let r = rig();
    let addon = library(&r).await;
    addon
        .reply("/stream/movie/m.json", sources(&["1080p CAM", "720p"]))
        .await;
    let id = open(&r, "movie", "m", None).await.session_id;
    assert_eq!(complete(&r, &id).await.hidden_count, 0);
    filter(&r, json!({"blockedReleases": ["cam"]})).await;
    let now = session(&r, &id, |s| s.hidden_count == 1).await;
    let hidden = now.streams.iter().find_map(|s| s.hidden_by.clone());
    assert_eq!(hidden.as_deref(), Some("CAM"));
    // Titles opened later have them from the start.
    let id = open(&r, "movie", "m", None).await.session_id;
    session(&r, &id, |s| {
        s.phase == StreamPhase::Complete && s.hidden_count == 1
    })
    .await;
}

#[tokio::test]
async fn what_plays_goes_on() {
    let r = rig();
    let addon = library(&r).await;
    let list = sources(&["1080p", "720p dub", "720p plain"]);
    addon.reply("/stream/movie/m.json", list).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    filter(&r, json!({"blockedWords": ["1080p", "dub"]})).await;
    session(&r, &id, |s| s.hidden_count == 2).await;
    a_while().await;
    assert_eq!(loaded(&r), ["1080p"]);
    assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Playing);
}

#[tokio::test]
async fn a_later_quality_change_keeps_the_filters() {
    let r = rig();
    let addon = library(&r).await;
    let list = sources(&["1080p", "720p dub", "720p plain"]);
    addon.reply("/stream/movie/m.json", list).await;
    let id = open(&r, "movie", "m", None).await.session_id;
    complete(&r, &id).await;
    r.play(&id).await;
    r.show().await;
    filter(&r, json!({"blockedWords": ["1080p", "dub"]})).await;
    session(&r, &id, |s| s.hidden_count == 2).await;
    r.take_events();
    r.ok(json!({"type": "setQuality", "quality": 720})).await;
    player(&r, |_| loaded(&r).len() == 2).await;
    assert_eq!(loaded(&r)[1], "720p%20plain");
    session(&r, &id, |s| s.hidden_count == 2).await;
    // Nor does starting the title again.
    r.ok(json!({"type": "stop"})).await;
    filter(&r, json!({"blockedWords": ["dub"]})).await;
    r.ok(json!({"type": "playBest", "sessionId": id, "quality": 720}))
        .await;
    player(&r, |_| loaded(&r).len() == 3).await;
    assert_eq!(loaded(&r)[2], "720p%20plain");
}

#[tokio::test]
async fn impossible_limits_are_refused() {
    let r = rig();
    for wrong in [
        json!({"minResolution": 1080, "maxResolution": 720}),
        json!({"minMbps": 10.0, "maxMbps": 5.0}),
        json!({"minMbps": -1.0}),
        json!({"maxSizeBytes": 0}),
    ] {
        let error = r
            .error(json!({"type": "setFilters", "filters": wrong}))
            .await;
        assert_eq!(error.code, ErrorCode::InvalidValue);
    }
    assert_eq!(filters(&r).await, Filters::default());
    assert!(r.events().is_empty());
}

#[tokio::test]
async fn words_are_tidied() {
    let r = rig();
    let mut words = vec![
        " Dubbed ".to_owned(),
        String::new(),
        "dubbed".into(),
        "x".repeat(80),
    ];
    words.extend((0..200).map(|n| format!("word {n}")));
    filter(
        &r,
        json!({"blockedWords": words, "languages": ["en", "English", "Klingon"]}),
    )
    .await;
    let now = filters(&r).await;
    assert_eq!(now.blocked_words.len(), 100);
    assert_eq!(
        now.blocked_words[..2],
        ["Dubbed".to_owned(), "x".repeat(50)]
    );
    assert_eq!(now.languages, ["eng"]);
}
