//! Shares files from this PC, and answers as the tracker for them.

use std::{
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, ManagedTorrent, Session,
    SessionOptions, create_torrent, limits::LimitsConfig, spawn_utils::BlockingSpawner,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub struct Seeder {
    session: Arc<Session>,
    handle: Arc<ManagedTorrent>,
    pub info_hash: String,
    pub tracker: String,
    asked: Arc<AtomicUsize>,
}

#[allow(dead_code)] // Not every user needs everything.
impl Seeder {
    /// Shares a folder, or a single file.
    pub async fn start(path: &Path) -> Seeder {
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap()
        };
        let options = SessionOptions {
            dht: None,
            disable_local_service_discovery: true,
            ipv4_only: true,
            listen: Some(ListenerOptions {
                ipv4_only: true,
                listen_addr: "127.0.0.1:0".parse().unwrap(),
                ..Default::default()
            }),
            ratelimits: LimitsConfig::default(),
            ..Default::default()
        };
        let session = Session::new_with_opts(folder.to_owned(), options)
            .await
            .unwrap();
        let options = CreateTorrentOptions {
            name: None,
            trackers: vec![],
            piece_length: Some(1 << 20),
        };
        let torrent = create_torrent(path, options, &BlockingSpawner::new(2))
            .await
            .unwrap();
        let bytes = torrent.as_bytes().unwrap();
        let options = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(folder.to_str().unwrap().to_owned()),
            ..Default::default()
        };
        let handle = session
            .add_torrent(AddTorrent::from_bytes(bytes), Some(options))
            .await
            .unwrap()
            .into_handle()
            .unwrap();
        handle.wait_until_initialized().await.unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tracker = format!("http://{}/announce", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let port = session.listen_addr().unwrap().port();
        tokio::spawn(answer(listener, port, asked.clone()));
        Seeder {
            info_hash: handle.info_hash().as_string(),
            session,
            handle,
            tracker,
            asked,
        }
    }

    /// How often the tracker was asked.
    pub fn asked(&self) -> usize {
        self.asked.load(Ordering::Relaxed)
    }

    pub fn uploaded(&self) -> u64 {
        self.handle.stats().uploaded_bytes
    }

    pub fn peers(&self) -> u32 {
        let live = self.handle.live();
        live.map_or(0, |live| live.stats_snapshot().peer_stats.live)
    }

    /// In bytes per second.
    pub fn limit(&self, upload: Option<u32>) {
        let upload = upload.map(|n| NonZeroU32::new(n).unwrap());
        self.session.ratelimits.set_upload_bps(upload);
    }

    pub async fn stop(&self) {
        self.session.pause(&self.handle).await.unwrap();
    }
}

async fn answer(listener: TcpListener, port: u16, asked: Arc<AtomicUsize>) {
    while let Ok((mut stream, _)) = listener.accept().await {
        asked.fetch_add(1, Ordering::Relaxed);
        let _ = stream.read(&mut [0; 4096]).await;
        let mut body = b"d8:intervali1e5:peers6:\x7f\0\0\x01".to_vec();
        body.extend(port.to_be_bytes());
        body.push(b'e');
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&body).await;
    }
}
