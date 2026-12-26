//! An app with a scripted player, for tests. Everything it says is checked for private text.

#![allow(dead_code)] // Each test file uses part of this.

pub mod play;

use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use media_app::{
    App, LinkError, LinkRegistration, NewVersion, ReadingPace, Services, TorrentControl,
    UpdateError, Updates,
    api::{About, AddonItem, AppError, AppEvent, AppSnapshot, Command, Reply},
};
use media_core::{
    database::Database,
    player::{
        FailReason, LoadRequest, OpenTorrent, Player, PlayerError, PlayerEvent, Proxy, ProxyState,
        SubtitleFile, SubtitleStyle, TorrentActivity, TorrentRequest, TorrentRoute, TorrentSource,
        TorrentStatus, TrackKind,
    },
    probe::{ProbeOk, Prober},
    registry::{SecretBox, SecretError},
};
use serde::Serialize;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::sync::{mpsc, watch};
use url::Url;
use wiremock::{Mock, MockServer, Request, ResponseTemplate, matchers::path};

pub const HASH: &str = "abcdef0123456789abcdef0123456789abcdef01";

/// Reversible and obviously not plain text.
pub struct FakeBox;
impl SecretBox for FakeBox {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
        Ok(plain.iter().map(|b| b ^ 0xA5).collect())
    }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
        self.seal(sealed)
    }
}

#[derive(Default)]
pub struct FakePlayer {
    pub loads: Mutex<Vec<LoadRequest>>,
    pub calls: Mutex<Vec<String>>,
    pub subtitles: Mutex<Vec<SubtitleFile>>,
}

impl FakePlayer {
    fn called(&self, call: String) -> Result<(), PlayerError> {
        self.calls.lock().unwrap().push(call);
        Ok(())
    }
}

impl Player for FakePlayer {
    fn load(&self, request: &LoadRequest) -> Result<u64, PlayerError> {
        let mut loads = self.loads.lock().unwrap();
        loads.push(request.clone());
        Ok(loads.len() as u64)
    }
    fn set_paused(&self, paused: bool) -> Result<(), PlayerError> {
        self.called(format!("paused {paused}"))
    }
    fn seek_to(&self, seconds: f64) -> Result<(), PlayerError> {
        self.called(format!("seek {seconds}"))
    }
    fn stop(&self) -> Result<(), PlayerError> {
        self.called("stop".into())
    }
    fn set_volume(&self, percent: u8) -> Result<(), PlayerError> {
        self.called(format!("volume {percent}"))
    }
    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.called(format!("muted {muted}"))
    }
    fn set_speed(&self, speed: f64) -> Result<(), PlayerError> {
        self.called(format!("speed {speed}"))
    }
    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), PlayerError> {
        self.called(format!("{kind:?} {id:?}"))
    }
    fn add_subtitle(&self, file: &SubtitleFile) -> Result<(), PlayerError> {
        self.subtitles.lock().unwrap().push(file.clone());
        self.called(format!("add {}", file.label))
    }
    fn set_subtitle_delay(&self, seconds: f64) -> Result<(), PlayerError> {
        self.called(format!("delay {seconds}"))
    }
    fn set_subtitle_scale(&self, scale: f64) -> Result<(), PlayerError> {
        self.called(format!("scale {scale}"))
    }
    fn set_hardware_decoding(&self, on: bool) -> Result<(), PlayerError> {
        self.called(format!("hardware {on}"))
    }
    fn set_subtitle_style(&self, style: SubtitleStyle) -> Result<(), PlayerError> {
        let SubtitleStyle { yellow, boxed } = style;
        self.called(format!("yellow {yellow} boxed {boxed}"))
    }
}

/// Opens any torrent at once, and notes what it was told.
#[derive(Default)]
pub struct FakeTorrents {
    pub opened: Mutex<Vec<TorrentRequest>>,
    pub calls: Mutex<Vec<String>>,
    pub routes: Mutex<Vec<TorrentRoute>>,
    pub proxy_fails: AtomicBool,
    /// Deleting never ends.
    pub disk_hangs: AtomicBool,
    pub status: watch::Sender<TorrentStatus>,
}

struct FakeTorrent;
impl OpenTorrent for FakeTorrent {
    fn url(&self) -> Url {
        "http://127.0.0.1:9/SECRET/torrent".parse().unwrap()
    }
    fn activity(&self) -> TorrentActivity {
        TorrentActivity {
            peers: 3,
            download_bps: 1_200_000,
            upload_bps: 40_000,
        }
    }

    fn is_alive(&self) -> bool {
        true
    }
}

#[async_trait]
impl TorrentSource for FakeTorrents {
    async fn open(&self, request: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        self.opened.lock().unwrap().push(request.clone());
        Ok(Arc::new(FakeTorrent))
    }

    fn progress(&self, _: &str) -> Option<TorrentActivity> {
        None
    }
}

#[async_trait]
impl TorrentControl for FakeTorrents {
    fn set_limits(&self, upload_kb: Option<u32>, disk_gb: u32) {
        let call = format!("limits {upload_kb:?} {disk_gb}");
        self.calls.lock().unwrap().push(call);
    }
    fn set_route(&self, route: TorrentRoute) {
        let proxy = match route {
            TorrentRoute::Direct => ProxyState::Off,
            TorrentRoute::Proxy(_) => ProxyState::Unknown,
            TorrentRoute::Blocked => ProxyState::Fails,
        };
        self.routes.lock().unwrap().push(route);
        self.status.send_modify(|now| now.proxy = proxy);
    }
    async fn check_proxy(&self, _: &Proxy) -> Result<(), FailReason> {
        self.status
            .send_modify(|now| now.proxy = ProxyState::Checking);
        let fails = self.proxy_fails.load(Ordering::Relaxed);
        let (proxy, result) = match fails {
            true => (ProxyState::Fails, Err(FailReason::ProxyFailed)),
            false => (ProxyState::Works, Ok(())),
        };
        self.status.send_modify(|now| now.proxy = proxy);
        result
    }
    fn status(&self) -> watch::Receiver<TorrentStatus> {
        self.status.subscribe()
    }
    fn leave_when_unused(&self) {
        self.calls.lock().unwrap().push("leave".into());
    }
    async fn forget(&self) {
        self.calls.lock().unwrap().push("forget".into());
    }
    fn shut_down(&self) {
        self.calls.lock().unwrap().push("shut down".into());
    }
    async fn delete_all(&self) {
        self.calls.lock().unwrap().push("delete all".into());
        if self.disk_hangs.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
    }
}

/// Every link works at once. Notes which were tested.
#[derive(Default)]
struct Working(Arc<Mutex<Vec<String>>>);
#[async_trait]
impl Prober for Working {
    async fn probe(&self, url: &Url, _: &[(String, String)]) -> Result<ProbeOk, FailReason> {
        let name = url.path().trim_start_matches("/SECRET/");
        self.0.lock().unwrap().push(name.to_owned());
        Ok(ProbeOk {
            ms: 50,
            resolved: url.clone(),
            keeps_headers: true,
        })
    }
}

/// Says whether the links open this app.
#[derive(Default)]
pub struct FakeLinks {
    pub calls: Mutex<Vec<bool>>,
    pub broken: AtomicBool,
}

impl LinkRegistration for FakeLinks {
    fn set(&self, on: bool) -> Result<(), LinkError> {
        if self.broken.load(Ordering::SeqCst) {
            return Err(LinkError);
        }
        self.calls.lock().unwrap().push(on);
        Ok(())
    }
}

/// Knows of no newer version unless told so.
#[derive(Default)]
pub struct FakeUpdates {
    pub newer: Mutex<Option<NewVersion>>,
    /// Said to every question.
    pub fault: Mutex<Option<UpdateError>>,
    /// Said at the end of every download.
    pub bad_file: Mutex<Option<UpdateError>>,
    /// Downloads get this far, and end at 100.
    pub percent: watch::Sender<u8>,
    pub asked: AtomicUsize,
    /// As without the owner's key.
    pub unsupported: bool,
}

#[async_trait]
impl Updates for FakeUpdates {
    fn is_supported(&self) -> bool {
        !self.unsupported
    }
    async fn find(&self) -> Result<Option<NewVersion>, UpdateError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        match *self.fault.lock().unwrap() {
            Some(fault) => Err(fault),
            None => Ok(self.newer.lock().unwrap().clone()),
        }
    }
    async fn download(
        &self,
        progress: &(dyn Fn(Option<u8>) + Send + Sync),
    ) -> Result<(), UpdateError> {
        let mut percent = self.percent.subscribe();
        progress(None);
        while *percent.borrow_and_update() < 100 {
            progress(Some(*percent.borrow()));
            percent.changed().await.unwrap();
        }
        self.bad_file.lock().unwrap().map_or(Ok(()), Err)
    }
    fn install(&self) -> Result<(), UpdateError> {
        unreachable!("the window does this")
    }
}

pub struct Rig {
    pub updates: Arc<FakeUpdates>,
    pub app: App,
    pub dir: Arc<TempDir>,
    pub player: Arc<FakePlayer>,
    pub torrents: Arc<FakeTorrents>,
    pub player_events: mpsc::UnboundedSender<PlayerEvent>,
    pub opened: Arc<Mutex<Vec<String>>>,
    pub tested: Arc<Mutex<Vec<String>>>,
    events: Arc<Mutex<Vec<AppEvent>>>,
    pub links: Arc<FakeLinks>,
}

/// Must be called inside a Tokio runtime.
pub fn rig() -> Rig {
    rig_in(Arc::new(TempDir::new().unwrap()))
}

/// Starts the app with the data already in `dir`.
pub fn rig_in(dir: Arc<TempDir>) -> Rig {
    rig_with(dir, Arc::default())
}

/// Leaves the lists of addons alone, so that a test sees only its own requests.
pub fn rig_with(dir: Arc<TempDir>, updates: Arc<FakeUpdates>) -> Rig {
    let never = ReadingPace {
        first: Duration::from_secs(3600),
        ..ReadingPace::default()
    };
    rig_reading(dir, updates, never)
}

pub fn rig_reading(dir: Arc<TempDir>, updates: Arc<FakeUpdates>, reading: ReadingPace) -> Rig {
    let (player_events, player_events_out) = mpsc::unbounded_channel();
    let player = Arc::new(FakePlayer::default());
    let torrents = Arc::new(FakeTorrents::default());
    let opened = Arc::new(Mutex::new(Vec::new()));
    let prober = Working::default();
    let tested = prober.0.clone();
    let links = Arc::new(FakeLinks::default());
    let events = Arc::new(Mutex::new(Vec::new()));
    std::fs::create_dir_all(dir.path().join("downloads")).unwrap();
    let services = Services {
        reading,
        database: Database::open(&Path::new(dir.path()).join("app.db")).unwrap(),
        secrets: Arc::new(FakeBox),
        player: player.clone(),
        player_events: player_events_out,
        torrents: torrents.clone(),
        prober: Arc::new(prober),
        open_in_browser: Arc::new({
            let opened = opened.clone();
            move |url: &Url| opened.lock().unwrap().push(url.to_string())
        }),
        display_height: 1080,
        cache_dir: dir.path().join("cache"),
        downloads: Some(dir.path().join("downloads")),
        links: links.clone(),
        updates: updates.clone(),
        notices: dir.path().join("notices.json"),
        about: About {
            version: "9.8.7".into(),
            player_version: "test player 6.5".into(),
            torrent_engine_version: "1.2.3".into(),
        },
    };
    let app = App::new(services, {
        let events = events.clone();
        move |event| {
            public(&event);
            events.lock().unwrap().push(event);
        }
    })
    .unwrap();
    Rig {
        updates,
        app,
        dir,
        player,
        torrents,
        player_events,
        opened,
        tested,
        links,
        events,
    }
}

/// Fails when something meant for the interface holds a private part.
fn public(value: &impl Serialize) {
    let text = serde_json::to_string(value).unwrap();
    assert!(!text.contains("SECRET"), "{text}");
    assert!(!text.contains(HASH), "{text}");
}

impl Rig {
    /// All that is saved, with the files that SQLite puts beside the database.
    pub fn saved(&self) -> String {
        let names = ["app.db", "app.db-wal", "app.db-journal"];
        let files = names.map(|name| std::fs::read(self.dir.path().join(name)));
        let data = files.into_iter().flatten().flatten().collect::<Vec<u8>>();
        assert!(!data.is_empty());
        String::from_utf8_lossy(&data).into_owned()
    }

    /// Changes these parts of the settings, and keeps the others.
    pub async fn set(&self, parts: Value) -> Result<Reply, AppError> {
        let mut settings = serde_json::to_value(self.snapshot().await.settings).unwrap();
        for (part, values) in parts.as_object().unwrap() {
            let Some(values) = values.as_object() else {
                settings[part] = values.clone();
                continue;
            };
            for (name, value) in values {
                settings[part][name] = value.clone();
            }
        }
        self.send(json!({"type": "updateSettings", "settings": settings}))
            .await
    }

    pub async fn send(&self, command: Value) -> Result<Reply, AppError> {
        let command: Command = serde_json::from_value(command).unwrap();
        let result = self.app.dispatch(command).await;
        match &result {
            Ok(reply) => public(reply),
            Err(error) => public(error),
        }
        result
    }

    pub async fn ok(&self, command: Value) -> Reply {
        self.send(command.clone())
            .await
            .unwrap_or_else(|e| panic!("{command}: {e:?}"))
    }

    pub async fn error(&self, command: Value) -> AppError {
        match self.send(command.clone()).await {
            Ok(reply) => panic!("{command} succeeded: {reply:?}"),
            Err(error) => error,
        }
    }

    pub async fn snapshot(&self) -> AppSnapshot {
        match self.ok(json!({"type": "getSnapshot"})).await {
            Reply::Snapshot { snapshot } => snapshot,
            other => panic!("{other:?}"),
        }
    }

    pub async fn addons(&self) -> Vec<AddonItem> {
        self.snapshot().await.addons
    }

    pub async fn install(&self, text: &str) -> AddonItem {
        match self
            .ok(json!({"type": "installAddon", "target": {"type": "text", "text": text}}))
            .await
        {
            Reply::Addon { addon } => addon,
            other => panic!("{other:?}"),
        }
    }

    pub fn events(&self) -> Vec<AppEvent> {
        self.events.lock().unwrap().clone()
    }

    pub fn take_events(&self) -> Vec<AppEvent> {
        std::mem::take(&mut *self.events.lock().unwrap())
    }

    /// Waits until some event so far is wanted.
    pub async fn event<T>(&self, mut wanted: impl FnMut(&AppEvent) -> Option<T>) -> T {
        for _ in 0..500 {
            if let Some(found) = self.events().iter().find_map(&mut wanted) {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("no such event in {:#?}", self.events());
    }
}

/// An addon whose address holds a private part.
pub struct Addon(pub MockServer, AtomicU8);

impl Addon {
    pub async fn start(manifest: Value) -> Addon {
        let addon = Addon(MockServer::start().await, AtomicU8::new(255));
        addon.reply("/manifest.json", manifest).await;
        addon
    }

    pub async fn reply(&self, at: &str, body: Value) {
        self.answer(at, ResponseTemplate::new(200).set_body_json(body))
            .await;
    }

    /// Later answers for the same path replace earlier ones.
    pub async fn answer(&self, at: &str, template: ResponseTemplate) {
        Mock::given(path(format!("/SECRET{at}")))
            .respond_with(template)
            // Lower numbers win.
            .with_priority(self.1.fetch_sub(1, Ordering::Relaxed))
            .mount(&self.0)
            .await;
    }

    pub fn address(&self) -> String {
        format!("{}/SECRET/manifest.json", self.0.uri())
    }

    /// The paths asked for so far, without the private part.
    pub async fn asked(&self) -> Vec<String> {
        let requests: Vec<Request> = self.0.received_requests().await.unwrap();
        requests
            .iter()
            .map(|r| r.url.path().trim_start_matches("/SECRET").to_owned())
            .collect()
    }
}

pub fn manifest(name: &str, more: Value) -> Value {
    let mut manifest = json!({
        "id": "org.test", "name": name, "version": "1.2.3", "types": ["movie", "series"],
        "resources": ["stream", "meta", "catalog"], "catalogs": [],
    });
    for (key, value) in more.as_object().unwrap() {
        manifest[key] = value.clone();
    }
    manifest
}
