//! Connects the torrent engine to the app.

use std::{num::NonZeroU32, path::Path, sync::Arc, time::Duration};

use async_trait::async_trait;
use media_app::TorrentControl;
use media_core::player::{FailReason, OpenTorrent, TorrentRequest, TorrentSource};
use torrent_engine::{Limits, Options, TorrentEngine};

/// Long enough to look for something else to watch without starting over.
const IDLE_AFTER: Duration = Duration::from_secs(10 * 60);

/// For Windows, other programs and the app's own database.
const KEEP_FREE: u64 = 1_000_000_000;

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
}

#[async_trait]
impl TorrentControl for Torrents {
    fn set_limits(&self, upload_kb: Option<u32>, disk_gb: u32) {
        self.0.set_limits(limits(upload_kb, disk_gb));
    }

    async fn clear(&self) {
        self.0.clear().await;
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
        torrents.clear().await;
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(!torrents.0.is_running());
        let left: Vec<_> = fs::read_dir(cache.path()).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "{left:?}");
        torrents.shut_down();
    }
}
