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
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use async_trait::async_trait;
use librqbit::{
    AddTorrent, AddTorrentOptions, AddTorrentResponse, DhtSessionConfig, Session, SessionOptions,
    dht::DhtPersistenceConfig,
};
use media_core::player::{FailReason, OpenTorrent, TorrentActivity, TorrentRequest, TorrentSource};
use tokio::{
    sync::{Notify, watch},
    task::JoinSet,
    time::{sleep, sleep_until, timeout},
};
use tokio_util::sync::CancellationToken;
use url::Url;

pub use files::choose_file;
use files::{START, starts_like_a_video};
use parts::Parts;
use server::{Route, Server};
use torrent::{Hold, Lease, Reader, Torrent};

/// How many files can be read at the same time, across all torrents.
const READERS: usize = 32;
/// What torrents may always use, in bytes. With less, a film would start afresh all the time.
const LEAST_SPACE: u64 = 256 << 20;
const FORGET_FOR: Duration = Duration::from_secs(5);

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
    /// In bytes: how much of the disk to leave to others, if there is a choice.
    pub keep_free: u64,
    /// How long the data of a torrent stays after its last use, for opening it once more.
    pub keep_unused: Duration,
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
    /// Whether to leave the network without waiting for the next torrent.
    unused: AtomicBool,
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

    fn progress(&self, info_hash: &str) -> Option<TorrentActivity> {
        let torrents = lock(&self.torrents);
        torrents.get(info_hash).map(|torrent| torrent.activity())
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
            unused: AtomicBool::new(false),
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
        self.unused.store(false, Ordering::Relaxed);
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
        let gone = |e: io::Error| {
            let reason = e.get_ref().and_then(|e| e.downcast_ref());
            reason.copied().unwrap_or(FailReason::TorrentUnavailable)
        };
        let files = torrent.files();
        let file = choose_file(files, request.file_idx, request.filename.as_deref())
            .ok_or(FailReason::TorrentUnavailable)?;
        let hold = Hold::new(torrent, file).await.map_err(gone)?;
        let mut first = Reader::new(torrent, file, 0);
        let mut start = [0; START];
        let mut known = 0;
        while known < START {
            match first.read(&mut start[known..]).await.map_err(gone)? {
                0 => break,
                n => known += n,
            }
        }
        drop(first);
        if !starts_like_a_video(&start[..known]) {
            return Err(FailReason::NotVideo);
        }
        let route = server.add(torrent, file, files[file].1);
        Ok(Opened {
            route: route.map_err(gone)?,
            _hold: hold,
            lease,
            _busy: busy,
        })
    }

    /// Leaves the network as soon as nothing is open.
    pub fn leave_when_unused(&self) {
        self.unused.store(true, Ordering::Relaxed);
        self.space.notify_one();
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

    /// Leaves the network as soon as nothing is open, and forgets who took part in it. To be
    /// called after playback has stopped, so that this takes only a moment.
    pub async fn forget(&self) {
        self.leave_when_unused();
        let left = async {
            while self.is_running() {
                sleep(Duration::from_millis(10)).await;
            }
        };
        // Whatever is still open is deleted when it ends.
        if timeout(FORGET_FOR, left).await.is_ok() {
            let _changing = self.changing.lock().await;
            if !self.is_running() {
                let _ = std::fs::remove_file(self.nodes());
            }
        }
    }

    /// Lists others in the network, so that joining it again is quick.
    fn nodes(&self) -> PathBuf {
        self.options.folder.with_file_name("torrent-nodes.json")
    }

    /// Ends all traffic for good, without waiting for anything.
    pub fn shut_down(&self) {
        self.closed.cancel();
        for torrent in lock(&self.torrents).values() {
            torrent.stop();
        }
    }

    /// To be called after [`TorrentEngine::shut_down`]. What it cannot delete, the next engine
    /// for the same folder does.
    pub async fn delete_all(&self) {
        let torrents = std::mem::take(&mut *lock(&self.torrents));
        let mut deleting: JoinSet<_> = torrents.into_values().map(Torrent::delete).collect();
        while deleting.join_next().await.is_some() {}
        let folder = self.options.folder.clone();
        let _ = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(folder)).await;
    }

    /// When the next torrent has been unused for so long that its data goes.
    fn next_deletion(&self) -> Option<Instant> {
        let torrents = lock(&self.torrents);
        let oldest = torrents.values().filter_map(|t| t.unused_since()).min()?;
        oldest.checked_add(self.options.keep_unused)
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

    /// How much torrents may use now: up to the limit, but not the last of the disk.
    fn allowed(&self, used: u64) -> u64 {
        let limit = lock(&self.limits).disk_bytes;
        let Ok(free) = fs4::available_space(&self.options.folder) else {
            return limit;
        };
        let room = (used + free).saturating_sub(self.options.keep_free);
        limit.min(room.max(LEAST_SPACE))
    }

    async fn make_space(&self) {
        loop {
            let used = self.disk_used();
            if used <= self.allowed(used) {
                return;
            }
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
        std::fs::create_dir_all(&self.options.folder)?;
        let session = match self.options.public_network {
            true => match self.start_session(true).await {
                Ok(session) => session,
                // Most torrents name trackers, and do not need the public network.
                Err(_) => self.start_session(false).await?,
            },
            false => self.start_session(false).await?,
        };
        *lock(&self.session) = Some(session.clone());
        self.limit_upload();
        tokio::spawn(look_after(self.me.clone()));
        Ok(session)
    }

    async fn start_session(&self, public_network: bool) -> anyhow::Result<Arc<Session>> {
        let folder = self.options.folder.clone();
        let options = SessionOptions {
            dht: public_network.then(|| DhtSessionConfig {
                // Any that is free. The one from last time can be taken by now.
                port: Some(0),
                persistence: Some(DhtPersistenceConfig {
                    dump_interval: None,
                    config_filename: Some(self.nodes()),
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
        Session::new_with_opts(folder, options).await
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
                    // Most likely the disk was full, and what nobody uses matters least.
                    while self.delete_oldest().await {}
                    lease.torrent().restart(self.new_parts()).await;
                }
                return Ok(lease);
            }
            let parts = self.new_parts();
            let options = add_options(&parts);
            let magnet = AddTorrent::from_url(magnet(request));
            let failed = |_| parts.fault().unwrap_or(FailReason::TorrentUnavailable);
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

/// Keeps to the disk limit, deletes what is no longer used, and leaves the network when
/// nothing is open for a while.
async fn look_after(engine: Weak<TorrentEngine>) {
    let Some((space, mut busy, closed)) = engine
        .upgrade()
        .map(|e| (e.space.clone(), e.busy.subscribe(), e.closed.clone()))
    else {
        return;
    };
    // Since when nothing is open.
    let mut idle_since = None;
    loop {
        if *busy.borrow_and_update() > 0 {
            idle_since = None;
        } else if idle_since.is_none() {
            idle_since = Some(Instant::now());
        }
        let Some((leave_at, delete_at)) = engine.upgrade().map(|e| {
            let wait = match e.unused.load(Ordering::Relaxed) {
                true => Duration::ZERO,
                false => e.options.idle_after,
            };
            let leave_at = idle_since.and_then(|since| since.checked_add(wait));
            (leave_at, e.next_deletion())
        }) else {
            return;
        };
        let due = tokio::select! {
            biased;
            () = closed.cancelled() => return,
            () = space.notified() => Due::Space,
            _ = busy.changed() => {
                idle_since = None;
                continue;
            }
            () = reached(leave_at) => Due::Leaving,
            () = reached(delete_at) => Due::Deletion,
        };
        let Some(engine) = engine.upgrade() else {
            return;
        };
        match due {
            Due::Space => engine.make_space().await,
            Due::Deletion => {
                // It can have been opened again just now.
                let is_due = |at| at <= Instant::now();
                while engine.next_deletion().is_some_and(is_due) && engine.delete_oldest().await {}
            }
            Due::Leaving if engine.leave().await => return,
            Due::Leaving => {}
        }
    }
}

enum Due {
    Space,
    Deletion,
    Leaving,
}

/// Never returns without a time.
async fn reached(at: Option<Instant>) {
    match at {
        Some(at) => sleep_until(at.into()).await,
        None => std::future::pending().await,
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
