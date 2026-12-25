//! New versions of the app: when it asks, what it says, and what happens before installing.

mod common;

use std::{
    sync::{Arc, atomic::Ordering},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use common::{FakeUpdates, Rig, play::*, rig, rig_in, rig_with};
use media_app::{
    NewVersion, UpdateError,
    api::{AppEvent, ErrorCode, PlayerPhase, UpdateState, UpdateStatus},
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

fn is_available(now: &UpdateState) -> bool {
    now.status == UpdateStatus::Available
        && now.latest_version.as_deref() == Some("0.2.0")
        && now.notes.as_deref() == Some("Faster.")
}

fn failing(fault: UpdateError) -> Arc<FakeUpdates> {
    let updates = FakeUpdates::default();
    *updates.fault.lock().unwrap() = Some(fault);
    Arc::new(updates)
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
    becomes(&r, is_available).await;
    r.ok(json!({"type": "dismissUpdate"})).await;
    drop(r);
    let r = rig_with(dir.clone(), newer());
    becomes(&r, is_available).await;
    drop(r);
    let r = rig_with(dir.clone(), failing(UpdateError::Unreachable));
    a_while().await;
    assert_eq!(asked(&r), 1);
    drop(r);
    let r = rig_with(dir, newer());
    becomes(&r, is_available).await;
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
    assert_eq!((asked(&r), state(&r).await.status), (0, UpdateStatus::Idle));
    r.ok(json!({"type": "checkForUpdate"})).await;
    assert_eq!(asked(&r), 1);
    assert!(is_available(&state(&r).await));
}

#[tokio::test]
async fn says_up_to_date_and_when() {
    let dir = dir();
    let r = rig_in(dir.clone());
    let now = becomes(&r, |s| s.status == UpdateStatus::UpToDate).await;
    let current = (now.current_version.as_str(), now.latest_version.as_deref());
    assert_eq!(current, ("9.8.7", Some("9.8.7")));
    let checked = now.last_checked_ms.unwrap();
    let since = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis();
    assert!((0..10_000).contains(&(i64::try_from(since).unwrap() - checked)));
    // There is nothing to download.
    r.ok(json!({"type": "downloadUpdate"})).await;
    assert_eq!(state(&r).await, now);
    drop(r);
    let r = rig_in(dir);
    a_while().await;
    let now = state(&r).await;
    assert_eq!(
        (now.status, now.last_checked_ms),
        (UpdateStatus::Idle, Some(checked))
    );
}

#[tokio::test]
async fn each_failure_has_its_words() {
    let looking = [
        (UpdateError::Unreachable, "Check your internet connection."),
        (UpdateError::NoRelease, "No release was found."),
        (UpdateError::Refused, "not usable"),
    ];
    for (fault, words) in looking {
        let r = rig_with(dir(), failing(fault));
        r.ok(json!({"type": "checkForUpdate"})).await;
        let now = becomes(&r, |s| s.status == UpdateStatus::Error).await;
        assert!(now.message.as_ref().unwrap().contains(words), "{now:?}");
        assert_eq!((now.latest_version, now.last_checked_ms), (None, None));
        *r.updates.fault.lock().unwrap() = None;
        r.ok(json!({"type": "checkForUpdate"})).await;
        let now = state(&r).await;
        assert_eq!((now.status, now.message), (UpdateStatus::UpToDate, None));
    }
    let r = rig_with(dir(), newer());
    becomes(&r, is_available).await;
    r.updates.percent.send_replace(100);
    let downloading = [
        (UpdateError::Unreachable, "could not be downloaded"),
        (UpdateError::NoRelease, "not there any more"),
        (
            UpdateError::Refused,
            "could not be verified, so it was not installed",
        ),
        (UpdateError::Disk, "Check the free disk space."),
    ];
    for (fault, words) in downloading {
        *r.updates.bad_file.lock().unwrap() = Some(fault);
        r.ok(json!({"type": "downloadUpdate"})).await;
        let now = state(&r).await;
        assert_eq!((now.status, now.hidden), (UpdateStatus::Error, false));
        assert!(now.message.as_ref().unwrap().contains(words), "{now:?}");
    }
    *r.updates.bad_file.lock().unwrap() = None;
    r.ok(json!({"type": "downloadUpdate"})).await;
    let now = state(&r).await;
    assert_eq!((now.status, now.message), (UpdateStatus::Ready, None));
}

#[tokio::test]
async fn a_silent_check_that_fails_shows_no_bar() {
    let r = rig_with(dir(), failing(UpdateError::Unreachable));
    let now = becomes(&r, |s| s.status == UpdateStatus::Error).await;
    assert!(now.hidden && now.message.is_some());
}

#[tokio::test]
async fn a_failed_check_keeps_what_was_known() {
    let r = rig_with(dir(), newer());
    becomes(&r, is_available).await;
    *r.updates.fault.lock().unwrap() = Some(UpdateError::Unreachable);
    r.ok(json!({"type": "checkForUpdate"})).await;
    let now = state(&r).await;
    assert_eq!(now.latest_version.as_deref(), Some("0.2.0"));
    r.updates.percent.send_replace(100);
    r.ok(json!({"type": "downloadUpdate"})).await;
    assert_eq!(state(&r).await.status, UpdateStatus::Ready);
}

#[tokio::test]
async fn later_hides_the_bar_but_not_the_section() {
    let r = rig_with(dir(), newer());
    let before = becomes(&r, is_available).await;
    assert!(!before.hidden);
    r.ok(json!({"type": "dismissUpdate"})).await;
    let hidden = UpdateState {
        hidden: true,
        ..before
    };
    assert_eq!(state(&r).await, hidden);
    r.updates.percent.send_replace(100);
    r.ok(json!({"type": "downloadUpdate"})).await;
    let now = state(&r).await;
    assert_eq!((now.status, now.hidden), (UpdateStatus::Ready, false));
    r.ok(json!({"type": "dismissUpdate"})).await;
    let now = state(&r).await;
    assert_eq!((now.status, now.hidden), (UpdateStatus::Ready, true));
    assert!(!r.app.update_ready());
}

#[tokio::test]
async fn missing_notes_do_not_stop_it() {
    let updates = newer();
    updates.newer.lock().unwrap().as_mut().unwrap().notes = " \n".into();
    let r = rig_with(dir(), updates);
    let now = becomes(&r, |s| s.status == UpdateStatus::Available).await;
    assert_eq!(now.notes, None);
    r.updates.percent.send_replace(100);
    r.ok(json!({"type": "downloadUpdate"})).await;
    assert_eq!(state(&r).await.status, UpdateStatus::Ready);
}

#[tokio::test]
async fn without_a_key_it_is_unsupported_and_never_asks() {
    let updates = Arc::new(FakeUpdates {
        unsupported: true,
        ..FakeUpdates::default()
    });
    let r = rig_with(dir(), updates);
    a_while().await;
    for command in ["checkForUpdate", "downloadUpdate", "installUpdate"] {
        r.ok(json!({"type": command})).await;
        assert_eq!(state(&r).await.status, UpdateStatus::Unsupported);
    }
    assert_eq!(asked(&r), 0);
    assert!(!r.app.update_ready());
}

#[tokio::test]
async fn the_release_page_opens_only_for_a_plain_version() {
    let open = json!({"type": "openLink", "target": {"type": "releasePage"}});
    for (version, opens) in [
        ("0.2.0", true),
        ("1.2.0/../../x", false),
        ("1.2", false),
        ("1.2.", false),
        ("1.2.0?a", false),
    ] {
        let updates = newer();
        updates.newer.lock().unwrap().as_mut().unwrap().version = version.into();
        let r = rig_with(dir(), updates);
        becomes(&r, |s| s.status == UpdateStatus::Available).await;
        let result = r.send(open.clone()).await;
        assert_eq!(result.is_ok(), opens, "{version}");
        let opened = r.opened.lock().unwrap().clone();
        if opens {
            let page = "https://github.com/mariusbrugmann/Streamingapp/releases/tag/v0.2.0";
            assert_eq!(opened, [page]);
        } else {
            assert_eq!(
                (result.unwrap_err().code, opened.len()),
                (ErrorCode::NotFound, 0)
            );
        }
    }
    let r = rig_with(dir(), failing(UpdateError::Unreachable));
    assert_eq!(r.error(open).await.code, ErrorCode::NotFound);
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
async fn a_finished_download_waits_for_the_user() {
    let r = rig_with(dir(), newer());
    let _addon = library(&r).await;
    becomes(&r, is_available).await;
    film(&r).await;
    // Nothing to install yet.
    r.ok(json!({"type": "installUpdate"})).await;
    let download = r.ok(json!({"type": "downloadUpdate"}));
    let watch = async {
        let at = |percent| {
            move |s: &UpdateState| {
                s.status == UpdateStatus::Downloading && s.download_percent == Some(percent)
            }
        };
        becomes(&r, at(0)).await;
        r.updates.percent.send_replace(40);
        becomes(&r, at(40)).await;
        // A second press, and another check, do nothing.
        r.ok(json!({"type": "downloadUpdate"})).await;
        r.ok(json!({"type": "checkForUpdate"})).await;
        r.ok(json!({"type": "installUpdate"})).await;
        assert!(at(40)(&state(&r).await));
        r.updates.percent.send_replace(100);
    };
    tokio::join!(download, watch);
    r.ok(json!({"type": "checkForUpdate"})).await;
    a_while().await;
    assert_eq!(state(&r).await.status, UpdateStatus::Ready);
    assert!(!r.app.update_ready());
    assert_eq!(r.snapshot().await.player.phase, PlayerPhase::Playing);
    // Leaving the film changes nothing about that.
    r.ok(json!({"type": "stop"})).await;
    a_while().await;
    assert_eq!(state(&r).await.status, UpdateStatus::Ready);
    assert!(!r.app.update_ready());
}

#[tokio::test]
async fn installing_saves_the_place_and_closes() {
    let r = rig_with(dir(), newer());
    let _addon = library(&r).await;
    becomes(&r, is_available).await;
    film(&r).await;
    r.updates.percent.send_replace(100);
    r.ok(json!({"type": "downloadUpdate"})).await;
    r.ok(json!({"type": "dismissUpdate"})).await;
    r.ok(json!({"type": "installUpdate"})).await;
    assert!(r.app.update_ready());
    let now = r.snapshot().await;
    assert_eq!(now.player.phase, PlayerPhase::Idle);
    assert_eq!(
        now.continue_watching[0].watch.as_ref().unwrap().position_ms,
        600_000
    );
    assert_eq!(
        (now.update.status, now.update.hidden),
        (UpdateStatus::Installing, false)
    );
    let told = r
        .events()
        .into_iter()
        .rfind(|e| matches!(e, AppEvent::UpdateChanged { .. }));
    assert_eq!(told, Some(AppEvent::UpdateChanged { state: now.update }));
}

#[tokio::test]
async fn closing_ends_a_download() {
    let r = rig_with(dir(), newer());
    becomes(&r, is_available).await;
    let download = r.ok(json!({"type": "downloadUpdate"}));
    let close = async {
        becomes(&r, |s| s.status == UpdateStatus::Downloading).await;
        r.app.finish(Duration::ZERO).await;
    };
    let both = async { tokio::join!(download, close) };
    timeout(Duration::from_secs(2), both)
        .await
        .expect("nothing holds the app back");
    assert!(!r.app.update_ready());
}

#[tokio::test]
async fn text_from_the_update_is_cleaned() {
    let updates = Arc::new(FakeUpdates::default());
    *updates.newer.lock().unwrap() = Some(NewVersion {
        version: "0.2.0\u{202e}\u{7}".into(),
        notes: format!("One\nTwo\u{1b}[31m{}", "x".repeat(6000)),
    });
    let r = rig_with(dir(), updates);
    let now = becomes(&r, |s| s.status == UpdateStatus::Available).await;
    let (version, notes) = (now.latest_version.unwrap(), now.notes.unwrap());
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
    let now = r.snapshot().await;
    assert!(now.settings.look_for_updates);
    assert_eq!(now.update.last_checked_ms, None);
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
