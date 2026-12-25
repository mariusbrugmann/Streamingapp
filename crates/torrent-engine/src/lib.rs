//! Plays torrents: finds the video, stores what is needed of it, and serves it to the player.

mod files;
mod parts;
mod server;
mod torrent;

use std::{
    collections::HashMap,
    io,
    net::UdpSocket,
    num::NonZeroU32,
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, Session, SessionOptions,
    dht::DhtPersistenceConfig,
};
use media_core::player::{FailReason, OpenTorrent, TorrentActivity, TorrentRequest, TorrentSource};
use tokio::{
    sync::{Notify, watch},
    time::sleep,
};
use tokio_util::sync::CancellationToken;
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
    me: Weak<TorrentEngine>,
    options: Options,
    limits: Mutex<Limits>,
    session: Mutex<Option<Arc<Session>>>,
    /// Held while a session starts or ends.
    changing: tokio::sync::Mutex<()>,
    server: tokio::sync::OnceCell<Server>,
    /// By hash.
    torrents: Mutex<HashMap<String, Arc<Torrent>>>,
    /// The number of the next folder.
    next: AtomicU64,
    /// Told whenever more space is used, or less is allowed.
    space: Arc<Notify>,
    /// How many torrents are open or being opened.
    busy: watch::Sender<usize>,
    closed: CancellationToken,
    /// Once the folder is empty.
    emptied: CancellationToken,
}

struct Busy(watch::Sender<usize>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.send_modify(|n| *n -= 1);
    }
}

/// A torrent that is being played. Dropping it ends its address, and its traffic too unless
/// another file of it is open.
pub struct Opened {
    // Dropped in this order.
    route: Route,
    _hold: Hold,
    lease: Lease,
    _busy: Busy,
}

impl Opened {
    pub fn url(&self) -> Url {
        self.route.url()
    }

    pub fn activity(&self) -> TorrentActivity {
        self.lease.torrent().activity()
    }
}

impl OpenTorrent for Opened {
    fn url(&self) -> Url {
        self.url()
    }

    fn activity(&self) -> TorrentActivity {
        self.activity()
    }
}

#[async_trait]
impl TorrentSource for TorrentEngine {
    async fn open(&self, request: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        Ok(Arc::new(self.open(request).await?))
    }
}

impl TorrentEngine {
    /// Deletes what an earlier run left in the folder. That can be much, so it happens in the
    /// background, and the first torrent waits for it.
    pub fn new(options: Options) -> Arc<TorrentEngine> {
        let emptied = CancellationToken::new();
        let (folder, done) = (options.folder.clone(), emptied.clone().drop_guard());
        std::thread::spawn(move || {
            let _ = std::fs::remove_dir_all(folder);
            drop(done);
        });
        Arc::new_cyclic(|me| TorrentEngine {
            me: me.clone(),
            limits: Mutex::new(options.limits),
            options,
            session: Default::default(),
            server: Default::default(),
            torrents: Default::default(),
            next: AtomicU64::new(1),
            space: Default::default(),
            busy: watch::Sender::new(0),
            closed: CancellationToken::new(),
            emptied,
            changing: Default::default(),
        })
    }

    /// Returns once the first byte has arrived, so the player never waits for people to be
    /// found. That can take for ever; dropping the future gives up.
    pub async fn open(&self, request: &TorrentRequest) -> Result<Opened, FailReason> {
        self.busy.send_modify(|n| *n += 1);
        let busy = Busy(self.busy.clone());
        tokio::select! {
            biased;
            () = self.closed.cancelled() => Err(FailReason::TorrentUnavailable),
            opened = self.open_now(request, busy) => opened,
        }
    }

    async fn open_now(&self, request: &TorrentRequest, busy: Busy) -> Result<Opened, FailReason> {
        let session = self.session().await;
        let session = session.map_err(|_| FailReason::TorrentUnavailable)?;
        let server = self.server.get_or_try_init(Server::start).await;
        let server = server.map_err(|_| FailReason::TorrentUnavailable)?;
        let lease = self.lease(&session, request).await?;
        let torrent = lease.torrent();
        let gone = |e: io::Error| match e.kind() {
            io::ErrorKind::StorageFull => FailReason::DiskFull,
            _ => FailReason::TorrentUnavailable,
        };
        let files = torrent.files();
        let file = choose_file(files, request.file_idx, request.filename.as_deref())
            .ok_or(FailReason::TorrentUnavailable)?;
        let hold = Hold::new(torrent, file).await.map_err(gone)?;
        let mut first = Reader::new(torrent, file, 0);
        first.read(&mut [0]).await.map_err(gone)?;
        drop(first);
        let route = server.add(torrent, file, files[file].1);
        Ok(Opened {
            route: route.map_err(gone)?,
            _hold: hold,
            lease,
            _busy: busy,
        })
    }

    /// Applies at once.
    pub fn set_limits(&self, limits: Limits) {
        *lock(&self.limits) = limits;
        self.limit_upload();
        self.space.notify_one();
    }

    fn limit_upload(&self) {
        // The library cannot send a block at less than its size per second.
        let least = |n: NonZeroU32| n.max(NonZeroU32::new(16 << 10).expect("not zero"));
        let upload = lock(&self.limits).upload.map(least);
        if let Some(session) = &*lock(&self.session) {
            session.ratelimits.set_upload_bps(upload);
        }
    }

    /// In bytes. Can be up to 16 MB more per torrent than the files really take.
    pub fn disk_used(&self) -> u64 {
        lock(&self.torrents).values().map(|t| t.used()).sum()
    }

    /// Whether it takes part in the network.
    pub fn is_running(&self) -> bool {
        lock(&self.session).is_some()
    }

    /// Deletes all data. What is being played goes on, and is fetched again when needed.
    pub async fn clear(&self) {
        while self.delete_oldest().await {}
        let torrents: Vec<_> = lock(&self.torrents).values().cloned().collect();
        for torrent in torrents {
            torrent.restart(self.new_parts()).await;
        }
    }

    /// Ends all traffic for good, without waiting for anything. The data is deleted by the
    /// next engine for the same folder.
    pub fn shut_down(&self) {
        self.closed.cancel();
        for torrent in lock(&self.torrents).values() {
            torrent.stop();
        }
    }

    /// Deletes the torrent that has been unused for longest. Says whether there was one.
    async fn delete_oldest(&self) -> bool {
        let oldest = {
            let mut torrents = lock(&self.torrents);
            let unused = torrents.iter();
            let unused = unused.filter_map(|(hash, t)| Some((t.unused_since()?, hash.clone())));
            // Nobody can start using it again once it is off the list.
            unused.min().and_then(|(_, hash)| torrents.remove(&hash))
        };
        match oldest {
            Some(torrent) => torrent.delete().await,
            None => return false,
        }
        true
    }

    async fn make_space(&self) {
        while self.disk_used() > lock(&self.limits).disk_bytes {
            if self.delete_oldest().await {
                continue;
            }
            let torrents = lock(&self.torrents).values().cloned().collect::<Vec<_>>();
            let Some(largest) = torrents.into_iter().max_by_key(|t| t.used()) else {
                return;
            };
            largest.restart(self.new_parts()).await;
        }
    }

    /// Leaves the network unless something was opened in the meantime.
    async fn leave(&self) -> bool {
        let _changing = self.changing.lock().await;
        if *self.busy.borrow() > 0 {
            return false;
        }
        let session = lock(&self.session).take();
        while self.delete_oldest().await {}
        if let Some(session) = session {
            session.cancellation_token().cancel();
        }
        true
    }

    async fn session(&self) -> anyhow::Result<Arc<Session>> {
        let _changing = self.changing.lock().await;
        if let Some(session) = &*lock(&self.session) {
            return Ok(session.clone());
        }
        self.emptied.cancelled().await;
        let folder = self.options.folder.clone();
        std::fs::create_dir_all(&folder)?;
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
            cancellation_token: Some(self.closed.child_token()),
            ..Default::default()
        };
        let session = Session::new_with_opts(folder, options).await?;
        *lock(&self.session) = Some(session.clone());
        self.limit_upload();
        tokio::spawn(look_after(self.me.clone()));
        Ok(session)
    }

    /// Finds the torrent, or goes on with it if it is known.
    async fn lease(
        &self,
        session: &Arc<Session>,
        request: &TorrentRequest,
    ) -> Result<Lease, FailReason> {
        let hash = &request.info_hash;
        loop {
            let known = lock(&self.torrents).get(hash).map(|t| t.lease());
            if let Some(lease) = known {
                if lease.torrent().has_failed() {
                    lease.torrent().restart(self.new_parts()).await;
                }
                return Ok(lease);
            }
            let parts = self.new_parts();
            let options = add_options(&parts);
            let magnet = AddTorrent::from_url(magnet(request));
            let failed = |_| match parts.failed().is_cancelled() {
                true => FailReason::DiskFull,
                false => FailReason::TorrentUnavailable,
            };
            let added = session.add_torrent(magnet, Some(options)).await;
            match added.map_err(failed)? {
                // Nothing may be awaited before the lease exists: it stops the traffic when
                // this future is dropped.
                AddTorrentResponse::Added(_, handle) => {
                    let trackers = request.trackers.clone();
                    let torrent = Torrent::new(session.clone(), handle, parts.clone(), trackers);
                    let torrent = torrent.map_err(failed)?;
                    lock(&self.torrents).insert(hash.clone(), torrent.clone());
                    return Ok(torrent.lease());
                }
                // Another search for it ended just now, or its data is being deleted.
                _ => sleep(Duration::from_millis(10)).await,
            }
        }
    }

    fn new_parts(&self) -> Parts {
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        let space = self.space.clone();
        let grown = Arc::new(move || space.notify_one());
        Parts::new(self.options.folder.join(number.to_string()), grown)
    }
}

impl Drop for TorrentEngine {
    fn drop(&mut self) {
        self.closed.cancel();
    }
}

/// Keeps to the disk limit, and leaves the network when nothing is open for a while.
async fn look_after(engine: Weak<TorrentEngine>) {
    let Some((space, mut busy, closed, idle_after)) = engine.upgrade().map(|e| {
        let idle_after = e.options.idle_after;
        (
            e.space.clone(),
            e.busy.subscribe(),
            e.closed.clone(),
            idle_after,
        )
    }) else {
        return;
    };
    loop {
        let idle = *busy.borrow_and_update() == 0;
        let idled = tokio::select! {
            () = closed.cancelled() => return,
            () = space.notified() => false,
            _ = busy.changed() => continue,
            () = sleep(idle_after), if idle => true,
        };
        let Some(engine) = engine.upgrade() else {
            return;
        };
        if !idled {
            engine.make_space().await;
        } else if engine.leave().await {
            return;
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
