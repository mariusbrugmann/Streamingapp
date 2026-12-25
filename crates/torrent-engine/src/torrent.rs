//! One torrent: who uses it, and reading from it.

use std::{
    io::{self, SeekFrom},
    path::PathBuf,
    pin::{Pin, pin},
    sync::{Arc, Mutex},
    task::{Context, Poll, Waker},
    time::{Duration, Instant},
};

use librqbit::{AddTorrent, AddTorrentOptions, ManagedTorrent, Session};
use media_core::player::{FailReason, TorrentActivity};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncSeek, AsyncSeekExt},
    sync::watch,
    time::timeout,
};
use tokio_util::task::AbortOnDropHandle;

use crate::{add_options, lock, parts::Parts};

const HOLD_AGAIN: Duration = Duration::from_secs(2);

pub struct Torrent {
    session: Arc<Session>,
    /// Empty while the torrent is being started afresh.
    live: watch::Sender<Option<Arc<Live>>>,
    files: Vec<(PathBuf, u64)>,
    trackers: Vec<String>,
    /// Locked before `live` whenever both are needed.
    usage: Mutex<Usage>,
    restarting: tokio::sync::Mutex<()>,
}

struct Usage {
    users: usize,
    last: Instant,
}

/// The library's side of it, with the place where its data is.
pub struct Live {
    handle: Arc<ManagedTorrent>,
    parts: Parts,
}

impl Torrent {
    pub fn new(
        session: Arc<Session>,
        handle: Arc<ManagedTorrent>,
        parts: Parts,
        trackers: Vec<String>,
    ) -> anyhow::Result<Arc<Torrent>> {
        let files = handle.with_metadata(|metadata| {
            let files = metadata.file_infos.iter();
            files
                .map(|f| (f.relative_filename.clone(), f.len))
                .collect()
        })?;
        Ok(Arc::new(Torrent {
            session,
            live: watch::Sender::new(Some(Arc::new(Live { handle, parts }))),
            files,
            trackers,
            usage: Mutex::new(Usage {
                users: 0,
                last: Instant::now(),
            }),
            restarting: Default::default(),
        }))
    }

    /// With their sizes.
    pub fn files(&self) -> &[(PathBuf, u64)] {
        &self.files
    }

    pub fn activity(&self) -> TorrentActivity {
        let live = self.live.borrow().clone();
        let Some(live) = live.and_then(|live| live.handle.live()) else {
            return TorrentActivity::default();
        };
        // The library counts in units of 1024 * 1024 bytes.
        let speed = |mbps: f64| (mbps * 1_048_576.0) as u64;
        TorrentActivity {
            peers: live.stats_snapshot().peer_stats.live,
            download_bps: speed(live.down_speed_estimator().mbps()),
            upload_bps: speed(live.up_speed_estimator().mbps()),
        }
    }

    /// In bytes.
    pub fn used(&self) -> u64 {
        self.live.borrow().as_ref().map_or(0, |l| l.parts.used())
    }

    /// Whether something could not be written.
    pub fn has_failed(&self) -> bool {
        let live = self.live.borrow();
        live.as_ref()
            .is_some_and(|l| l.parts.failed().is_cancelled())
    }

    /// When it was last used, unless it is used now.
    pub fn unused_since(&self) -> Option<Instant> {
        let usage = lock(&self.usage);
        (usage.users == 0).then_some(usage.last)
    }

    /// Deletes the data and starts again with the same people. Whoever is reading goes on.
    pub async fn restart(self: &Arc<Self>, parts: Parts) {
        let torrent = self.clone();
        // On its own, because stopping halfway would leave nothing to go on with.
        let _ = tokio::spawn(async move { torrent.start_again(parts).await }).await;
    }

    async fn start_again(&self, parts: Parts) {
        let _one_at_a_time = self.restarting.lock().await;
        let Some(old) = self.live.borrow().clone() else {
            return;
        };
        let people = old.handle.live().map(|live| {
            let peers = live.per_peer_stats_snapshot(Default::default()).peers;
            peers.keys().filter_map(|peer| peer.parse().ok()).collect()
        });
        self.live.send_replace(None);
        self.remove(&old).await;
        let added = match old.handle.with_metadata(|m| m.torrent_bytes.clone()) {
            Ok(torrent) => {
                let options = AddTorrentOptions {
                    initial_peers: people,
                    trackers: Some(self.trackers.clone()),
                    ..add_options(&parts)
                };
                let torrent = AddTorrent::from_bytes(torrent);
                self.session.add_torrent(torrent, Some(options)).await
            }
            Err(e) => Err(e),
        };
        let handle = added.ok().and_then(|added| added.into_handle());
        // Readers must not wait for something that does not come.
        let handle = handle.unwrap_or_else(|| {
            parts.failed().cancel();
            old.handle.clone()
        });
        let usage = lock(&self.usage);
        if usage.users == 0 {
            at_once(self.session.pause(&handle));
        }
        self.live
            .send_replace(Some(Arc::new(Live { handle, parts })));
    }

    /// Ends it and deletes its data. Nobody may use it any more.
    pub async fn delete(self: Arc<Self>) {
        let deleting = tokio::spawn(async move {
            let _one_at_a_time = self.restarting.lock().await;
            let live = self.live.borrow().clone();
            if let Some(live) = live {
                self.remove(&live).await;
            }
        });
        let _ = deleting.await;
    }

    async fn remove(&self, live: &Live) {
        let hash = live.handle.info_hash();
        let _ = self.session.delete(hash.into(), false).await;
        live.parts.delete();
    }

    /// Ends the traffic for good.
    pub fn stop(&self) {
        if let Some(live) = &*self.live.borrow() {
            at_once(self.session.pause(&live.handle));
        }
    }

    /// Starts the traffic if nobody used it.
    pub fn lease(self: &Arc<Self>) -> Lease {
        let mut usage = lock(&self.usage);
        usage.users += 1;
        if usage.users == 1
            && let Some(live) = &*self.live.borrow()
            && live.handle.is_paused()
        {
            at_once(self.session.unpause(&live.handle));
        }
        Lease(self.clone())
    }
}

/// Keeps a torrent's traffic going.
pub struct Lease(Arc<Torrent>);

impl Lease {
    pub fn torrent(&self) -> &Arc<Torrent> {
        &self.0
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let torrent = &self.0;
        let mut usage = lock(&torrent.usage);
        usage.users -= 1;
        usage.last = Instant::now();
        if usage.users == 0
            && let Some(live) = &*torrent.live.borrow()
        {
            at_once(torrent.session.pause(&live.handle));
        }
    }
}

/// Pausing and going on are only waited for when the library saves its state, which is off.
fn at_once(work: impl Future<Output = anyhow::Result<()>>) {
    let done = pin!(work).poll(&mut Context::from_waker(Waker::noop()));
    debug_assert!(matches!(done, Poll::Ready(_)));
}

/// Keeps the people who share a file connected while nobody reads it.
pub struct Hold(#[expect(dead_code, reason = "dropping it ends the task")] AbortOnDropHandle<()>);

impl Hold {
    /// Without any open stream, the library drops everyone who has the whole torrent, and now
    /// and then forgets them. A stream at the very end keeps them, and fetches one piece.
    pub async fn new(torrent: &Arc<Torrent>, file: usize) -> io::Result<Hold> {
        let mut live = torrent.live.subscribe();
        let end = torrent.files[file].1;
        let mut open = None;
        let now = current(&mut live).await?;
        stream_at(&mut open, &now, file, end).await?;
        Ok(Hold(AbortOnDropHandle::new(tokio::spawn(async move {
            loop {
                // Opening one also calls back whoever was forgotten.
                let _ = timeout(HOLD_AGAIN, live.changed()).await;
                let Ok(now) = current(&mut live).await else {
                    return;
                };
                let mut next = None;
                if stream_at(&mut next, &now, file, end).await.is_ok() {
                    drop(std::mem::replace(&mut open, next));
                }
            }
        }))))
    }
}

/// Reads one file from a place on. Waits for data that is not there yet.
pub struct Reader {
    live: watch::Receiver<Option<Arc<Live>>>,
    file: usize,
    position: u64,
    open: Open,
}

trait Stream: AsyncRead + AsyncSeek + Send {}
impl<T: AsyncRead + AsyncSeek + Send> Stream for T {}

impl Reader {
    pub fn new(torrent: &Arc<Torrent>, file: usize, position: u64) -> Reader {
        Reader {
            live: torrent.live.subscribe(),
            file,
            position,
            open: None,
        }
    }

    /// Returns how much was read. Nothing at the end of the file.
    pub async fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        loop {
            let live = current(&mut self.live).await?;
            let result = tokio::select! {
                biased;
                result = async {
                    let stream = stream_at(&mut self.open, &live, self.file, self.position);
                    stream.await?.read(buf).await
                } => result,
                () = live.parts.failed().cancelled() => {
                    let reason = live.parts.fault().unwrap_or(FailReason::TorrentUnavailable);
                    Err(io::Error::other(reason))
                }
                _ = self.live.changed() => continue,
            };
            match result {
                Ok(n) => {
                    self.position += n as u64;
                    return Ok(n);
                }
                // It was started afresh in the meantime, so the next try can work.
                Err(_) if !is_current(&self.live, &live) => {}
                Err(e) => return Err(e),
            }
        }
    }
}

/// Waits while the torrent is being started afresh.
async fn current(live: &mut watch::Receiver<Option<Arc<Live>>>) -> io::Result<Arc<Live>> {
    let live = live.wait_for(Option::is_some).await;
    let live = live.map_err(io::Error::other)?.clone();
    Ok(live.expect("it was just checked"))
}

fn is_current(now: &watch::Receiver<Option<Arc<Live>>>, live: &Arc<Live>) -> bool {
    now.borrow()
        .as_ref()
        .is_some_and(|now| Arc::ptr_eq(now, live))
}

type Open = Option<(Arc<Live>, Pin<Box<dyn Stream>>)>;

/// The stream that is open already, or a new one.
async fn stream_at<'a>(
    open: &'a mut Open,
    live: &Arc<Live>,
    file: usize,
    position: u64,
) -> io::Result<&'a mut Pin<Box<dyn Stream>>> {
    let known = matches!(open, Some((from, _)) if Arc::ptr_eq(from, live));
    if !known {
        // Closed first, so that it does not go on fetching.
        *open = None;
        let stream = live.handle.clone().stream(file).await;
        let mut stream = stream.map_err(io::Error::other)?;
        stream.seek(SeekFrom::Start(position)).await?;
        *open = Some((live.clone(), Box::pin(stream)));
    }
    Ok(&mut open.as_mut().expect("it was just opened").1)
}
