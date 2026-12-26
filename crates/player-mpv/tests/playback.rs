mod common;

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use common::*;
use media_core::player::{
    LoadRequest, Player, PlayerError,
    PlayerEvent::{self, Failed, FirstFrame, Opened, Position},
    SubtitleFile, SubtitleStyle, Track, TrackKind,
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

#[test]
fn reports_chapters() {
    let server = Server::start();
    let (player, rx) = player();
    player.load(&request(&server.url("/chapters.mkv"))).unwrap();
    let has_some = |e: &PlayerEvent| matches!(e, PlayerEvent::Chapters { chapters, .. } if !chapters.is_empty());
    let seen = rx.wait_for(has_some);
    let Some(PlayerEvent::Chapters { chapters, .. }) = seen.last() else {
        unreachable!("wait_for ends with the wanted event");
    };
    let about: Vec<_> = chapters
        .iter()
        .map(|c| (c.title.as_str(), c.seconds))
        .collect();
    assert_eq!(about, [("Story", 0.0), ("Credits", 2.0)]);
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

const LINES: &str = "1\n00:00:00,000 --> 00:01:00,000\nHello\n";

fn subtitle_file(path: &std::path::Path) -> SubtitleFile {
    SubtitleFile {
        path: path.into(),
        label: "An, \"odd\" label".into(),
        language: Some("deu".into()),
    }
}

#[test]
fn adds_and_selects_a_subtitle_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let wide: Vec<u8> = [0xff, 0xfe]
        .into_iter()
        .chain(LINES.encode_utf16().flat_map(u16::to_le_bytes))
        .collect();
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&request(&server.url("/tracks.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    for (name, content) in [("a b,'c'.srt", LINES.as_bytes()), ("wide.srt", &wide)] {
        let path = dir.path().join(name);
        std::fs::write(&path, content).unwrap();
        player.add_subtitle(&subtitle_file(&path)).unwrap();
        let all = tracks(&rx, |t| t.iter().any(|t| t.file.as_ref() == Some(&path)));
        let added = all.last().unwrap();
        assert_eq!(added.label, "An, \"odd\" label");
        assert_eq!(added.language.as_deref(), Some("deu"));
        let now = if added.selected {
            all.clone()
        } else {
            tracks(&rx, |t| t.last().unwrap().selected)
        };
        assert_eq!(selected(&now, TrackKind::Subtitle), Some(added.id));
        assert_eq!(all[0].file, None);
    }
}

#[test]
fn a_broken_subtitle_file_does_not_stop_the_video() {
    let dir = tempfile::TempDir::new().unwrap();
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&request(&server.url("/tracks.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    let broken = dir.path().join("broken.srt");
    std::fs::write(&broken, [0, 1, 2, 3, 255]).unwrap();
    assert!(player.add_subtitle(&subtitle_file(&broken)).is_err());
    let missing = dir.path().join("missing.srt");
    assert!(player.add_subtitle(&subtitle_file(&missing)).is_err());
    rx.wait_for(|e| matches!(e, Position { seconds, .. } if *seconds > 0.3));
}

#[test]
fn delay_and_size_reach_mpv() {
    let (player, _rx) = player();
    player.set_subtitle_delay(1.5).unwrap();
    player.set_subtitle_scale(1.25).unwrap();
    assert_eq!(player.subtitle_timing_and_size(), (1.5, 1.25));
}

#[test]
fn style_and_decoding_change_while_playing() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&request(&server.url("/clip.mkv"))).unwrap();
    rx.wait_for(first_frame(id));
    let look = |yellow, boxed| player.set_subtitle_style(SubtitleStyle { yellow, boxed });
    let is = |name| player.setting(name);
    let plain = is("sub-color");
    look(true, true).unwrap();
    player.set_hardware_decoding(false).unwrap();
    assert_eq!(is("sub-color"), "#FFFFFF00");
    assert_eq!(is("sub-back-color"), "#C0000000");
    assert_eq!(is("hwdec"), "no");
    look(false, false).unwrap();
    player.set_hardware_decoding(true).unwrap();
    assert_eq!(is("sub-color"), plain);
    // Newer versions start with another colour, which only a shadow would show.
    assert_eq!(is("sub-back-color"), "#00000000");
    assert_eq!(is("hwdec"), "auto-safe");
}

/// Sends half of the clip, is silent for 12 seconds, and sends the rest. Whoever hangs up in
/// the meantime gets nothing more.
fn silent_halfway() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        drop(listener);
        let mut lines = BufReader::new(stream.try_clone().unwrap()).lines();
        while lines
            .next()
            .is_some_and(|line| line.is_ok_and(|l| !l.is_empty()))
        {}
        let clip = clip();
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: video/x-matroska\r\nContent-Length: {}\r\n\r\n",
            clip.len()
        );
        let (first, rest) = clip.split_at(clip.len() / 2);
        let _ = stream.write_all(&[head.as_bytes(), first].concat());
        thread::sleep(Duration::from_secs(12));
        let _ = stream.write_all(rest);
    });
    format!("http://127.0.0.1:{port}/clip.mkv")
}

#[test]
fn waits_longer_for_patient_loads() {
    let plays_to_the_end = |patient| {
        let address = silent_halfway();
        let (player, events) = player_with(&[("ao", "null"), ("speed", "4")]);
        player
            .load(&LoadRequest {
                patient,
                ..request(&address)
            })
            .unwrap();
        let seen = events.collect_for(Duration::from_secs(15));
        let last = seen.iter().rev().find_map(|event| match event {
            PlayerEvent::Position { seconds, .. } => Some(*seconds),
            _ => None,
        });
        let length = seen.iter().find_map(|event| match event {
            PlayerEvent::Duration { seconds, .. } => Some(*seconds),
            _ => None,
        });
        last.unwrap() > length.unwrap() * 0.8
    };
    let (patient, other) = thread::scope(|scope| {
        let patient = scope.spawn(|| plays_to_the_end(true));
        let other = plays_to_the_end(false);
        (patient.join().unwrap(), other)
    });
    assert!(patient, "gave up");
    assert!(!other, "waited too long for an ordinary link");
}

/// Sends the first half of the clip. Whoever asks for the rest gets it only until it is `gone`.
fn loses_the_end(gone: Arc<AtomicBool>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let gone = gone.clone();
            thread::spawn(move || {
                let mut from = 0;
                for line in BufReader::new(stream.try_clone().unwrap()).lines() {
                    let line = line.unwrap_or_default().to_lowercase();
                    if let Some(range) = line.strip_prefix("range: bytes=") {
                        from = range.split('-').next().unwrap().parse().unwrap();
                    } else if line.is_empty() {
                        break;
                    }
                }
                let clip = large_clip();
                let (size, half) = (clip.len(), clip.len() / 2);
                let until = if from < half { half } else { size };
                if from < half || !gone.load(Ordering::SeqCst) {
                    let head = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Type: video/x-matroska\r\n\
                         Accept-Ranges: bytes\r\nContent-Length: {}\r\n\
                         Content-Range: bytes {from}-{}/{size}\r\n\r\n",
                        size - from,
                        size - 1,
                    );
                    let _ = stream.write_all(&[head.as_bytes(), &clip[from..until]].concat());
                }
                thread::sleep(Duration::from_secs(10));
            });
        }
    });
    format!("http://127.0.0.1:{port}/clip.mkv")
}

#[test]
fn says_that_a_jump_waits() {
    let (player, events) = player();
    // Made before the time for opening runs.
    large_clip();
    let gone = Arc::new(AtomicBool::new(false));
    player.load(&request(&loses_the_end(gone.clone()))).unwrap();
    events.wait_for(|event| matches!(event, PlayerEvent::FirstFrame { .. }));
    events.collect_for(Duration::from_millis(300));
    gone.store(true, Ordering::SeqCst);
    player.seek_to(9.0).unwrap();
    let all = events.collect_for(Duration::from_secs(2));
    let last = all
        .iter()
        .rfind(|event| matches!(event, PlayerEvent::Seeking { .. }));
    assert!(
        matches!(last, Some(PlayerEvent::Seeking { seeking: true, .. })),
        "{all:?}"
    );
    let buffering = |event: &PlayerEvent| matches!(event, PlayerEvent::Buffering { .. });
    assert!(!all.iter().any(buffering), "the reason to look at jumps");
}
