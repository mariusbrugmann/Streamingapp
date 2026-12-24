mod common;

use std::time::{Duration, Instant};

use common::*;
use media_core::player::{
    LoadRequest, Player, PlayerError,
    PlayerEvent::{self, Failed, FirstFrame, Opened, Position},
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
