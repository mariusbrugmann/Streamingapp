//! Shares files from this PC, and answers as the tracker for them.

use std::{
    net::SocketAddr,
    num::NonZeroU32,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};

use librqbit::{
    AddTorrent, AddTorrentOptions, CreateTorrentOptions, ListenerOptions, ManagedTorrent, Session,
    SessionOptions, create_torrent, spawn_utils::BlockingSpawner,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::{JoinHandle, JoinSet},
};

pub struct Seeder {
    session: Arc<Session>,
    handle: Arc<ManagedTorrent>,
    pub torrent: Vec<u8>,
    pub info_hash: String,
    pub tracker: String,
    asked: Arc<AtomicUsize>,
    /// Of everyone the tracker knows.
    ports: Arc<Mutex<Vec<u16>>>,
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
        let session = listening(folder).await;
        let options = CreateTorrentOptions {
            name: None,
            trackers: vec![],
            piece_length: Some(1 << 20),
        };
        let torrent = create_torrent(path, options, &BlockingSpawner::new(2))
            .await
            .unwrap();
        let torrent = torrent.as_bytes().unwrap().to_vec();
        let options = AddTorrentOptions {
            overwrite: true,
            output_folder: Some(folder.to_str().unwrap().to_owned()),
            ..Default::default()
        };
        let handle = session
            .add_torrent(AddTorrent::from_bytes(torrent.clone()), Some(options))
            .await
            .unwrap()
            .into_handle()
            .unwrap();
        handle.wait_until_initialized().await.unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let tracker = format!("http://{}/announce", listener.local_addr().unwrap());
        let asked = Arc::new(AtomicUsize::new(0));
        let port = session.listen_addr().unwrap().port();
        let ports = Arc::new(Mutex::new(vec![port]));
        tokio::spawn(answer(listener, ports.clone(), asked.clone()));
        Seeder {
            info_hash: handle.info_hash().as_string(),
            session,
            handle,
            torrent,
            tracker,
            asked,
            ports,
        }
    }

    pub fn address(&self) -> SocketAddr {
        ([127, 0, 0, 1], self.session.listen_addr().unwrap().port()).into()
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

    /// Someone who wants the whole torrent from others than this seeder.
    pub async fn another(&self, folder: &Path) -> Arc<ManagedTorrent> {
        let session = listening(folder).await;
        let options = AddTorrentOptions {
            output_folder: Some(folder.to_str().unwrap().to_owned()),
            ..Default::default()
        };
        let torrent = AddTorrent::from_bytes(self.torrent.clone());
        let added = session.add_torrent(torrent, Some(options)).await.unwrap();
        *self.ports.lock().unwrap() = vec![session.listen_addr().unwrap().port()];
        let handle = added.into_handle().unwrap();
        // It lives as long as the test.
        std::mem::forget(session);
        handle
    }

    pub async fn stop(&self) {
        self.session.pause(&self.handle).await.unwrap();
    }
}

async fn listening(folder: &Path) -> Arc<Session> {
    let options = SessionOptions {
        dht: None,
        disable_local_service_discovery: true,
        ipv4_only: true,
        listen: Some(ListenerOptions {
            ipv4_only: true,
            listen_addr: "127.0.0.1:0".parse().unwrap(),
            ..Default::default()
        }),
        ..Default::default()
    };
    let session = Session::new_with_opts(folder.to_owned(), options);
    session.await.unwrap()
}

async fn answer(listener: TcpListener, ports: Arc<Mutex<Vec<u16>>>, asked: Arc<AtomicUsize>) {
    while let Ok((mut stream, _)) = listener.accept().await {
        asked.fetch_add(1, Ordering::Relaxed);
        let _ = stream.read(&mut [0; 4096]).await;
        let ports = ports.lock().unwrap().clone();
        let mut body = format!("d8:intervali1e5:peers{}:", ports.len() * 6).into_bytes();
        for port in ports {
            body.extend([127, 0, 0, 1]);
            body.extend(port.to_be_bytes());
        }
        body.push(b'e');
        let head = format!(
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
            body.len()
        );
        let _ = stream.write_all(head.as_bytes()).await;
        let _ = stream.write_all(&body).await;
    }
}

/// A SOCKS5 server that says whom it was asked for.
#[allow(dead_code)]
pub struct Socks {
    pub port: u16,
    /// "address:port", with a name where a name was asked for.
    pub asked: Arc<Mutex<Vec<String>>>,
    tasks: Arc<Mutex<JoinSet<()>>>,
    accepting: JoinHandle<()>,
}

#[allow(dead_code)]
impl Socks {
    /// The names lead to this PC, whatever they are.
    pub async fn start(login: Option<(&str, &str)>) -> Socks {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::<Mutex<Vec<String>>>::default();
        let tasks = Arc::<Mutex<JoinSet<()>>>::default();
        let login = login.map(|(name, password)| (name.to_owned(), password.to_owned()));
        let (noted, running) = (asked.clone(), tasks.clone());
        let accepting = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let (noted, login) = (noted.clone(), login.clone());
                running.lock().unwrap().spawn(async move {
                    let _ = pass_on(stream, login, noted).await;
                });
            }
        });
        Socks {
            port,
            asked,
            tasks,
            accepting,
        }
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    /// Cuts every connection, and takes no more.
    pub fn stop(&self) {
        self.accepting.abort();
        self.tasks.lock().unwrap().abort_all();
    }
}

async fn pass_on(
    mut client: TcpStream,
    login: Option<(String, String)>,
    asked: Arc<Mutex<Vec<String>>>,
) -> std::io::Result<()> {
    let _version = client.read_u8().await?;
    let mut methods = vec![0; client.read_u8().await?.into()];
    client.read_exact(&mut methods).await?;
    let method = if login.is_some() { 2 } else { 0 };
    if !methods.contains(&method) {
        return client.write_all(&[5, 255]).await;
    }
    client.write_all(&[5, method]).await?;
    if let Some((name, password)) = login {
        let _version = client.read_u8().await?;
        let given = (text(&mut client).await?, text(&mut client).await?);
        let ok = given == (name, password);
        client.write_all(&[1, u8::from(!ok)]).await?;
        if !ok {
            return Ok(());
        }
    }
    let mut head = [0; 4];
    client.read_exact(&mut head).await?;
    let host = match head[3] {
        1 => std::net::Ipv4Addr::from(client.read_u32().await?).to_string(),
        3 => text(&mut client).await?,
        _ => return Ok(()),
    };
    let port = client.read_u16().await?;
    asked.lock().unwrap().push(format!("{host}:{port}"));
    let mut target = TcpStream::connect(("127.0.0.1", port)).await?;
    client.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
    tokio::io::copy_bidirectional(&mut client, &mut target).await?;
    Ok(())
}

async fn text(client: &mut TcpStream) -> std::io::Result<String> {
    let mut text = vec![0; client.read_u8().await?.into()];
    client.read_exact(&mut text).await?;
    Ok(String::from_utf8(text).unwrap())
}
