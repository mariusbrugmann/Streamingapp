//! Fake addons and helpers for tests on Tokio's paused clock.

#![allow(dead_code)] // Each test file uses part of this.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use media_core::{
    input::parse_input,
    manifest::Manifest,
    player::{FailReason, OpenTorrent, TorrentActivity, TorrentRequest, TorrentSource},
    probe::{ProbeOk, Prober},
    ranking::{Filters, Plays, Quality, RankContext},
    registry::{InstalledAddon, Tier},
    router::{AddonStatus, Phase, RouterAddon, SessionSnapshot, StreamRouter, StreamSession},
    transport::{Reply, Request, Transport, TransportError},
};
use serde_json::{Value, json};
use tokio::time::sleep;
use url::Url;

pub struct Fake {
    pub delay: Duration,
    pub reply: Result<Value, TransportError>,
    pub max_age: Option<Duration>,
    pub calls: AtomicUsize,
    pub finished: AtomicUsize,
}

#[async_trait]
impl Transport for Fake {
    async fn manifest(&self) -> Result<Manifest, TransportError> {
        unreachable!("the router never asks for a manifest")
    }

    async fn get(&self, request: &Request) -> Result<Reply, TransportError> {
        assert!(request.id.starts_with("tt1"));
        assert_eq!(request, &Request::new("stream", "movie", &request.id));
        self.calls.fetch_add(1, Ordering::SeqCst);
        sleep(self.delay).await;
        self.finished.fetch_add(1, Ordering::SeqCst);
        Ok(Reply {
            body: self.reply.clone()?,
            max_age: self.max_age,
        })
    }
}

pub fn fake(delay_ms: u64, reply: Result<Value, TransportError>) -> Arc<Fake> {
    fake_with_age(delay_ms, reply, None)
}

pub fn fake_with_age(
    delay_ms: u64,
    reply: Result<Value, TransportError>,
    max_age: Option<Duration>,
) -> Arc<Fake> {
    Arc::new(Fake {
        delay: Duration::from_millis(delay_ms),
        reply,
        max_age,
        calls: AtomicUsize::new(0),
        finished: AtomicUsize::new(0),
    })
}

pub fn streams(names: &[&str]) -> Result<Value, TransportError> {
    let list: Vec<Value> = names
        .iter()
        .map(|name| {
            let path = name.replace(' ', "-");
            json!({"name": name, "url": format!("https://cdn.example/{path}")})
        })
        .collect();
    Ok(json!({ "streams": list }))
}

pub fn addon(id: &str, tier: Tier, transport: &Arc<Fake>) -> RouterAddon {
    let manifest = json!({"id": "x", "name": id, "types": ["movie"], "resources": ["stream"]});
    RouterAddon {
        addon: InstalledAddon {
            install_id: id.to_owned(),
            input: parse_input(&format!("https://{id}.example")).unwrap(),
            manifest: Manifest::from_value(&manifest).unwrap(),
            enabled: true,
            tier,
            order: 1,
            timeout: tier.default_timeout(),
            allow_probe: true,
            share_playback: false,
            share_library: false,
        },
        transport: transport.clone(),
    }
}

pub fn context() -> RankContext {
    RankContext {
        plays: Plays {
            torrents: true,
            youtube: true,
        },
        quality: Quality::Auto,
        display_height: 1080,
        runtime: None,
        throughput_mbps: None,
        follow: None,
        filters: Filters::default(),
    }
}

pub fn open(addons: Vec<RouterAddon>) -> StreamSession {
    StreamRouter::new().open("movie", "tt1", addons, context())
}

pub async fn until(
    session: &StreamSession,
    wanted: impl Fn(&SessionSnapshot) -> bool,
) -> SessionSnapshot {
    let mut updates = session.updates();
    tokio::time::timeout(Duration::from_secs(30), updates.wait_for(|s| wanted(s)))
        .await
        .expect("the session never reached the expected state")
        .unwrap()
        .clone()
}

pub async fn finished(session: &StreamSession) -> SessionSnapshot {
    until(session, |s| s.phase == Phase::Complete).await
}

pub fn status(snapshot: &SessionSnapshot, id: &str) -> AddonStatus {
    let addon = snapshot.addons.iter().find(|a| a.install_id == id);
    addon.unwrap().status
}

pub fn names(snapshot: &SessionSnapshot) -> Vec<&str> {
    snapshot
        .streams
        .iter()
        .map(|r| r.candidate.stream.name.as_deref().unwrap_or(""))
        .collect()
}

/// Delay in milliseconds, then the result.
type Answer = (u64, Result<ProbeOk, FailReason>);

/// Links work after 100 ms unless told otherwise. Named by the address's path.
#[derive(Default)]
pub struct FakeProber {
    pub results: Mutex<HashMap<String, Answer>>,
    pub calls: Mutex<Vec<String>>,
    pub finished: AtomicUsize,
}

impl FakeProber {
    pub fn answer(&self, path: &str, delay_ms: u64, result: Result<ProbeOk, FailReason>) {
        let entry = (delay_ms, result);
        self.results.lock().unwrap().insert(path.to_owned(), entry);
    }

    pub fn fail(&self, path: &str) {
        self.answer(path, 100, Err(FailReason::HttpStatus(403)));
    }

    pub fn calls(&self) -> Vec<String> {
        self.calls.lock().unwrap().clone()
    }
}

#[async_trait]
impl Prober for FakeProber {
    async fn probe(&self, url: &Url, _: &[(String, String)]) -> Result<ProbeOk, FailReason> {
        let path = url.path().trim_start_matches('/').to_owned();
        self.calls.lock().unwrap().push(path.clone());
        let set = self.results.lock().unwrap().get(&path).cloned();
        let (delay, result) = set.unwrap_or_else(|| {
            let ok = ProbeOk {
                ms: 100,
                resolved: url.clone(),
                keeps_headers: true,
            };
            (100, Ok(ok))
        });
        sleep(Duration::from_millis(delay)).await;
        self.finished.fetch_add(1, Ordering::SeqCst);
        result
    }
}

/// Opens torrents as planned, and counts them.
#[derive(Default)]
pub struct Swarm {
    /// The number of the torrent, how long it takes, and what comes of it.
    pub plans: Mutex<HashMap<u32, (u64, Option<FailReason>)>>,
    pub asked: Mutex<Vec<u32>>,
    pub closed: Arc<Mutex<u32>>,
}

pub struct SwarmTorrent(Arc<Mutex<u32>>);

impl OpenTorrent for SwarmTorrent {
    fn url(&self) -> Url {
        "http://127.0.0.1:9/film".parse().unwrap()
    }
    fn activity(&self) -> TorrentActivity {
        TorrentActivity {
            peers: 7,
            ..TorrentActivity::default()
        }
    }

    fn is_alive(&self) -> bool {
        true
    }
}

impl Drop for SwarmTorrent {
    fn drop(&mut self) {
        *self.0.lock().unwrap() += 1;
    }
}

#[async_trait]
impl TorrentSource for Swarm {
    async fn open(&self, request: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        let number = request.info_hash.parse().unwrap();
        self.asked.lock().unwrap().push(number);
        let plan = self.plans.lock().unwrap().get(&number).copied();
        let (ms, fails) = plan.unwrap_or((600, None));
        // Counts as closed, too, when it is given up on the way.
        let torrent = SwarmTorrent(self.closed.clone());
        tokio::time::sleep(Duration::from_millis(ms)).await;
        fails.map_or(Ok(Arc::new(torrent) as _), Err)
    }

    fn progress(&self, _: &str) -> Option<TorrentActivity> {
        Some(TorrentActivity {
            peers: 2,
            ..TorrentActivity::default()
        })
    }
}

impl Swarm {
    pub fn plan(&self, number: u32, ms: u64, fails: Option<FailReason>) {
        self.plans.lock().unwrap().insert(number, (ms, fails));
    }

    pub fn asked(&self) -> Vec<u32> {
        self.asked.lock().unwrap().clone()
    }

    pub fn closed(&self) -> u32 {
        *self.closed.lock().unwrap()
    }
}

/// "t1", "t2" and so on are torrents, best first. Others are links.
pub fn mixed_streams(names: &[&str]) -> Result<Value, TransportError> {
    let stream = |name: &&str| match name.strip_prefix('t').and_then(|n| n.parse::<u32>().ok()) {
        Some(number) => json!({"name": name, "infoHash": format!("{number:040}"),
            "description": format!("1080p 👤 {}", 99 - number)}),
        None => json!({"name": name, "url": format!("https://cdn.example/{name}")}),
    };
    let streams: Vec<_> = names.iter().map(stream).collect();
    Ok(json!({ "streams": streams }))
}
