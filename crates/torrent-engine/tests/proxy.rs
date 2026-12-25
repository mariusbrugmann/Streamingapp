//! Nothing for a torrent may go past the proxy that was set.

mod common;

use std::{sync::Arc, time::Duration};

use common::{Seeder, Socks};
use media_core::player::{
    EngineState, FailReason, Proxy, ProxyState, TorrentRequest, TorrentRoute, TorrentStatus,
};
use tempfile::TempDir;
use tokio::{
    net::UdpSocket,
    time::{sleep, timeout},
};
use torrent_engine::{Limits, Opened, Options, TorrentEngine};

const LOGIN: (&str, &str) = ("me@home", "p\u{e4}ss w:/%25?#rd");

struct Setup {
    engine: Arc<TorrentEngine>,
    seeder: Seeder,
    _folder: TempDir,
}

/// The film is not in the network of everyone, but the app would look there.
async fn setup() -> Setup {
    let folder = TempDir::new().unwrap();
    let mut film: Vec<u8> = (0..6 << 20).map(|n: u32| ((n * 31) >> 7) as u8).collect();
    film[..4].copy_from_slice(&[0x1a, 0x45, 0xdf, 0xa3]);
    let path = folder.path().join("shared/film.mkv");
    std::fs::create_dir(path.parent().unwrap()).unwrap();
    std::fs::write(&path, film).unwrap();
    let engine = TorrentEngine::new(Options {
        folder: folder.path().join("stored"),
        limits: Limits {
            upload: None,
            disk_bytes: 1 << 40,
        },
        public_network: true,
        idle_after: Duration::from_secs(3600),
        keep_free: 0,
        keep_unused: Duration::from_secs(3600),
    });
    Setup {
        engine,
        seeder: Seeder::start(&path).await,
        _folder: folder,
    }
}

fn proxy(port: u16, login: Option<(&str, &str)>) -> Proxy {
    Proxy {
        host: "127.0.0.1".into(),
        port,
        login: login.map(|(name, password)| (name.into(), password.into())),
    }
}

impl Setup {
    /// Its tracker has a name that only the proxy can find.
    fn request(&self) -> TorrentRequest {
        TorrentRequest {
            info_hash: self.seeder.info_hash.clone(),
            file_idx: None,
            filename: None,
            trackers: vec![self.named_tracker()],
        }
    }

    fn named_tracker(&self) -> String {
        self.seeder.tracker.replace("127.0.0.1", "tracker.invalid")
    }

    async fn open(&self, request: &TorrentRequest) -> Result<Opened, FailReason> {
        let opened = timeout(Duration::from_secs(15), self.engine.open(request)).await;
        opened.expect("nothing came of it")
    }

    fn state(&self) -> TorrentStatus {
        *self.engine.status().borrow()
    }
}

async fn read(opened: &Opened, range: &str) -> reqwest::Result<usize> {
    let client = reqwest::Client::builder().no_proxy().build()?;
    let asked = client.get(opened.url()).header("Range", range);
    let asked = asked.timeout(Duration::from_secs(4));
    Ok(asked.send().await?.bytes().await?.len())
}

#[tokio::test(flavor = "multi_thread")]
async fn everything_goes_through_the_proxy() {
    let setup = setup().await;
    let socks = Socks::start(Some(LOGIN)).await;
    let proxy = proxy(socks.port, Some(LOGIN));
    setup.engine.set_route(TorrentRoute::Proxy(proxy));
    assert_eq!(setup.state().proxy, ProxyState::Unknown);
    let opened = setup.open(&setup.request()).await.unwrap();
    assert_eq!(read(&opened, "bytes=0-3999999").await.unwrap(), 4_000_000);
    let tracker = setup.named_tracker();
    let tracker = tracker.strip_prefix("http://").unwrap();
    let tracker = tracker.strip_suffix("/announce").unwrap().to_owned();
    let mut asked = socks.asked();
    asked.sort();
    // The seeder can be asked for twice: once for the list of files, once for the film.
    asked.dedup();
    assert_eq!(asked, [setup.seeder.address().to_string(), tracker]);
    let works = TorrentStatus {
        engine: EngineState::Running,
        proxy: ProxyState::Works,
    };
    assert_eq!(setup.state(), works);
}

#[tokio::test(flavor = "multi_thread")]
async fn udp_trackers_and_the_public_network_are_not_used() {
    let setup = setup().await;
    let socks = Socks::start(None).await;
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let mut request = setup.request();
    for scheme in ["udp", "UDP", "wss"] {
        let tracker = format!("{scheme}://{}/announce", udp.local_addr().unwrap());
        request.trackers.insert(0, tracker);
    }
    let route = TorrentRoute::Proxy(proxy(socks.port, None));
    setup.engine.set_route(route);
    let opened = setup.open(&request).await.unwrap();
    let heard = timeout(Duration::from_secs(3), udp.recv_from(&mut [0; 100])).await;
    assert!(heard.is_err(), "the tracker was asked directly");
    // Joining the public network leaves a list of who is in it.
    assert!(!setup.engine.uses_public_network());
    drop(opened);
    setup.engine.set_route(TorrentRoute::Direct);
    let mut request = setup.request();
    request.trackers = vec![setup.seeder.tracker.clone()];
    setup.open(&request).await.unwrap();
    assert!(setup.engine.uses_public_network());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_dead_proxy_never_goes_direct() {
    let setup = setup().await;
    let socks = Socks::start(None).await;
    let route = TorrentRoute::Proxy(proxy(socks.port, None));
    setup.engine.set_route(route);
    let mut request = setup.request();
    // Here, going past the proxy would work.
    request.trackers = vec![setup.seeder.tracker.clone()];
    let opened = setup.open(&request).await.unwrap();
    assert_eq!(setup.seeder.peers(), 1);
    let asked = setup.seeder.asked();
    socks.stop();
    assert!(read(&opened, "bytes=5000000-").await.is_err());
    sleep(Duration::from_secs(4)).await;
    assert_eq!((setup.seeder.peers(), setup.seeder.asked()), (0, asked));
    drop(opened);
    // Not the same one, whose first part is here already.
    let other = TorrentRequest {
        info_hash: "0".repeat(40),
        ..request
    };
    let again = setup.open(&other).await;
    assert_eq!(again.err(), Some(FailReason::ProxyFailed));
    assert_eq!(setup.state().proxy, ProxyState::Fails);
    assert_eq!((setup.seeder.peers(), setup.seeder.asked()), (0, asked));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_wrong_password_fails() {
    let setup = setup().await;
    let socks = Socks::start(Some(LOGIN)).await;
    for login in [None, Some(("me@home", "wrong"))] {
        let proxy = proxy(socks.port, login);
        let checked = setup.engine.check_proxy(&proxy).await;
        assert_eq!(checked, Err(FailReason::ProxyFailed));
        setup.engine.set_route(TorrentRoute::Proxy(proxy));
        let opened = setup.open(&setup.request()).await;
        assert_eq!(opened.err(), Some(FailReason::ProxyFailed));
    }
    let right = proxy(socks.port, Some(LOGIN));
    assert_eq!(setup.engine.check_proxy(&right).await, Ok(()));
    assert_eq!(socks.asked(), [] as [&str; 0], "a check asks for nobody");
}

#[tokio::test(flavor = "multi_thread")]
async fn only_udp_trackers_fail_at_once() {
    let setup = setup().await;
    let socks = Socks::start(None).await;
    let route = TorrentRoute::Proxy(proxy(socks.port, None));
    setup.engine.set_route(route);
    for trackers in [vec![], vec!["udp://127.0.0.1:9/announce".to_owned()]] {
        let request = TorrentRequest {
            trackers,
            ..setup.request()
        };
        let opened = timeout(Duration::from_secs(1), setup.engine.open(&request)).await;
        assert_eq!(opened.unwrap().err(), Some(FailReason::NoWayBehindProxy));
    }
    assert!(!setup.engine.is_running());
}

#[tokio::test(flavor = "multi_thread")]
async fn blocked_opens_nothing() {
    let setup = setup().await;
    setup.engine.set_route(TorrentRoute::Blocked);
    let mut request = setup.request();
    request.trackers = vec![setup.seeder.tracker.clone()];
    let opened = setup.open(&request).await;
    assert_eq!(opened.err(), Some(FailReason::ProxyFailed));
    assert!(!setup.engine.is_running());
    assert_eq!(setup.state().proxy, ProxyState::Fails);
    assert_eq!(setup.seeder.asked(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_route_ends_what_used_the_old_one() {
    let setup = setup().await;
    let mut request = setup.request();
    request.trackers = vec![setup.seeder.tracker.clone()];
    let opened = setup.open(&request).await.unwrap();
    assert!(opened.is_alive());
    let endless = TorrentRequest {
        info_hash: "0".repeat(40),
        ..request.clone()
    };
    let socks = Socks::start(None).await;
    let route = TorrentRoute::Proxy(proxy(socks.port, None));
    let change = async {
        sleep(Duration::from_millis(500)).await;
        setup.engine.set_route(route);
    };
    let (waiting, ()) = tokio::join!(setup.open(&endless), change);
    assert_eq!(waiting.err(), Some(FailReason::ProxyChanged));
    assert!(!opened.is_alive() && !setup.engine.is_running());
    sleep(Duration::from_secs(1)).await;
    assert_eq!(setup.seeder.peers(), 0, "the old connection is still there");
    let again = setup.open(&setup.request()).await.unwrap();
    assert!(again.is_alive());
    assert!(socks.asked().len() >= 2);
}
