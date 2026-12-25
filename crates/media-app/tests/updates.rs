//! New versions of the app: when it asks, what it says, and what happens before installing.

mod common;

use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use common::{FakeUpdates, Rig, play::*, rig, rig_in, rig_with};
use media_app::{
    NewVersion, UpdateError,
    api::{AppEvent, ErrorCode, PlayerPhase, UpdateState},
};
use media_core::database::Database;
use serde_json::json;
use tempfile::TempDir;
use tokio::time::timeout;

const HOUR: i64 = 60 * 60;

fn newer() -> Arc<FakeUpdates> {
    let updates = FakeUpdates::default();
    *updates.newer.lock().unwrap() = Some(NewVersion {
        version: "0.2.0".into(),
        notes: "Faster.".into(),
    });
    Arc::new(updates)
}

fn available() -> UpdateState {
    UpdateState::Available {
        version: "0.2.0".into(),
        notes: "Faster.".into(),
    }
}

fn dir() -> Arc<TempDir> {
    Arc::new(TempDir::new().unwrap())
}

fn asked(r: &Rig) -> usize {
    r.updates.asked.load(Ordering::SeqCst)
}

async fn state(r: &Rig) -> UpdateState {
    r.snapshot().await.update
}

async fn becomes(r: &Rig, done: impl Fn(&UpdateState) -> bool) -> UpdateState {
    for _ in 0..300 {
        let now = state(r).await;
        if done(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{:?}", state(r).await);
}

/// As if it had last asked this long ago.
fn last_asked(dir: &TempDir, hours: i64) {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
    let then = now.as_secs().cast_signed() - hours * HOUR;
    let database = Database::open(&dir.path().join("app.db")).unwrap();
    assert!(database.setting("update_checked").unwrap().is_some());
    database
        .set_setting("update_checked", &then.to_string())
        .unwrap();
}

#[tokio::test]
async fn looks_once_a_day() {
    let dir = dir();
    let r = rig_in(dir.clone());
    a_while().await;
    assert_eq!(asked(&r), 1);
    drop(r);
    // The last is a clock that was set back by a year.
    for (hours, times) in [(23, 0), (25, 1), (-365 * 24, 1)] {
        last_asked(&dir, hours);
        let r = rig_in(dir.clone());
        a_while().await;
        assert_eq!(asked(&r), times, "{hours}");
    }
    let r = rig_in(dir);
    a_while().await;
    assert_eq!(asked(&r), 0, "the clock counts from here again");
}

#[tokio::test]
async fn asks_again_at_the_next_start_until_it_has_the_newest() {
    let dir = dir();
    let r = rig_with(dir.clone(), newer());
    becomes(&r, |s| *s == available()).await;
    r.ok(json!({"type": "dismissUpdate"})).await;
    drop(r);
    let r = rig_with(dir.clone(), newer());
    becomes(&r, |s| *s == available()).await;
    drop(r);
    let updates = Arc::new(FakeUpdates::default());
    *updates.fault.lock().unwrap() = Some(UpdateError::Unreachable);
    let r = rig_with(dir.clone(), updates);
    a_while().await;
    assert_eq!(asked(&r), 1);
    drop(r);
    let r = rig_with(dir, newer());
    becomes(&r, |s| *s == available()).await;
}

#[tokio::test]
async fn turned_off_never_asks() {
    let dir = dir();
    let r = rig_in(dir.clone());
    a_while().await;
    r.set(json!({"lookForUpdates": false})).await.unwrap();
    drop(r);
    last_asked(&dir, 100);
    let r = rig_with(dir, newer());
    a_while().await;
    assert_eq!((asked(&r), state(&r).await), (0, UpdateState::None));
    r.ok(json!({"type": "checkForUpdate"})).await;
    assert_eq!((asked(&r), state(&r).await), (1, available()));
    r.ok(json!({"type": "dismissUpdate"})).await;
    assert_eq!(state(&r).await, UpdateState::None);
}

#[tokio::test]
async fn a_failed_check_is_silent_at_start_and_said_when_asked() {
    let updates = Arc::new(FakeUpdates::default());
    *updates.fault.lock().unwrap() = Some(UpdateError::Unreachable);
    let r = rig_with(dir(), updates);
    a_while().await;
    assert_eq!((asked(&r), state(&r).await), (1, UpdateState::None));
    let error = r.error(json!({"type": "checkForUpdate"})).await;
    assert_eq!(error.code, ErrorCode::Unreachable);
    assert_eq!(state(&r).await, UpdateState::None);
}

#[tokio::test]
async fn a_failed_check_keeps_what_was_known() {
    let r = rig_with(dir(), newer());
    becomes(&r, |s| *s == available()).await;
    *r.updates.fault.lock().unwrap() = Some(UpdateError::Unreachable);
    r.error(json!({"type": "checkForUpdate"})).await;
    assert_eq!(state(&r).await, available());
}

async fn film(r: &Rig) {
    let id = open(r, "movie", "m", None).await.session_id;
    complete(r, &id).await;
    r.play(&id).await;
    r.show().await;
    tokio::time::pause();
    r.watch(20, 600).await;
    tokio::time::resume();
}

#[tokio::test]
async fn a_refused_file_changes_nothing() {
    let r = rig_with(dir(), newer());
    let _addon = library(&r).await;
    becomes(&r, |s| *s == available()).await;
    film(&r).await;
    *r.updates.bad_file.lock().unwrap() = Some(UpdateError::Refused);
    r.updates.percent.send_replace(100);
    r.ok(json!({"type": "installUpdate"})).await;
    let want = UpdateState::Failed {
        version: "0.2.0".into(),
        message: "The update could not be verified, so it was not installed.".into(),
    };
    assert_eq!(state(&r).await, want);
    assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Playing);
    assert!(!r.app.update_ready());
}

#[tokio::test]
async fn the_film_goes_on_until_the_user_leaves_it() {
    let r = rig_with(dir(), newer());
    let _addon = library(&r).await;
    becomes(&r, |s| *s == available()).await;
    film(&r).await;
    let install = r.ok(json!({"type": "installUpdate"}));
    let watch = async {
        let downloading = |percent| UpdateState::Downloading {
            version: "0.2.0".into(),
            percent,
        };
        becomes(&r, |s| *s == downloading(Some(0))).await;
        r.updates.percent.send_replace(40);
        becomes(&r, |s| *s == downloading(Some(40))).await;
        assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Playing);
        assert!(!r.app.update_ready());
        // A second press, and another check, do nothing.
        r.ok(json!({"type": "installUpdate"})).await;
        r.ok(json!({"type": "checkForUpdate"})).await;
        assert_eq!(state(&r).await, downloading(Some(40)));
        r.updates.percent.send_replace(100);
        a_while().await;
        assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Playing);
        assert!(!r.app.update_ready());
        r.ok(json!({"type": "stop"})).await;
    };
    tokio::join!(install, watch);
    assert!(r.app.update_ready());
    let now = r.snapshot().await;
    assert_eq!(now.player.phase, PlayerPhase::Idle);
    assert_eq!(
        now.continue_watching[0].watch.as_ref().unwrap().position_ms,
        600_000
    );
    let ready = UpdateState::Ready {
        version: "0.2.0".into(),
    };
    assert_eq!(now.update, ready);
    let told = r
        .events()
        .into_iter()
        .rfind(|e| matches!(e, AppEvent::UpdateChanged { .. }));
    assert_eq!(told, Some(AppEvent::UpdateChanged { state: ready }));
}

#[tokio::test]
async fn closing_ends_a_download() {
    let r = rig_with(dir(), newer());
    becomes(&r, |s| *s == available()).await;
    let install = r.ok(json!({"type": "installUpdate"}));
    let close = async {
        becomes(&r, |s| matches!(s, UpdateState::Downloading { .. })).await;
        r.app.finish(Duration::ZERO).await;
    };
    let both = async { tokio::join!(install, close) };
    timeout(Duration::from_secs(2), both)
        .await
        .expect("nothing holds the app back");
    assert!(!r.app.update_ready());
}

#[tokio::test]
async fn closing_during_the_film_does_not_wait_for_the_update() {
    let r = rig_with(dir(), newer());
    let _addon = library(&r).await;
    becomes(&r, |s| *s == available()).await;
    film(&r).await;
    r.updates.percent.send_replace(100);
    let install = r.ok(json!({"type": "installUpdate"}));
    let close = async {
        a_while().await;
        r.app.finish(Duration::ZERO).await;
    };
    let both = async { tokio::join!(install, close) };
    let done = timeout(Duration::from_secs(5), both).await;
    assert!(done.is_ok() && !r.app.update_ready());
}

#[tokio::test]
async fn text_from_the_update_is_cleaned() {
    let updates = Arc::new(FakeUpdates::default());
    *updates.newer.lock().unwrap() = Some(NewVersion {
        version: "0.2.0\u{202e}\u{7}".into(),
        notes: format!("One\nTwo\u{1b}[31m{}", "x".repeat(6000)),
    });
    let r = rig_with(dir(), updates);
    let UpdateState::Available { version, notes } =
        becomes(&r, |s| matches!(s, UpdateState::Available { .. })).await
    else {
        unreachable!()
    };
    assert_eq!(version, "0.2.0");
    assert!(notes.starts_with("One\nTwo[31mxxx"));
    assert_eq!(notes.chars().count(), 5001, "with an ellipsis");
}

#[tokio::test]
async fn deleting_all_data_turns_the_switch_on_and_forgets_the_last_check() {
    let r = rig();
    a_while().await;
    r.set(json!({"lookForUpdates": false})).await.unwrap();
    r.ok(json!({"type": "deleteAllData"})).await;
    assert!(r.snapshot().await.settings.look_for_updates);
    let dir = r.dir.clone();
    drop(r);
    let r = rig_in(dir);
    a_while().await;
    assert_eq!(asked(&r), 1);
}

#[tokio::test]
async fn settings_of_earlier_versions_look_for_updates() {
    let dir = dir();
    let database = Database::open(&dir.path().join("app.db")).unwrap();
    database
        .set_setting("settings", r#"{"openStremioLinks": false}"#)
        .unwrap();
    drop(database);
    let r = rig_in(dir);
    assert!(r.snapshot().await.settings.look_for_updates);
}
