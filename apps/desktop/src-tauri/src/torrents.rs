//! Connects the torrent engine to the app.

use std::{num::NonZeroU32, path::Path, sync::Arc, time::Duration};

use async_trait::async_trait;
use media_app::TorrentControl;
use media_core::player::{
    FailReason, OpenTorrent, Proxy, TorrentActivity, TorrentRequest, TorrentRoute, TorrentSource,
    TorrentStatus,
};
use tokio::sync::watch;
use torrent_engine::{Limits, Options, TorrentEngine};

/// Long enough to look for something else to watch without starting over.
const IDLE_AFTER: Duration = Duration::from_secs(10 * 60);

/// For Windows, other programs and the app's own database.
const KEEP_FREE: u64 = 1_000_000_000;

/// A lost connection or another file of the same torrent must not start over.
const KEEP_UNUSED: Duration = Duration::from_secs(5);

pub struct Torrents(Arc<TorrentEngine>);

impl Torrents {
    /// Only deletes what an earlier run left behind. The network is joined for the first
    /// torrent.
    pub fn new(cache_dir: &Path) -> Torrents {
        Torrents(TorrentEngine::new(Options {
            folder: cache_dir.join("torrents"),
            // The app sets them before anything can start.
            limits: limits(Some(64), 1),
            public_network: true,
            idle_after: IDLE_AFTER,
            keep_free: KEEP_FREE,
            keep_unused: KEEP_UNUSED,
        }))
    }
}

fn limits(upload_kb: Option<u32>, disk_gb: u32) -> Limits {
    Limits {
        upload: upload_kb.and_then(|kb| NonZeroU32::new(kb.saturating_mul(1000))),
        disk_bytes: u64::from(disk_gb) * 1_000_000_000,
    }
}

#[async_trait]
impl TorrentSource for Torrents {
    async fn open(&self, request: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        TorrentSource::open(&*self.0, request).await
    }

    fn progress(&self, info_hash: &str) -> Option<TorrentActivity> {
        self.0.progress(info_hash)
    }
}

#[async_trait]
impl TorrentControl for Torrents {
    fn set_limits(&self, upload_kb: Option<u32>, disk_gb: u32) {
        self.0.set_limits(limits(upload_kb, disk_gb));
    }

    fn set_route(&self, route: TorrentRoute) {
        self.0.set_route(route);
    }

    async fn check_proxy(&self, proxy: &Proxy) -> Result<(), FailReason> {
        self.0.check_proxy(proxy).await
    }

    fn status(&self) -> watch::Receiver<TorrentStatus> {
        self.0.status()
    }

    fn leave_when_unused(&self) {
        self.0.leave_when_unused();
    }

    async fn forget(&self) {
        self.0.forget().await;
    }

    fn shut_down(&self) {
        self.0.shut_down();
    }

    async fn delete_all(&self) {
        self.0.delete_all().await;
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn limits_are_in_decimal_units() {
        let given = limits(Some(1000), 10);
        assert_eq!(given.upload, NonZeroU32::new(1_000_000));
        assert_eq!(given.disk_bytes, 10_000_000_000);
        assert_eq!(limits(None, 500).upload, None);
    }

    #[tokio::test]
    async fn nothing_is_created_before_the_first_torrent() {
        let cache = TempDir::new().unwrap();
        let old = cache.path().join("torrents/1/0");
        fs::create_dir_all(old.parent().unwrap()).unwrap();
        fs::write(&old, "old").unwrap();
        fs::write(cache.path().join("other"), "kept").unwrap();
        let torrents = Torrents::new(cache.path());
        torrents.set_limits(Some(1000), 10);
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!torrents.0.is_running());
        let left: Vec<_> = fs::read_dir(cache.path()).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        torrents.shut_down();
    }
}
