//! Serves a small generated clip over local HTTP. Needs `ffmpeg` on the PATH.

#![allow(dead_code)] // Each test file uses part of this.

use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    process::Command,
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{Receiver, channel},
    },
    thread,
    time::{Duration, Instant},
};

use media_core::player::{
    LoadRequest,
    PlayerEvent::{self, FirstFrame},
};
use player_mpv::{MpvPlayer, PlayerConfig};

const WAIT: Duration = Duration::from_secs(5);

pub fn clip() -> &'static [u8] {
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

/// Ten seconds of noise, a few megabytes. No player can have read all of it by looking ahead.
pub fn large_clip() -> &'static [u8] {
    static CLIP: OnceLock<Vec<u8>> = OnceLock::new();
    CLIP.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.mkv");
        let status = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=10:size=320x180:rate=25,noise=alls=100:allf=t")
            .args(["-preset", "ultrafast", "-b:v", "8M"])
            .arg(&path)
            .status()
            .expect("ffmpeg must be installed");
        assert!(status.success());
        fs::read(path).unwrap()
    })
}

/// The same picture with two audio and two subtitle tracks.
fn clip_with_tracks() -> &'static [u8] {
    static CLIP: OnceLock<Vec<u8>> = OnceLock::new();
    CLIP.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let subtitles = dir.path().join("a.srt");
        fs::write(&subtitles, "1\n00:00:00,000 --> 00:00:02,000\nHello\n").unwrap();
        let path = dir.path().join("clip.mkv");
        let status = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=3:size=320x180:rate=25")
            .args(["-f", "lavfi", "-i", "sine=duration=3", "-i"])
            .arg(&subtitles)
            .args([
                "-map", "0", "-map", "1", "-map", "1", "-map", "2", "-map", "2",
            ])
            .args([
                "-metadata:s:a:0",
                "language=eng",
                "-metadata:s:a:1",
                "language=ger",
            ])
            .args(["-metadata:s:a:1", "title=Kommentar, \"alt\""])
            .args(["-metadata:s:s:0", "language=eng"])
            .arg(&path)
            .status()
            .expect("ffmpeg must be installed");
        assert!(status.success());
        fs::read(path).unwrap()
    })
}

/// The same picture with a story and credits.
fn clip_with_chapters() -> &'static [u8] {
    static CLIP: OnceLock<Vec<u8>> = OnceLock::new();
    CLIP.get_or_init(|| {
        let dir = tempfile::tempdir().unwrap();
        let chapters = dir.path().join("chapters.txt");
        let chapter = |from: u32, to: u32, title: &str| {
            format!("[CHAPTER]\nTIMEBASE=1/1000\nSTART={from}\nEND={to}\ntitle={title}\n")
        };
        let text = [
            ";FFMETADATA1\n".to_owned(),
            chapter(0, 2000, "Story"),
            chapter(2000, 3000, "Credits"),
        ];
        fs::write(&chapters, text.concat()).unwrap();
        let path = dir.path().join("clip.mkv");
        let status = Command::new("ffmpeg")
            .args(["-loglevel", "error", "-f", "lavfi", "-i"])
            .arg("testsrc=duration=3:size=320x180:rate=25")
            .arg("-i")
            .arg(&chapters)
            .args(["-map_metadata", "1"])
            .arg(&path)
            .status()
            .expect("ffmpeg must be installed");
        assert!(status.success());
        fs::read(path).unwrap()
    })
}

pub type Requests = Arc<Mutex<Vec<Vec<String>>>>;

pub struct Server {
    port: u16,
    /// The header lines of every request, unchanged.
    pub requests: Requests,
}

impl Server {
    pub fn start() -> Server {
        clip();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let requests = Requests::default();
        let seen = requests.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let seen = seen.clone();
                thread::spawn(move || {
                    // The player may hang up at any time.
                    let _ = answer(stream, &seen);
                });
            }
        });
        Server { port, requests }
    }

    pub fn url(&self, path: &str) -> String {
        format!("http://127.0.0.1:{}{path}", self.port)
    }

    /// The header lines of the first request received since the last call.
    pub fn first_request(&self) -> Vec<String> {
        let mut requests = self.requests.lock().unwrap();
        let first = requests.first().cloned().unwrap_or_default();
        requests.clear();
        first
    }
}

fn answer(mut stream: TcpStream, seen: &Requests) -> std::io::Result<()> {
    let mut lines = BufReader::new(stream.try_clone()?).lines();
    let request = lines.next().unwrap_or(Ok(String::new()))?;
    let path = request.split(' ').nth(1).unwrap_or("").to_owned();
    let mut start = None;
    let mut headers = Vec::new();
    for line in lines {
        let line = line?;
        if line.is_empty() {
            break;
        }
        headers.push(line.clone());
        let line = line.to_ascii_lowercase();
        if let Some(range) = line.strip_prefix("range: bytes=") {
            start = range
                .split('-')
                .next()
                .and_then(|n| n.parse::<usize>().ok());
        }
    }
    seen.lock().unwrap().push(headers);
    match path.as_str() {
        "/clip.mkv" | "/tracks.mkv" | "/chapters.mkv" => {}
        "/forbidden" => {
            return stream.write_all(
                b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
        "/page" => {
            return stream.write_all(
                b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Length: 19\r\nConnection: close\r\n\r\n<html>login</html>\n",
            );
        }
        "/slow.mkv" => thread::sleep(Duration::from_secs(2)),
        _ => {
            return stream.write_all(
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
        }
    }
    let body = match path.as_str() {
        "/tracks.mkv" => clip_with_tracks(),
        "/chapters.mkv" => clip_with_chapters(),
        _ => clip(),
    };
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

pub struct Events(Receiver<PlayerEvent>);

impl Events {
    /// Collects events until one matches; panics after five seconds.
    pub fn wait_for(&self, wanted: impl Fn(&PlayerEvent) -> bool) -> Vec<PlayerEvent> {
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

    pub fn collect_for(&self, time: Duration) -> Vec<PlayerEvent> {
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

pub fn player() -> (MpvPlayer, Events) {
    player_with(&[("ao", "null")])
}

pub fn player_with(options: &[(&str, &str)]) -> (MpvPlayer, Events) {
    let (tx, rx) = channel();
    let config = PlayerConfig {
        window_handle: None,
        extra_options: [("vo", "null")]
            .iter()
            .chain(options)
            .map(|(name, value)| ((*name).into(), (*value).into()))
            .collect(),
    };
    let player = MpvPlayer::new(config, move |event| {
        let _ = tx.send(event);
    })
    .unwrap();
    (player, Events(rx))
}

pub fn request(address: &str) -> LoadRequest {
    LoadRequest::parse(address).unwrap()
}

pub fn first_frame(id: u64) -> impl Fn(&PlayerEvent) -> bool {
    move |e| matches!(e, FirstFrame { load_id } if *load_id == id)
}
