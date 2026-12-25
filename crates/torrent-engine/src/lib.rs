//! Plays torrents: finds the video, stores what is needed of it, and serves it to the player.

mod files;
mod parts;
mod server;
mod torrent;

use std::{
    collections::HashMap,
    net::UdpSocket,
    num::NonZeroU32,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, Session, SessionOptions,
    dht::DhtPersistenceConfig, limits::LimitsConfig,
};
use media_core::player::{FailReason, TorrentActivity, TorrentRequest};
use tokio::time::sleep;
use url::Url;

pub use files::choose_file;
use parts::Parts;
use server::{Route, Server};
use torrent::{Hold, Lease, Reader, Torrent};

/// How many files can be read at the same time, across all torrents.
const READERS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// In bytes per second.
    pub upload: Option<NonZeroU32>,
    pub disk_bytes: u64,
}

#[derive(Debug, Clone)]
pub struct Options {
    /// Belongs to the engine alone.
    pub folder: PathBuf,
    pub limits: Limits,
    /// Whether to look for people in the public network, and not only through trackers.
    pub public_network: bool,
    /// How long to stay in the network when nothing is open.
    pub idle_after: Duration,
}

/// Does nothing until the first torrent is opened. Must be used inside a Tokio runtime.
pub struct TorrentEngine {
    options: Options,
    limits: Mutex<Limits>,
    session: tokio::sync::Mutex<Option<Arc<Session>>>,
    server: tokio::sync::OnceCell<Server>,
    /// By hash.
    torrents: Mutex<HashMap<String, Arc<Torrent>>>,
    /// The number of the next folder.
    next: AtomicU64,
}

/// A torrent that is being played. Dropping it ends its address, and its traffic too unless
/// another file of it is open.
pub struct Opened {
    // Dropped in this order.
    route: Route,
    _hold: Hold,
    lease: Lease,
}

impl Opened {
    pub fn url(&self) -> Url {
        self.route.url()
    }

    pub fn activity(&self) -> TorrentActivity {
        self.lease.torrent().activity()
    }
}

impl TorrentEngine {
    pub fn new(options: Options) -> Arc<TorrentEngine> {
        Arc::new(TorrentEngine {
            limits: Mutex::new(options.limits),
            options,
            session: Default::default(),
            server: Default::default(),
            torrents: Default::default(),
            next: AtomicU64::new(1),
        })
    }

    /// Returns once the first byte has arrived, so the player never waits for people to be
    /// found. That can take for ever; dropping the future gives up.
    pub async fn open(self: &Arc<Self>, request: &TorrentRequest) -> Result<Opened, FailReason> {
        let unavailable = |_| FailReason::TorrentUnavailable;
        let session = self.session().await.map_err(unavailable)?;
        let server = self.server.get_or_try_init(Server::start).await;
        let server = server.map_err(|_| FailReason::TorrentUnavailable)?;
        let lease = self.lease(&session, request).await.map_err(unavailable)?;
        let torrent = lease.torrent();
        let files = torrent.files();
        let file = choose_file(files, request.file_idx, request.filename.as_deref())
            .ok_or(FailReason::TorrentUnavailable)?;
        let gone = |_| FailReason::TorrentUnavailable;
        let hold = Hold::new(torrent, file).await.map_err(gone)?;
        let mut first = Reader::new(torrent, file, 0);
        first.read(&mut [0]).await.map_err(gone)?;
        drop(first);
        let route = server.add(torrent, file, files[file].1);
        Ok(Opened {
            route: route.map_err(gone)?,
            _hold: hold,
            lease,
        })
    }

    async fn session(&self) -> anyhow::Result<Arc<Session>> {
        let mut session = self.session.lock().await;
        if let Some(session) = &*session {
            return Ok(session.clone());
        }
        let folder = self.options.folder.clone();
        let nodes = folder.with_file_name("torrent-nodes.json");
        let options = SessionOptions {
            dht: self.options.public_network.then(|| DhtSessionConfig {
                persistence: Some(DhtPersistenceConfig {
                    dump_interval: None,
                    config_filename: Some(nodes),
                }),
                ..Default::default()
            }),
            // The app only calls others, so Windows has nothing to ask about.
            listen: None,
            disable_local_service_discovery: true,
            ipv4_only: UdpSocket::bind("[::]:0").is_err(),
            runtime_worker_threads: Some(READERS),
            ratelimits: LimitsConfig {
                upload_bps: lock(&self.limits).upload,
                download_bps: None,
            },
            ..Default::default()
        };
        let new = Session::new_with_opts(folder, options).await?;
        Ok(session.insert(new).clone())
    }

    /// Finds the torrent, or goes on with it if it is known.
    async fn lease(
        &self,
        session: &Arc<Session>,
        request: &TorrentRequest,
    ) -> anyhow::Result<Lease> {
        let hash = &request.info_hash;
        loop {
            if let Some(torrent) = lock(&self.torrents).get(hash) {
                return Ok(torrent.lease());
            }
            let parts = self.new_parts();
            let options = add_options(&parts);
            let magnet = AddTorrent::from_url(magnet(request));
            match session.add_torrent(magnet, Some(options)).await? {
                // Nothing may be awaited before the lease exists: it stops the traffic when
                // this future is dropped.
                AddTorrentResponse::Added(_, handle) => {
                    let torrent = Torrent::new(session.clone(), handle, parts)?;
                    lock(&self.torrents).insert(hash.clone(), torrent.clone());
                    return Ok(torrent.lease());
                }
                // Another search for it ended just now, and is about to list it.
                _ => sleep(Duration::from_millis(10)).await,
            }
        }
    }

    fn new_parts(&self) -> Parts {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        Parts::new(
            self.options.folder.join(number.to_string()),
            Arc::new(|| {}),
        )
    }
}

impl Drop for TorrentEngine {
    fn drop(&mut self) {
        if let Some(session) = self.session.get_mut() {
            session.cancellation_token().cancel();
        }
    }
}

/// Nothing is selected, so only what is read gets downloaded.
fn add_options(parts: &Parts) -> AddTorrentOptions {
    use librqbit::storage::StorageFactoryExt;
    AddTorrentOptions {
        only_files: Some(Vec::new()),
        overwrite: true,
        output_folder: Some(parts.folder().to_string_lossy().into_owned()),
        storage_factory: Some(parts.clone().boxed()),
        ..Default::default()
    }
}

fn magnet(request: &TorrentRequest) -> String {
    let mut magnet = format!("magnet:?xt=urn:btih:{}", request.info_hash);
    for tracker in &request.trackers {
        magnet.push_str("&tr=");
        magnet.extend(url::form_urlencoded::byte_serialize(tracker.as_bytes()));
    }
    magnet
}

/// A panic while holding a lock leaves nothing half-changed here.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}
