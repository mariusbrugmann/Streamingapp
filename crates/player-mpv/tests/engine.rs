//! The playback engine with real mpv against a server that misbehaves.

#[path = "common/site.rs"]
mod site;

use std::{collections::HashMap, time::Instant};

use media_core::{playback::PlaybackPhase as Phase, ranking::Quality};
use site::*;

fn small_clip() -> Route {
    Route::Clip(clip(3, 180, 200))
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_through_fallback() {
    let routes = HashMap::from([
        ("/dead", Route::Dead),
        ("/page", Route::Page),
        ("/good", small_clip()),
    ]);
    let site = Site::start(routes, Link::default());
    let sources = [
        ("1080p", site.url("/dead")),
        ("720p", site.url("/page")),
        ("480p", site.url("/good")),
    ];
    let setup = Setup::new();
    let title = title(&sources, Quality::Auto, false).await;
    setup.engine.play_best(title, 0.0);
    let now = setup
        .until("picture", 10, |s| s.phase == Phase::Playing)
        .await;
    assert_eq!((now.attempt, now.failures.len()), (3, 2));
    assert_eq!(now.timing.unwrap().attempts, 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn hanging_source_is_replaced() {
    let routes = HashMap::from([("/hang", Route::Hang), ("/good", small_clip())]);
    let site = Site::start(routes, Link::default());
    let sources = [("1080p", site.url("/hang")), ("720p", site.url("/good"))];
    let setup = Setup::new();
    let title = title(&sources, Quality::Auto, false).await;
    let began = Instant::now();
    setup.engine.play_best(title, 0.0);
    setup
        .until("picture", 10, |s| s.phase == Phase::Playing)
        .await;
    let took = began.elapsed().as_secs_f64();
    assert!((6.0..8.0).contains(&took), "{took}");
}

#[tokio::test(flavor = "multi_thread")]
async fn cut_connection_resumes() {
    let clip = clip(60, 180, 400);
    // About three seconds of video arrive before the connection drops.
    let after = clip.len() / 20;
    let routes = HashMap::from([("/cut", Route::Cut { clip, after })]);
    let site = Site::start(routes, Link::default());
    let setup = Setup::new();
    let title = title(&[("720p", site.url("/cut"))], Quality::Auto, false).await;
    setup.engine.play_best(title, 0.0);
    // Three seconds of video, then about four in which mpv tries to continue by itself.
    let lost = setup
        .until("loss", 9, |s| s.phase == Phase::Reconnecting)
        .await;
    assert!((1500..5000).contains(&lost.position_ms), "{lost:?}");
    let back = setup
        .until("picture", 10, |s| {
            s.phase == Phase::Playing && s.position_ms > lost.position_ms
        })
        .await;
    assert!(back.position_ms - lost.position_ms < 2000, "{back:?}");
    assert!(back.failures.is_empty());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_shorter_cut_is_passed_over() {
    let routes = HashMap::from([
        ("/short", Route::Clip(clip(20, 180, 200))),
        ("/long", Route::Clip(clip(60, 180, 200))),
    ]);
    let site = Site::start(routes, Link::default());
    let sources = [("1080p", site.url("/short")), ("720p", site.url("/long"))];
    let setup = Setup::new();
    let title = title(&sources, Quality::Auto, false).await;
    setup.engine.play_best(title, 40.0);
    let playing = setup
        .until("picture", 10, |s| s.phase == Phase::Playing)
        .await;
    assert_eq!(playing.failures.len(), 1, "{playing:?}");
    assert!(
        (40_000..43_000).contains(&playing.position_ms),
        "{playing:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn switches_quality() {
    let routes = HashMap::from([
        ("/small", Route::Clip(clip(20, 180, 200))),
        ("/large", Route::Clip(clip(20, 360, 400))),
    ]);
    let site = Site::start(routes, Link::default());
    let sources = [("720p", site.url("/small")), ("1080p", site.url("/large"))];
    let setup = Setup::new();
    let title = title(&sources, Quality::Fixed(720), true).await;
    setup.engine.play_best(title, 5.0);
    let before = setup
        .until("position", 10, |s| {
            s.phase == Phase::Playing && s.position_ms > 5500
        })
        .await;
    setup.engine.set_quality(Quality::Fixed(1080));
    let after = setup
        .until("new source", 10, |s| {
            s.phase == Phase::Playing
                && s.stream_id != before.stream_id
                && s.position_ms > before.position_ms
        })
        .await;
    assert!(
        after.position_ms - before.position_ms < 2000,
        "{before:?} {after:?}"
    );
    assert_eq!(after.notice, None);
}
