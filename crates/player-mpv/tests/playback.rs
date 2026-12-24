mod common;

use std::time::{Duration, Instant};

use common::*;
use media_core::player::{
    LoadRequest, Player, PlayerError,
    PlayerEvent::{self, Failed, FirstFrame, Opened, Position},
    Track, TrackKind,
};

#[test]
fn opens_then_shows_first_frame() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&request(&server.url("/clip.mkv"))).unwrap();
    let events = rx.wait_for(first_frame(id));
    let opened = events
        .iter()
        .position(|e| matches!(e, Opened { load_id } if *load_id == id));
    // wait_for stops at the first frame, so finding Opened at all proves the order.
    assert!(opened.is_some(), "{events:?}");
}

#[test]
fn trims_address() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player
        .load(&request(&format!("  {}\n", server.url("/clip.mkv"))))
        .unwrap();
    rx.wait_for(first_frame(id));
}

#[test]
fn refuses_other_schemes() {
    let (player, _rx) = player();
    let mut file = request("https://a.example");
    file.url = "file:///etc/passwd".parse().unwrap();
    assert!(player.load(&file).is_err());
    for address in [
        "file:///etc/passwd",
        "edl://x",
        "lavf://x",
        "C:\\a.mkv",
        "",
        "--vo=x",
    ] {
        assert!(
            matches!(
                LoadRequest::parse(address),
                Err(PlayerError::UnsupportedAddress)
            ),
            "{address}"
        );
    }
}

#[test]
fn failure_does_not_break_next_load() {
    let server = Server::start();
    let (player, rx) = player();
    let bad = player.load(&request(&server.url("/missing"))).unwrap();
    rx.wait_for(|e| matches!(e, Failed { load_id, .. } if *load_id == bad));
    let good = player.load(&request(&server.url("/clip.mkv"))).unwrap();
    rx.wait_for(first_frame(good));
}

#[test]
fn replaced_load_reports_no_first_frame() {
    let server = Server::start();
    let (player, rx) = player();
    let a = player.load(&request(&server.url("/slow.mkv"))).unwrap();
    let b = player.load(&request(&server.url("/clip.mkv"))).unwrap();
    assert_ne!(a, b);
    let events = rx.wait_for(first_frame(b));
    assert!(
        !events.iter().any(|e| matches!(
            e,
            FirstFrame { load_id } | Failed { load_id, .. } if *load_id == a
        )),
        "{events:?}"
    );
}

#[test]
fn first_frame_reported_once_despite_seek() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&request(&server.url("/clip.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    player.seek_to(1.0).unwrap();
    let later = rx.collect_for(Duration::from_secs(1));
    assert!(!later.iter().any(first_frame(id)), "{later:?}");
    assert!(
        later
            .iter()
            .any(|e| matches!(e, PlayerEvent::Position { seconds, .. } if *seconds >= 1.0)),
        "the seek must have happened: {later:?}"
    );
}

#[test]
fn drop_while_playing_returns_quickly() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&request(&server.url("/clip.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    let started = Instant::now();
    drop(player);
    assert!(started.elapsed() < Duration::from_secs(2));
}

#[test]
fn sends_headers_for_that_file_only() {
    let server = Server::start();
    let (player, rx) = player();
    let mut with_headers = request(&server.url("/clip.mkv"));
    with_headers.headers = vec![
        ("X-A".into(), "one, two".into()),
        ("X-B".into(), "b\\".into()),
        ("X-C".into(), "c\\,d".into()),
    ];
    let id = player.load(&with_headers).unwrap();
    rx.wait_for(first_frame(id));
    let sent = server.first_request();
    for (name, value) in &with_headers.headers {
        let line = sent
            .iter()
            .find_map(|l| l.strip_prefix(&format!("{name}: ")));
        assert_eq!(line.map(str::trim_end), Some(value.as_str()), "{sent:?}");
    }

    let id = player.load(&request(&server.url("/slow.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    assert!(
        server
            .requests
            .lock()
            .unwrap()
            .iter()
            .flatten()
            .all(|l| !l.starts_with("X-"))
    );
}

#[test]
fn drops_headers_with_line_breaks() {
    let server = Server::start();
    let (player, rx) = player();
    let mut load = request(&server.url("/clip.mkv"));
    load.headers = vec![
        ("X-A".into(), "a\r\nX-Evil: 1".into()),
        ("X\n".into(), "a".into()),
        ("X-Good".into(), "yes".into()),
    ];
    let id = player.load(&load).unwrap();
    rx.wait_for(first_frame(id));
    let sent = server.first_request();
    let custom: Vec<_> = sent.iter().filter(|l| l.starts_with('X')).collect();
    assert_eq!(custom, ["X-Good: yes"]);
}

#[test]
fn starts_at_position() {
    let server = Server::start();
    let (player, rx) = player();
    let mut load = request(&server.url("/clip.mkv"));
    load.start_seconds = 1.5;
    let id = player.load(&load).unwrap();
    rx.wait_for(first_frame(id));
    let events = rx.wait_for(|e| matches!(e, Position { .. }));
    let Some(Position { seconds, .. }) = events.last() else {
        unreachable!()
    };
    assert!((seconds - 1.5).abs() < 0.5, "{seconds}");
}

fn tracks(events: &Events, wanted: impl Fn(&[Track]) -> bool) -> Vec<Track> {
    let seen =
        events.wait_for(|e| matches!(e, PlayerEvent::Tracks { tracks, .. } if wanted(tracks)));
    match seen.last() {
        Some(PlayerEvent::Tracks { tracks, .. }) => tracks.clone(),
        _ => unreachable!("wait_for ends with the wanted event"),
    }
}

fn selected(tracks: &[Track], kind: TrackKind) -> Option<i64> {
    tracks
        .iter()
        .find(|t| t.kind == kind && t.selected)
        .map(|t| t.id)
}

#[test]
fn lists_and_selects_tracks() {
    let server = Server::start();
    let (player, rx) = player();
    let load = || player.load(&request(&server.url("/tracks.mkv"))).unwrap();
    load();
    let all = tracks(&rx, |t| {
        t.len() == 4 && selected(t, TrackKind::Audio) == Some(1)
    });
    let about: Vec<_> = all
        .iter()
        .map(|t| (t.kind, t.label.as_str(), t.language.as_deref()))
        .collect();
    assert_eq!(
        about,
        [
            (TrackKind::Audio, "eng", Some("eng")),
            (TrackKind::Audio, "Kommentar, \"alt\"", Some("ger")),
            (TrackKind::Subtitle, "eng", Some("eng")),
            (TrackKind::Subtitle, "Track 2", None),
        ]
    );
    player.select_track(TrackKind::Audio, Some(2)).unwrap();
    tracks(&rx, |t| selected(t, TrackKind::Audio) == Some(2));
    player.select_track(TrackKind::Subtitle, Some(2)).unwrap();
    tracks(&rx, |t| selected(t, TrackKind::Subtitle) == Some(2));
    player.select_track(TrackKind::Subtitle, None).unwrap();
    tracks(&rx, |t| selected(t, TrackKind::Subtitle).is_none());
    // The choice belongs to that file.
    let id = load();
    rx.wait_for(first_frame(id));
    player.set_volume(99).unwrap();
    let seen = rx.collect_for(Duration::from_millis(500));
    let changed = seen.iter().any(|e| {
        matches!(
            e, PlayerEvent::Tracks { tracks, .. } if selected(tracks, TrackKind::Audio) == Some(2)
        )
    });
    assert!(!changed, "{seen:?}");
}

#[test]
fn volume_and_speed_are_reported() {
    let (player, rx) = player();
    player.set_volume(35).unwrap();
    rx.wait_for(|e| *e == PlayerEvent::Volume { percent: 35 });
    player.set_muted(true).unwrap();
    rx.wait_for(|e| *e == PlayerEvent::Muted { muted: true });
    player.set_speed(1.5).unwrap();
    rx.wait_for(|e| *e == PlayerEvent::Speed { speed: 1.5 });
}

#[test]
fn reports_what_is_downloaded() {
    let server = Server::start();
    let (player, rx) = player();
    player.load(&request(&server.url("/clip.mkv"))).unwrap();
    rx.wait_for(
        |e| matches!(e, PlayerEvent::Buffered { until_seconds, .. } if *until_seconds > 2.0),
    );
}

#[test]
fn ends_normally_without_a_sound_device() {
    let server = Server::start();
    let (player, rx) = player_with(&[("ao", "alsa"), ("audio-device", "alsa/missing")]);
    let id = player.load(&request(&server.url("/tracks.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    let events = rx.wait_for(|e| matches!(e, PlayerEvent::Ended { .. } | Failed { .. }));
    let last = events.last().unwrap();
    assert!(
        matches!(last, PlayerEvent::Ended { load_id } if *load_id == id),
        "{last:?}"
    );
}
