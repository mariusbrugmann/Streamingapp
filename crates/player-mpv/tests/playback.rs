//! Plays a small generated clip over local HTTP. Needs `ffmpeg` on the PATH.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::{
        OnceLock,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use player_mpv::{
    Player, PlayerConfig, PlayerError,
    PlayerEvent::{self, Failed, FirstFrame, Opened},
};

const WAIT: Duration = Duration::from_secs(5);

fn clip() -> &'static [u8] {
    static CLIP: OnceLock<Vec<u8>> = OnceLock::new();
    CLIP.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mkv");
        let status = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=3:size=320x180:rate=25")
            .arg(&path)
            .status()
            .expect("ffmpeg must be installed");
        assert!(status.success());
        fs::read(path).unwrap()
    })
}

struct Server {
    port: u16,
}

impl Server {
    fn start() -> Server {
        clip();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                thread::spawn(move || {
                    // The player may hang up at any time.
                    let _ = answer(stream);
                });
            }
        });
        Server { port }
    }

    fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

fn answer(mut stream: TcpStream) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().unwrap_or(Ok(String::new()))?;
    let path = request.split(' ').nth(1).unwrap_or("").to_owned();
    let mut start = None;
    for line in lines {
        let line = line?.to_ascii_lowercase();
        if line.is_empty() {
            break;
        }
        if let Some(range) = line.strip_prefix("range: bytes=") {
            start = range
                .split('-')
                .next()
                .and_then(|n| n.parse::<usize>().ok());
        }
    }
    match path.as_str() {
        "/clip.mkv" => {}
        "/slow.mkv" => thread::sleep(Duration::from_secs(2)),
        _ => {
            return stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
    let body = clip();
    let from = start.unwrap_or(0).min(body.len());
    let status = match start {
        Some(_) => format!(
            "206 Partial Content\r\nContent-Range: bytes {from}-{}/{}",
            body.len() - 1,
            body.len()
        ),
        None => "200 OK".to_owned(),
    };
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: video/x-matroska\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len() - from
    )?;
    stream.write_all(&body[from..])
}

struct Events(Receiver<PlayerEvent>);

impl Events {
    /// Collects events until one matches; panics after five seconds.
    fn wait_for(&self, wanted: impl Fn(&PlayerEvent) -> bool) -> Vec<PlayerEvent> {
        let deadline = Instant::now() + WAIT;
        let mut seen = Vec::new();
        loop {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.0.recv_timeout(left) {
                Ok(event) => {
                    let done = wanted(&event);
                    seen.push(event);
                    if done {
                        return seen;
                    }
                }
                Err(_) => panic!("event did not arrive; saw {seen:?}"),
            }
        }
    }

    fn collect_for(&self, time: Duration) -> Vec<PlayerEvent> {
        let deadline = Instant::now() + time;
        let mut seen = Vec::new();
        while let Ok(event) = self
            .0
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            seen.push(event);
        }
        seen
    }
}

fn player() -> (Player, Events) {
    let (tx, rx) = channel();
    let config = PlayerConfig {
        window_handle: None,
        extra_options: vec![("vo".into(), "null".into()), ("ao".into(), "null".into())],
    };
    let player = Player::new(config, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    (player, Events(rx))
}

fn first_frame(id: u64) -> impl Fn(&PlayerEvent) -> bool {
    move |e| matches!(e, FirstFrame { load_id } if *load_id == id)
}

#[test]
fn opens_then_shows_first_frame() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&server.url("/clip.mkv")).unwrap();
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
        .load(&format!("  {}\n", server.url("/clip.mkv")))
        .unwrap();
    rx.wait_for(first_frame(id));
}

#[test]
fn refuses_other_schemes() {
    let (player, _rx) = player();
    for address in [
        "file:///etc/passwd",
        "edl://x",
        "lavf://x",
        "C:\\a.mkv",
        "",
        "--vo=x",
    ] {
        assert!(
            matches!(player.load(address), Err(PlayerError::UnsupportedAddress)),
            "{address}"
        );
    }
}

#[test]
fn failure_does_not_break_next_load() {
    let server = Server::start();
    let (player, rx) = player();
    let bad = player.load(&server.url("/missing")).unwrap();
    rx.wait_for(|e| matches!(e, Failed { load_id, .. } if *load_id == bad));
    let good = player.load(&server.url("/clip.mkv")).unwrap();
    rx.wait_for(first_frame(good));
}

#[test]
fn replaced_load_reports_no_first_frame() {
    let server = Server::start();
    let (player, rx) = player();
    let a = player.load(&server.url("/slow.mkv")).unwrap();
    let b = player.load(&server.url("/clip.mkv")).unwrap();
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
    let id = player.load(&server.url("/clip.mkv")).unwrap();
    rx.wait_for(first_frame(id));
    player.seek_to(1.0).unwrap();
    let later = rx.collect_for(Duration::from_secs(1));
    assert!(!later.iter().any(first_frame(id)), "{later:?}");
    assert!(
        later
            .iter()
            .any(|e| matches!(e, PlayerEvent::Position { seconds } if *seconds >= 1.0)),
        "the seek must have happened: {later:?}"
    );
}

#[test]
fn drop_while_playing_returns_quickly() {
    let server = Server::start();
    let (player, rx) = player();
    let id = player.load(&server.url("/clip.mkv")).unwrap();
    rx.wait_for(first_frame(id));
    let started = Instant::now();
    drop(player);
    assert!(started.elapsed() < Duration::from_secs(2));
}
