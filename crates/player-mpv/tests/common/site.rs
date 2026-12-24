//! A video site with faults, and everything needed to play from it with the real engine.
//! Needs `ffmpeg` on the PATH.

#![allow(dead_code)] // Each user of this file needs a part of it.

use std::{
    collections::HashMap,
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use media_core::{
    database::Database,
    history::StartHistory,
    input::{AddonInput, parse_input},
    manifest::Manifest,
    playback::{Engine, OpenTitle, PlaybackSnapshot},
    prepare::Preparer,
    probe::HttpProber,
    ranking::{Filters, Plays, Quality, RankContext},
    registry::{InstalledAddon, Tier},
    router::{Phase, RouterAddon, StreamRouter},
    transport::SnippetTransport,
};
use player_mpv::{MpvPlayer, PlayerConfig};
use serde_json::json;
use tempfile::TempDir;
use tokio::sync::mpsc;

/// A test picture with the given length, height and bitrate.
pub fn clip(seconds: u32, height: u32, kbps: u32) -> Vec<u8> {
    let dir = TempDir::new().unwrap();
    let path = dir.path().join("clip.mkv");
    let width = height * 16 / 9;
    let rate = format!("{kbps}k");
    let status = Command::new("ffmpeg")
        .args(["-loglevel", "error", "-f", "lavfi", "-i"])
        .arg(format!(
            "testsrc2=duration={seconds}:size={width}x{height}:rate=25"
        ))
        .args(["-preset", "ultrafast", "-g", "50"])
        .args(["-b:v", &rate, "-minrate", &rate, "-maxrate", &rate])
        .args(["-bufsize", &rate, "-x264-params", "nal-hrd=cbr"])
        .arg(&path)
        .status()
        .expect("ffmpeg must be installed");
    assert!(status.success());
    fs::read(path).unwrap()
}

pub enum Route {
    Clip(Vec<u8>),
    /// Replies with error 403.
    Dead,
    /// Replies with a web page.
    Page,
    /// Accepts the request and never answers.
    Hang,
    /// Sends the first bytes only, then refuses to continue. Opening it afresh works.
    Cut {
        clip: Vec<u8>,
        after: usize,
    },
}

#[derive(Clone, Copy)]
enum Cut {
    NotYet,
    Down,
    Repaired,
}

#[derive(Clone, Copy, Default)]
pub struct Link {
    /// Added before each reply.
    pub latency: Duration,
    pub bytes_per_second: Option<usize>,
}

pub struct Site {
    port: u16,
}

impl Site {
    pub fn start(routes: HashMap<&'static str, Route>, link: Link) -> Site {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let routes = Arc::new(routes);
        let cut = Arc::new(Mutex::new(Cut::NotYet));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (routes, cut) = (routes.clone(), cut.clone());
                thread::spawn(move || {
                    // The player may hang up at any time.
                    let _ = answer(stream, &routes, &cut, link);
                });
            }
        });
        Site { port }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }
}

fn answer(
    mut stream: TcpStream,
    routes: &HashMap<&'static str, Route>,
    cut: &Mutex<Cut>,
    link: Link,
) -> std::io::Result<()> {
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
            start = range.split('-').next().and_then(|n| n.parse().ok());
        }
    }
    thread::sleep(link.latency);
    let refuse = |stream: &mut TcpStream| {
        stream
            .write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
    };
    match routes.get(path.as_str()) {
        Some(Route::Clip(clip)) => send(&mut stream, clip, start, clip.len(), link),
        Some(Route::Page) => stream.write_all(
            b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 19\r\nConnection: close\r\n\r\n<html>login</html>\n",
        ),
        Some(Route::Hang) => {
            thread::sleep(Duration::from_secs(60));
            Ok(())
        }
        Some(Route::Cut { clip, after }) => {
            let from = start.unwrap_or(0);
            let state = *cut.lock().unwrap();
            match state {
                Cut::Repaired => send(&mut stream, clip, start, clip.len(), link),
                Cut::Down if from == 0 => {
                    *cut.lock().unwrap() = Cut::Repaired;
                    send(&mut stream, clip, start, clip.len(), link)
                }
                Cut::Down => refuse(&mut stream),
                Cut::NotYet => {
                    if from < *after {
                        *cut.lock().unwrap() = Cut::Down;
                    }
                    send(&mut stream, clip, start, *after, link)
                }
            }
        }
        Some(Route::Dead) | None => refuse(&mut stream),
    }
}

/// Promises everything from `start` on, but stops at `end`.
fn send(
    stream: &mut TcpStream,
    body: &[u8],
    start: Option<usize>,
    end: usize,
    link: Link,
) -> std::io::Result<()> {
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
    let part = body.get(from..end).unwrap_or(&[]);
    let Some(speed) = link.bytes_per_second else {
        return stream.write_all(part);
    };
    let began = Instant::now();
    for (n, chunk) in part.chunks(16 * 1024).enumerate() {
        let due = Duration::from_secs_f64((n * 16 * 1024) as f64 / speed as f64);
        thread::sleep(due.saturating_sub(began.elapsed()));
        stream.write_all(chunk)?;
    }
    Ok(())
}

/// The engine with real mpv, without a window.
pub struct Setup {
    pub engine: Engine,
    _dir: TempDir,
}

impl Setup {
    pub fn new() -> Setup {
        let dir = TempDir::new().unwrap();
        let history = StartHistory::new(Database::open(&dir.path().join("app.db")).unwrap());
        let (events, events_out) = mpsc::unbounded_channel();
        let config = PlayerConfig {
            window_handle: None,
            extra_options: vec![("vo".into(), "null".into()), ("ao".into(), "null".into())],
        };
        let player = MpvPlayer::new(config, move |event| {
            let _ = events.send(event);
        })
        .unwrap();
        Setup {
            engine: Engine::new(Arc::new(player), events_out, None, history),
            _dir: dir,
        }
    }

    /// Waits for a state, failing the test when it takes too long.
    pub async fn until(
        &self,
        what: &str,
        seconds: u64,
        wanted: impl Fn(&PlaybackSnapshot) -> bool,
    ) -> PlaybackSnapshot {
        let mut updates = self.engine.updates();
        let limit = Duration::from_secs(seconds);
        let found = tokio::time::timeout(limit, updates.wait_for(|s| wanted(s))).await;
        match found {
            Ok(snapshot) => snapshot.unwrap().clone(),
            Err(_) => panic!("no {what} in time: {:?}", self.engine.updates().borrow()),
        }
    }
}

/// A title with these sources, after its addon has answered.
pub async fn title(sources: &[(&str, String)], quality: Quality, test_links: bool) -> OpenTitle {
    let list: Vec<_> = sources
        .iter()
        .map(|(name, url)| json!({"name": name, "url": url}))
        .collect();
    let text = json!({
        "manifest": {"id": "x", "name": "x", "types": ["movie"], "resources": ["stream"]},
        "responses": {"/stream/movie/tt1.json": {"streams": list}}
    })
    .to_string();
    let input = parse_input(&text).unwrap();
    let AddonInput::Snippet(snippet) = &input else {
        panic!("not a snippet");
    };
    let addon = RouterAddon {
        transport: Arc::new(SnippetTransport::new(snippet.clone())),
        addon: InstalledAddon {
            install_id: "x".into(),
            manifest: Manifest::from_value(&snippet.manifest).unwrap(),
            input,
            enabled: true,
            tier: Tier::Primary,
            order: 1,
            timeout: Tier::Primary.default_timeout(),
            allow_probe: true,
            share_playback: false,
            share_library: false,
        },
    };
    let context = RankContext {
        plays: Plays {
            torrents: true,
            youtube: true,
        },
        quality,
        display_height: 1080,
        runtime: None,
        throughput_mbps: None,
        follow: None,
        filters: Filters::default(),
    };
    let session = Arc::new(StreamRouter::new().open("movie", "tt1", vec![addon], context.clone()));
    let mut updates = session.updates();
    updates
        .wait_for(|s| s.phase == Phase::Complete)
        .await
        .unwrap();
    let prober = Arc::new(HttpProber::new().unwrap());
    OpenTitle {
        preparer: Preparer::start(session.clone(), prober, test_links),
        session,
        runtime: None,
        context,
        resume_at: 0.0,
    }
}
