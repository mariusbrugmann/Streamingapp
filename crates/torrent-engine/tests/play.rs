//! Plays from a second torrent client on this PC. No internet is needed.
//!
//! On a PC without IPv6, every test here also shows that torrents work without it.

mod common;

use std::{
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use common::Seeder;
use media_core::player::{FailReason, TorrentRequest};
use reqwest::{Method, Response, StatusCode, header::RANGE};
use tempfile::TempDir;
use tokio::time::{sleep, timeout};
use torrent_engine::{Limits, Opened, Options, TorrentEngine};

const MB: usize = 1 << 20;

/// 40 MB in which no two places look the same.
static FILM: LazyLock<Vec<u8>> = LazyLock::new(|| film(40));

fn film(megabytes: usize) -> Vec<u8> {
    let words = (0..megabytes * MB / 8).map(|i| (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    words.flat_map(u64::to_le_bytes).collect()
}

struct Setup {
    seeder: Seeder,
    engine: Arc<TorrentEngine>,
    dir: TempDir,
}

fn options(folder: PathBuf) -> Options {
    Options {
        folder,
        limits: Limits {
            upload: None,
            disk_bytes: 10 << 30,
        },
        public_network: false,
        idle_after: Duration::from_secs(600),
    }
}

/// Shares these files as one torrent.
async fn setup(files: &[(&str, &[u8])]) -> Setup {
    let dir = tempfile::tempdir().unwrap();
    let shared = dir.path().join("shared");
    for (name, content) in files {
        let path = shared.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, content).unwrap();
    }
    Setup {
        seeder: Seeder::start(&shared).await,
        engine: TorrentEngine::new(options(dir.path().join("torrents"))),
        dir,
    }
}

async fn film_setup() -> Setup {
    setup(&[("film.mkv", &FILM), ("notes.txt", b"notes")]).await
}

impl Setup {
    fn request(&self) -> TorrentRequest {
        TorrentRequest {
            info_hash: self.seeder.info_hash.clone(),
            file_idx: None,
            filename: None,
            trackers: vec![self.seeder.tracker.clone()],
        }
    }

    async fn open(&self) -> Opened {
        within(10, self.engine.open(&self.request())).await.unwrap()
    }

    fn stored(&self) -> PathBuf {
        self.dir.path().join("torrents")
    }
}

async fn within<T>(seconds: u64, work: impl Future<Output = T>) -> T {
    let limit = Duration::from_secs(seconds);
    timeout(limit, work).await.expect("took too long")
}

async fn eventually(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(5), "{what}");
        sleep(Duration::from_millis(20)).await;
    }
}

async fn get(opened: &Opened, range: Option<&str>) -> Response {
    let mut request = reqwest::Client::new().get(opened.url());
    if let Some(range) = range {
        request = request.header(RANGE, range);
    }
    within(10, request.send()).await.unwrap()
}

async fn bytes(opened: &Opened, range: &str) -> Vec<u8> {
    let response = get(opened, Some(range)).await;
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    within(20, response.bytes()).await.unwrap().to_vec()
}

fn files_in(folder: &Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
        if entry.path().is_dir() {
            found.extend(files_in(&entry.path()));
        } else {
            found.push(entry.file_name().into_string().unwrap());
        }
    }
    found.sort();
    found
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_the_whole_file() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    let response = get(&opened, None).await;
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["content-length"], FILM.len().to_string());
    assert_eq!(response.headers()["accept-ranges"], "bytes");
    assert_eq!(
        response.headers()["content-type"],
        "application/octet-stream"
    );
    assert!(within(20, response.bytes()).await.unwrap() == FILM[..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn serves_ranges() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    let len = FILM.len();
    for (range, from, to) in [
        ("bytes=0-0", 0, 1),
        ("bytes=39000000-", 39_000_000, len),
        ("bytes=-500", len - 500, len),
        ("bytes=5-9999999999", 5, len),
    ] {
        let response = get(&opened, Some(range)).await;
        assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT, "{range}");
        let expected = format!("bytes {from}-{}/{len}", to - 1);
        assert_eq!(response.headers()["content-range"], expected);
        assert_eq!(
            response.headers()["content-length"],
            (to - from).to_string()
        );
        assert!(within(20, response.bytes()).await.unwrap() == FILM[from..to]);
    }
    // Anything else asks for the whole file.
    let response = get(&opened, Some("bytes=1-2,5-6")).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test(flavor = "multi_thread")]
async fn refuses_a_range_past_the_end() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    let len = FILM.len();
    for range in [format!("bytes={len}-"), "bytes=-0".into()] {
        let response = get(&opened, Some(&range)).await;
        assert_eq!(response.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            response.headers()["content-range"],
            format!("bytes */{len}")
        );
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_only_its_own_path() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    let url = opened.url();
    assert_eq!(url.host_str(), Some("127.0.0.1"));
    assert!(url.path().len() > 32, "{}", url.path());
    let status = async |path: &str| {
        let mut other = url.clone();
        other.set_path(path);
        reqwest::get(other).await.unwrap().status()
    };
    for path in ["/", "/00000000000000000000000000000000", "/film.mkv"] {
        assert_eq!(status(path).await, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(status(url.path()).await, StatusCode::OK);
    drop(opened);
    assert_eq!(status(url.path()).await, StatusCode::NOT_FOUND);
}

#[tokio::test(flavor = "multi_thread")]
async fn answers_only_get_and_head() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    let client = reqwest::Client::new();
    let send = |method| client.request(method, opened.url()).send();
    let refused = send(Method::POST).await.unwrap().status();
    assert_eq!(refused, StatusCode::METHOD_NOT_ALLOWED);
    let head = send(Method::HEAD).await.unwrap();
    assert_eq!(head.status(), StatusCode::OK);
    assert_eq!(head.headers()["content-length"], FILM.len().to_string());
}

#[tokio::test(flavor = "multi_thread")]
async fn two_readers_at_once() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    let (start, end) = tokio::join!(
        bytes(&opened, "bytes=0-20000000"),
        bytes(&opened, "bytes=-9000000"),
    );
    assert!(start == FILM[..=20_000_000]);
    assert!(end == FILM[FILM.len() - 9_000_000..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn fetches_nothing_that_is_not_read() {
    let setup = film_setup().await;
    let _opened = setup.open().await;
    sleep(Duration::from_secs(1)).await;
    let fetched = setup.seeder.uploaded();
    // Opening reads one byte, and the library looks ahead while it does.
    assert!(fetched < 34 * MB as u64, "{fetched}");
    assert!(
        files_in(&setup.stored())
            .iter()
            .all(|n| n.starts_with("0-"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_player_that_leaves_ends_the_fetching() {
    let big = film(120);
    let setup = setup(&[("film.mkv", &big)]).await;
    let opened = setup.open().await;
    setup.seeder.limit(Some(8_000_000));
    let mut response = get(&opened, Some("bytes=80000000-")).await;
    within(10, response.chunk()).await.unwrap();
    drop(response);
    sleep(Duration::from_secs(1)).await;
    let before = setup.seeder.uploaded();
    sleep(Duration::from_secs(1)).await;
    assert!(setup.seeder.uploaded() - before < 2 * MB as u64);
}

#[tokio::test(flavor = "multi_thread")]
async fn waits_through_a_silence() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    // A piece of 1 MB takes a minute at this speed, so nothing arrives.
    setup.seeder.limit(Some(17_000));
    let url = opened.url();
    let reading = tokio::spawn(async move { reqwest::get(url).await.unwrap().bytes().await });
    sleep(Duration::from_secs(12)).await;
    assert!(!reading.is_finished());
    setup.seeder.limit(None);
    let all = within(20, reading).await.unwrap().unwrap();
    assert!(all == FILM[..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_stops_all_traffic() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    setup.seeder.limit(Some(4_000_000));
    let mut response = get(&opened, Some("bytes=20000000-")).await;
    within(10, response.chunk()).await.unwrap();
    assert_eq!(opened.activity().peers, 1);
    drop(opened);
    sleep(Duration::from_millis(500)).await;
    assert_eq!(setup.seeder.peers(), 0);
    let before = setup.seeder.uploaded();
    sleep(Duration::from_secs(1)).await;
    assert_eq!(setup.seeder.uploaded(), before);
    // The player is not left waiting.
    while let Ok(Some(_)) = within(5, response.chunk()).await {}
}

#[tokio::test(flavor = "multi_thread")]
async fn reopening_uses_what_is_there() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-1048575").await;
    drop(opened);
    setup.seeder.stop().await;
    let opened = setup.open().await;
    assert!(bytes(&opened, "bytes=0-1048575").await == FILM[..MB]);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_files_of_one_torrent() {
    let second = film(3);
    let setup = setup(&[("a.mkv", &FILM), ("b.mkv", &second)]).await;
    let ask = |name: &str| TorrentRequest {
        filename: Some(name.into()),
        ..setup.request()
    };
    let (ask_a, ask_b) = (ask("a.mkv"), ask("b.mkv"));
    let (a, b) = tokio::join!(setup.engine.open(&ask_a), setup.engine.open(&ask_b));
    let (a, b) = (a.unwrap(), b.unwrap());
    assert!(bytes(&a, "bytes=0-99").await == FILM[..100]);
    drop(a);
    assert!(bytes(&b, "bytes=2000000-").await == second[2_000_000..]);
}

#[tokio::test(flavor = "multi_thread")]
async fn gives_up_a_search_when_dropped() {
    let setup = film_setup().await;
    let request = TorrentRequest {
        info_hash: "a".repeat(40),
        ..setup.request()
    };
    let search = setup.engine.open(&request);
    assert!(timeout(Duration::from_secs(2), search).await.is_err());
    let asked = setup.seeder.asked();
    assert!(asked > 0);
    sleep(Duration::from_secs(3)).await;
    assert!(setup.seeder.asked() <= asked + 1);
    let asked = setup.seeder.asked();
    sleep(Duration::from_secs(2)).await;
    assert_eq!(setup.seeder.asked(), asked);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_torrent_nobody_can_know_fails_at_once() {
    let setup = film_setup().await;
    let request = TorrentRequest {
        trackers: vec![],
        ..setup.request()
    };
    let result = within(2, setup.engine.open(&request)).await;
    assert_eq!(result.err(), Some(FailReason::TorrentUnavailable));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_torrent_without_a_video_is_refused() {
    let setup = setup(&[("list.m3u", b"http://a.example/x"), ("b.txt", b"b")]).await;
    let result = within(10, setup.engine.open(&setup.request())).await;
    assert_eq!(result.err(), Some(FailReason::TorrentUnavailable));
    eventually("it is still connected", || setup.seeder.peers() == 0).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn starts_without_internet() {
    let mut setup = film_setup().await;
    setup.engine = TorrentEngine::new(Options {
        public_network: true,
        ..options(setup.stored())
    });
    let opened = setup.open().await;
    assert!(bytes(&opened, "bytes=0-99").await == FILM[..100]);
}

/// With enough read ahead, the library lets its peers sleep for 5 s. A jump must wake them.
#[tokio::test(flavor = "multi_thread")]
async fn a_jump_does_not_wait_for_sleeping_peers() {
    let big = film(300);
    let setup = setup(&[("film.mkv", &big)]).await;
    let opened = setup.open().await;
    let mut slowest = Duration::ZERO;
    for at in [50 * MB, 150 * MB, 250 * MB, 100 * MB] {
        // This keeps a reader waiting, so that everything ahead of it is fetched.
        let mut response = get(&opened, Some(&format!("bytes={at}-"))).await;
        let started = Instant::now();
        let first = within(10, response.chunk()).await.unwrap().unwrap();
        slowest = slowest.max(started.elapsed());
        assert!(first == big[at..at + first.len()]);
        sleep(Duration::from_millis(1200)).await;
    }
    assert!(slowest < Duration::from_secs(1), "{slowest:?}");
}
