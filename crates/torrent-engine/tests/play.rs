//! Plays from a second torrent client on this PC. No internet is needed.
//!
//! On a PC without IPv6, every test here also shows that torrents work without it.

mod common;

use std::{
    collections::HashSet,
    num::NonZeroU32,
    panic::Location,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock},
    time::{Duration, Instant},
};

use common::Seeder;
use librqbit::{AddTorrent, AddTorrentOptions, Session, SessionOptions};
use media_core::player::{FailReason, TorrentRequest, TorrentSource};
use reqwest::{Method, Response, StatusCode, header::RANGE};
use tempfile::TempDir;
use tokio::{
    io::AsyncReadExt,
    time::{sleep, timeout},
};
use torrent_engine::{Limits, Opened, Options, TorrentEngine};

const MB: usize = 1 << 20;

/// How a Matroska file starts.
const EBML: [u8; 4] = [0x1A, 0x45, 0xDF, 0xA3];

/// 40 MB in which no two places look the same, starting like a video.
static FILM: LazyLock<Vec<u8>> = LazyLock::new(|| film(40));

fn film(megabytes: usize) -> Vec<u8> {
    let words = (0..megabytes * MB / 8).map(|i| (i as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let mut film: Vec<u8> = words.flat_map(u64::to_le_bytes).collect();
    film[..4].copy_from_slice(&EBML);
    film
}

struct Setup {
    seeder: Seeder,
    engine: Arc<TorrentEngine>,
    dir: TempDir,
}

fn limit(disk_megabytes: usize) -> Limits {
    Limits {
        upload: None,
        disk_bytes: (disk_megabytes * MB) as u64,
    }
}

fn options(folder: PathBuf) -> Options {
    Options {
        folder,
        limits: limit(10 << 10),
        public_network: false,
        idle_after: Duration::from_secs(600),
        keep_free: 0,
        keep_unused: Duration::from_secs(3600),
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

#[track_caller]
fn within<T>(seconds: u64, work: impl Future<Output = T>) -> impl Future<Output = T> {
    let place = Location::caller();
    async move {
        match timeout(Duration::from_secs(seconds), work).await {
            Ok(result) => result,
            Err(_) => panic!("took more than {seconds} s at {place}"),
        }
    }
}

async fn eventually(what: &str, check: impl Fn() -> bool) {
    let started = Instant::now();
    while !check() {
        assert!(started.elapsed() < Duration::from_secs(5), "{what}");
        sleep(Duration::from_millis(20)).await;
    }
}

/// Puts a file where the folder is. A download that still runs can write in between.
async fn replace_with_file(folder: &Path) {
    eventually("the folder is still written to", || {
        let _ = std::fs::remove_dir_all(folder);
        std::fs::write(folder, "").is_ok()
    })
    .await;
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
    // The library decides which of them comes first.
    let setup = setup(&[("film.mkv", &FILM), ("extra.bin", &film(39))]).await;
    let _opened = setup.open().await;
    sleep(Duration::from_secs(1)).await;
    let fetched = setup.seeder.uploaded();
    // Opening reads one byte, and the library looks ahead while it does.
    assert!(fetched < 34 * MB as u64, "{fetched}");
    let stored = files_in(&setup.stored());
    let files: HashSet<_> = stored.iter().map(|n| n.split('-').next()).collect();
    assert_eq!(files.len(), 1, "{stored:?}");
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

/// The library lets go of a peer that has nothing to do, and a stream can start just then.
#[tokio::test(flavor = "multi_thread")]
async fn a_stream_calls_back_a_peer_that_is_leaving() {
    let setup = film_setup().await;
    let folder = setup.dir.path().join("direct");
    let options = SessionOptions {
        dht: None,
        disable_local_service_discovery: true,
        ..Default::default()
    };
    let session = Session::new_with_opts(folder, options).await.unwrap();
    for n in 0..120 {
        let options = AddTorrentOptions {
            only_files: Some(vec![]),
            initial_peers: Some(vec![setup.seeder.address()]),
            ..Default::default()
        };
        let torrent = AddTorrent::from_bytes(setup.seeder.torrent.clone());
        let added = session.add_torrent(torrent, Some(options)).await.unwrap();
        let handle = added.into_handle().unwrap();
        handle.wait_until_initialized().await.unwrap();
        let moment = Instant::now() + Duration::from_micros(n % 40 * 75);
        while Instant::now() < moment {
            tokio::task::yield_now().await;
        }
        let file = handle.with_metadata(|m| m.file_infos.iter().position(|f| f.len > 5));
        let mut stream = handle.clone().stream(file.unwrap().unwrap()).await.unwrap();
        within(5, stream.read_u8()).await.unwrap();
        drop(stream);
        session
            .delete(handle.info_hash().into(), true)
            .await
            .unwrap();
    }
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

/// The saved list of the network's nodes also names a port.
#[tokio::test(flavor = "multi_thread")]
async fn starts_when_the_saved_port_is_taken() {
    let mut setup = film_setup().await;
    let taken = std::net::UdpSocket::bind("[::]:0")
        .or_else(|_| std::net::UdpSocket::bind("0.0.0.0:0"))
        .unwrap();
    let port = taken.local_addr().unwrap().port();
    let (id, low, high) = ("1".repeat(40), "0".repeat(40), "f".repeat(40));
    let nodes = format!(
        r#"{{"addr":"0.0.0.0:{port}","table":{{"id":"{id}","size":0,"buckets":{{"data":[
        {{"bits":160,"start":"{low}","end_inclusive":"{high}","data":{{"Leaf":{{"nodes":[],
        "last_refreshed":"0s"}}}}}}],"size":0,"max_size":512}}}}}}"#
    );
    std::fs::write(setup.dir.path().join("torrent-nodes.json"), nodes).unwrap();
    setup.engine = TorrentEngine::new(Options {
        public_network: true,
        ..options(setup.stored())
    });
    setup.open().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn trackers_work_without_the_public_network() {
    let mut setup = film_setup().await;
    // Opening the list of nodes fails.
    let nodes = setup.dir.path().join("torrent-nodes.json");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&nodes, &nodes).unwrap();
    #[cfg(windows)]
    std::fs::create_dir(&nodes).unwrap();
    setup.engine = TorrentEngine::new(Options {
        public_network: true,
        ..options(setup.stored())
    });
    setup.open().await;
}

/// The player would follow a playlist to other addresses, whatever it is called.
#[tokio::test(flavor = "multi_thread")]
async fn a_playlist_that_is_called_a_video_is_refused() {
    let list = b"#EXTM3U\n#EXTINF:1,\nhttp://127.0.0.1:9/x\n";
    let setup = setup(&[("film.mkv", list), ("b.txt", b"b")]).await;
    let result = within(10, setup.engine.open(&setup.request())).await;
    assert_eq!(result.err(), Some(FailReason::NotVideo));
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

/// How much space the files take, in bytes.
fn size_of(folder: &Path) -> u64 {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        // On Windows, an entry has the size from before the file was opened.
        .map(|entry| match std::fs::metadata(entry.path()) {
            Ok(m) if m.is_dir() => size_of(&entry.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Reads everything from `at` on, and returns the most space that was used on the way.
async fn read_and_watch(opened: &Opened, film: &[u8], mut at: usize, stored: &Path) -> u64 {
    let mut response = get(opened, Some(&format!("bytes={at}-"))).await;
    let mut most = 0;
    let mut looked = Instant::now();
    while let Some(piece) = within(10, response.chunk()).await.unwrap() {
        assert!(piece == film[at..at + piece.len()], "wrong bytes at {at}");
        at += piece.len();
        if looked.elapsed() > Duration::from_millis(20) {
            most = most.max(size_of(stored));
            looked = Instant::now();
        }
    }
    assert_eq!(at, film.len());
    most
}

#[tokio::test(flavor = "multi_thread")]
async fn plays_a_film_larger_than_the_limit() {
    let big = film(300);
    let setup = setup(&[("film.mkv", &big)]).await;
    setup.engine.set_limits(limit(96));
    let opened = setup.open().await;
    let most = read_and_watch(&opened, &big, 0, &setup.stored()).await;
    assert!(most > 40 * MB as u64, "{most}");
    // A part or two can be added before the oldest are gone.
    assert!(most <= 144 * MB as u64, "{most}");
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_room_on_the_disk() {
    let big = film(400);
    let mut setup = setup(&[("film.mkv", &big)]).await;
    // Nothing is ever free enough, so it makes do with little.
    setup.engine = TorrentEngine::new(Options {
        keep_free: u64::MAX,
        ..options(setup.stored())
    });
    let opened = setup.open().await;
    let most = read_and_watch(&opened, &big, 0, &setup.stored()).await;
    assert!(most <= 304 * MB as u64, "{most}");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_full_disk_costs_other_torrents_their_data() {
    let setup = film_setup().await;
    let shared = setup.dir.path().join("other");
    std::fs::create_dir(&shared).unwrap();
    std::fs::write(shared.join("other.mkv"), &FILM[..]).unwrap();
    let seeder = Seeder::start(&shared).await;
    let other = TorrentRequest {
        info_hash: seeder.info_hash.clone(),
        trackers: vec![seeder.tracker.clone()],
        ..setup.request()
    };
    let opened = within(10, setup.engine.open(&other)).await.unwrap();
    bytes(&opened, "bytes=0-").await;
    drop(opened);

    let opened = setup.open().await;
    let mut response = get(&opened, None).await;
    within(10, response.chunk()).await.unwrap();
    // From now on nothing can be written for this one.
    std::fs::remove_dir_all(setup.stored().join("2")).unwrap();
    std::fs::write(setup.stored().join("2"), "").unwrap();
    let ended = async { while let Ok(Some(_)) = response.chunk().await {} };
    within(10, ended).await;
    drop(opened);
    assert!(setup.stored().join("1").exists());
    setup.open().await;
    assert!(!setup.stored().join("1").exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn drops_the_oldest_other_torrent_first() {
    let big = film(120);
    let first = setup(&[("film.mkv", &big)]).await;
    let mut seeders = Vec::new();
    let mut requests = vec![first.request()];
    for n in 0..2 {
        let shared = first.dir.path().join(format!("other{n}"));
        std::fs::create_dir(&shared).unwrap();
        std::fs::write(shared.join(format!("{n}.mkv")), &FILM[..]).unwrap();
        let seeder = Seeder::start(&shared).await;
        requests.push(TorrentRequest {
            info_hash: seeder.info_hash.clone(),
            trackers: vec![seeder.tracker.clone()],
            ..first.request()
        });
        seeders.push(seeder);
    }
    // Each of the small ones takes three parts, 48 MB, and the big one 128 MB.
    first.engine.set_limits(limit(200));
    for request in &requests[1..] {
        let opened = first.engine.open(request).await.unwrap();
        bytes(&opened, "bytes=0-").await;
    }
    let folders = || std::fs::read_dir(first.stored()).unwrap().count();
    assert_eq!(folders(), 2);
    let opened = first.engine.open(&requests[0]).await.unwrap();
    bytes(&opened, "bytes=0-").await;
    eventually("the oldest is still there", || folders() == 2).await;
    // The newer one was kept: it still plays with nobody to fetch it from.
    seeders[1].stop().await;
    let again = within(5, first.engine.open(&requests[2])).await.unwrap();
    assert!(bytes(&again, "bytes=0-99").await == FILM[..100]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lower_limit_applies_at_once() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-").await;
    drop(opened);
    assert!(setup.engine.disk_used() >= 48 * MB as u64);
    setup.engine.set_limits(limit(20));
    eventually("nothing was deleted", || size_of(&setup.stored()) == 0).await;
    assert_eq!(setup.engine.disk_used(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn keeps_to_the_upload_limit() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-").await;
    setup.engine.set_limits(Limits {
        upload: NonZeroU32::new(2_000_000),
        ..limit(1000)
    });
    setup.seeder.stop().await;
    let other = setup.dir.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let other = setup.seeder.another(&other).await;
    // Its progress can go back, when a piece that was half done is given to someone else.
    let got = || {
        let live = other.live();
        live.map_or(0, |live| live.stats_snapshot().fetched_bytes)
    };
    let started = Instant::now();
    while got() == 0 {
        assert!(started.elapsed() < Duration::from_secs(30), "nothing came");
        sleep(Duration::from_millis(50)).await;
    }
    let before = got();
    sleep(Duration::from_secs(3)).await;
    let rate = (got() - before) / 3;
    assert!((500_000..3_000_000).contains(&rate), "{rate}");
    assert!(opened.activity().upload_bps > 0);
}

async fn soon_deleted() -> Setup {
    let mut setup = film_setup().await;
    setup.engine = TorrentEngine::new(Options {
        keep_unused: Duration::from_secs(1),
        ..options(setup.stored())
    });
    setup
}

#[tokio::test(flavor = "multi_thread")]
async fn stopping_deletes_the_data() {
    let setup = soon_deleted().await;
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-").await;
    sleep(Duration::from_millis(1500)).await;
    assert!(size_of(&setup.stored()) > 0, "deleted during the film");
    drop(opened);
    eventually("data is left", || size_of(&setup.stored()) == 0).await;
    assert!(setup.engine.is_running(), "the next one starts sooner");
    let opened = setup.open().await;
    assert!(bytes(&opened, "bytes=0-99").await == FILM[..100]);
}

#[tokio::test(flavor = "multi_thread")]
async fn opening_again_in_time_keeps_the_data() {
    let setup = soon_deleted().await;
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-1048575").await;
    // Before closing it, because this can take longer than the data is kept.
    setup.seeder.stop().await;
    drop(opened);
    let opened = setup.open().await;
    sleep(Duration::from_millis(1500)).await;
    assert!(bytes(&opened, "bytes=0-1048575").await == FILM[..MB]);
}

#[tokio::test(flavor = "multi_thread")]
async fn two_open_files_keep_the_torrent() {
    let setup = soon_deleted().await;
    let (first, second) = (setup.open().await, setup.open().await);
    bytes(&first, "bytes=0-1048575").await;
    setup.seeder.stop().await;
    drop(first);
    sleep(Duration::from_millis(1500)).await;
    assert!(bytes(&second, "bytes=0-1048575").await == FILM[..MB]);
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_deletes_the_data() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-").await;
    setup.engine.shut_down();
    within(1, setup.engine.delete_all()).await;
    assert!(!setup.stored().exists());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_disk_that_cannot_be_written_has_a_reason() {
    let setup = soon_deleted().await;
    let opened = setup.open().await;
    let mut response = get(&opened, None).await;
    within(10, response.chunk()).await.unwrap();
    // From now on nothing can be written.
    replace_with_file(&setup.stored().join("1")).await;
    let ended = async { while let Ok(Some(_)) = response.chunk().await {} };
    within(10, ended).await;
    drop(opened);
    // Opening it again starts afresh, which works once there is room.
    let opened = setup.open().await;
    assert!(bytes(&opened, "bytes=0-99").await == FILM[..100]);
    drop(opened);

    replace_with_file(&setup.stored()).await;
    sleep(Duration::from_millis(1500)).await;
    let result = within(10, setup.engine.open(&setup.request())).await;
    assert_eq!(result.err(), Some(FailReason::DiskFault));
}

#[tokio::test(flavor = "multi_thread")]
async fn old_data_is_deleted_at_the_start() {
    let dir = tempfile::tempdir().unwrap();
    let stored = dir.path().join("torrents");
    std::fs::create_dir_all(stored.join("7")).unwrap();
    std::fs::write(stored.join("7/0-0"), "old").unwrap();
    std::fs::write(dir.path().join("other.txt"), "mine").unwrap();
    let _engine = TorrentEngine::new(options(stored.clone()));
    eventually("old data is left", || files_in(dir.path()) == ["other.txt"]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_the_network_when_idle() {
    let mut setup = film_setup().await;
    setup.engine = TorrentEngine::new(Options {
        idle_after: Duration::from_millis(300),
        ..options(setup.stored())
    });
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-").await;
    sleep(Duration::from_millis(600)).await;
    assert!(setup.engine.is_running());
    drop(opened);
    eventually("still running", || !setup.engine.is_running()).await;
    eventually("data is left", || size_of(&setup.stored()) == 0).await;
    let opened = setup.open().await;
    assert!(bytes(&opened, "bytes=0-99").await == FILM[..100]);
}

#[tokio::test(flavor = "multi_thread")]
async fn leaves_the_network_when_asked() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    setup.engine.leave_when_unused();
    sleep(Duration::from_millis(300)).await;
    assert!(setup.engine.is_running(), "it left during a film");
    drop(opened);
    eventually("still running", || !setup.engine.is_running()).await;
    // It is asked once, and does not count for the next film.
    drop(setup.open().await);
    sleep(Duration::from_millis(300)).await;
    assert!(setup.engine.is_running());
    // Also when nothing has been open for a while.
    setup.engine.leave_when_unused();
    eventually("still running", || !setup.engine.is_running()).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn forgetting_leaves_nothing_behind() {
    let setup = film_setup().await;
    let nodes = setup.dir.path().join("torrent-nodes.json");
    std::fs::write(&nodes, "{}").unwrap();
    // Before the first torrent too.
    within(2, setup.engine.forget()).await;
    assert!(!nodes.exists());
    std::fs::write(&nodes, "{}").unwrap();
    let opened = setup.open().await;
    bytes(&opened, "bytes=0-").await;
    // Stopping takes a moment.
    tokio::spawn(async move {
        sleep(Duration::from_millis(200)).await;
        drop(opened);
    });
    within(4, setup.engine.forget()).await;
    assert!(!setup.engine.is_running() && !nodes.exists());
    assert_eq!(size_of(&setup.stored()), 0);
    let opened = setup.open().await;
    assert!(bytes(&opened, "bytes=0-99").await == FILM[..100]);
}

#[tokio::test(flavor = "multi_thread")]
async fn shutting_down_is_quick() {
    let setup = film_setup().await;
    let opened = setup.open().await;
    setup.seeder.limit(Some(4_000_000));
    let mut response = get(&opened, Some("bytes=20000000-")).await;
    within(10, response.chunk()).await.unwrap();
    let unknown = TorrentRequest {
        info_hash: "a".repeat(40),
        ..setup.request()
    };
    let engine = setup.engine.clone();
    let search = tokio::spawn(async move { engine.open(&unknown).await.map(|_| ()) });
    sleep(Duration::from_millis(300)).await;

    let started = Instant::now();
    setup.engine.shut_down();
    assert!(started.elapsed() < Duration::from_millis(100));
    assert!(within(1, search).await.unwrap().is_err());
    sleep(Duration::from_millis(500)).await;
    assert_eq!(setup.seeder.peers(), 0);
    let (before, asked) = (setup.seeder.uploaded(), setup.seeder.asked());
    sleep(Duration::from_secs(2)).await;
    assert_eq!(setup.seeder.uploaded(), before);
    assert_eq!(setup.seeder.asked(), asked);
    let refused = within(1, setup.engine.open(&setup.request())).await;
    assert_eq!(refused.err(), Some(FailReason::TorrentUnavailable));
}

#[tokio::test(flavor = "multi_thread")]
async fn progress_starts_with_the_file_list() {
    let setup = film_setup().await;
    let hash = &setup.seeder.info_hash;
    assert!(setup.engine.progress(hash).is_none());
    let opened = setup.open().await;
    eventually("nobody is counted", || {
        let now = setup.engine.progress(hash);
        now.is_some_and(|now| now.peers == 1)
    })
    .await;
    assert!(setup.engine.progress("0").is_none());
    drop(opened);
}
