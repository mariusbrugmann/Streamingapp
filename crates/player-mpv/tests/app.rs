//! The whole app without a window: from a search to a picture, with real mpv.

#[path = "common/site.rs"]
mod site;

use std::{collections::HashMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use media_app::{
    App, LinkError, LinkRegistration, NewVersion, ReadingPace, Services, TorrentControl,
    UpdateError, Updates,
    api::{About, AppEvent, Command, LoadStatus, PlayerPhase, Reply},
};
use media_core::{
    database::Database,
    player::{
        FailReason, OpenTorrent, Proxy, TorrentActivity, TorrentRequest, TorrentRoute,
        TorrentSource, TorrentStatus,
    },
    probe::HttpProber,
    registry::{SecretBox, SecretError},
};
use player_mpv::{MpvPlayer, PlayerConfig};
use serde_json::{Value, json};
use site::{Link, Route, Site, clip};
use tempfile::TempDir;
use tokio::sync::{mpsc, watch};

struct Plain;
impl SecretBox for Plain {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
        Ok(plain.to_vec())
    }
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
        Ok(sealed.to_vec())
    }
}

async fn wait<T>(
    events: &mut mpsc::UnboundedReceiver<AppEvent>,
    wanted: impl Fn(&AppEvent) -> Option<T>,
) -> T {
    let found = async {
        loop {
            let event = events.recv().await.expect("the app is running");
            if let Some(found) = wanted(&event) {
                return found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(10), found)
        .await
        .expect("no such event in time")
}

struct NoTorrents;

#[async_trait]
impl TorrentSource for NoTorrents {
    async fn open(&self, _: &TorrentRequest) -> Result<Arc<dyn OpenTorrent>, FailReason> {
        Err(FailReason::TorrentUnavailable)
    }

    fn progress(&self, _: &str) -> Option<TorrentActivity> {
        None
    }
}

struct NoUpdates;

#[async_trait]
impl Updates for NoUpdates {
    fn is_supported(&self) -> bool {
        false
    }
    async fn find(&self) -> Result<Option<NewVersion>, UpdateError> {
        Ok(None)
    }
    async fn download(&self, _: &(dyn Fn(Option<u8>) + Send + Sync)) -> Result<(), UpdateError> {
        Err(UpdateError::Unreachable)
    }
    fn install(&self) -> Result<(), UpdateError> {
        Err(UpdateError::Refused)
    }
}

struct NoLinks;

impl LinkRegistration for NoLinks {
    fn set(&self, _: bool) -> Result<(), LinkError> {
        Ok(())
    }
}

#[async_trait]
impl TorrentControl for NoTorrents {
    fn set_limits(&self, _: Option<u32>, _: u32) {}
    async fn delete_all(&self) {}
    async fn forget(&self) {}
    fn leave_when_unused(&self) {}
    fn shut_down(&self) {}
    fn set_route(&self, _: TorrentRoute) {}
    async fn check_proxy(&self, _: &Proxy) -> Result<(), FailReason> {
        Err(FailReason::ProxyFailed)
    }
    fn status(&self) -> watch::Receiver<TorrentStatus> {
        watch::Sender::new(TorrentStatus::default()).subscribe()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn search_to_first_frame() {
    let site = Site::start(
        HashMap::from([("/film", Route::Clip(clip(3, 180, 200)))]),
        Link::default(),
    );
    let title = json!({"id": "x1", "type": "movie", "name": "Test film"});
    let addon = json!({
        "manifest": {"id": "t", "name": "Test", "types": ["movie"],
            "resources": ["catalog", "meta", "stream"],
            "catalogs": [{"type": "movie", "id": "all", "extra": [{"name": "search"}]}]},
        "responses": {
            "/catalog/movie/all/search=test.json": {"metas": [title]},
            "/meta/movie/x1.json": {"meta": title},
            "/stream/movie/x1.json": {"streams": [{"name": "720p", "url": site.url("/film")}]}
        }
    });

    let dir = TempDir::new().unwrap();
    let (player_events, player_events_out) = mpsc::unbounded_channel();
    let config = PlayerConfig {
        window_handle: None,
        extra_options: vec![("vo".into(), "null".into()), ("ao".into(), "null".into())],
    };
    let player = MpvPlayer::new(config, move |event| {
        // The engine stops listening before the player is gone.
        let _ = player_events.send(event);
    })
    .unwrap();
    let services = Services {
        reading: ReadingPace::default(),
        database: Database::open(&dir.path().join("app.db")).unwrap(),
        secrets: Arc::new(Plain),
        player: Arc::new(player),
        player_events: player_events_out,
        torrents: Arc::new(NoTorrents),
        prober: Arc::new(HttpProber::new().unwrap()),
        open_in_browser: Arc::new(|_| {}),
        display_height: 1080,
        cache_dir: dir.path().join("cache"),
        downloads: None,
        links: Arc::new(NoLinks),
        updates: Arc::new(NoUpdates),
        notices: "notices.json".into(),
        about: About {
            version: String::new(),
            player_version: String::new(),
            torrent_engine_version: String::new(),
        },
    };
    let (events, mut events_out) = mpsc::unbounded_channel();
    let app = App::new(services, move |event| {
        // Events after the test's end interest nobody.
        let _ = events.send(event);
    })
    .unwrap();
    let send = async |command: Value| {
        let command: Command = serde_json::from_value(command).unwrap();
        app.dispatch(command).await.unwrap()
    };

    send(json!({"type": "installAddon", "target": {"type": "text", "text": addon.to_string()}}))
        .await;
    send(json!({"type": "search", "requestId": "s", "text": "test"})).await;
    let item = wait(&mut events_out, |event| match event {
        AppEvent::SearchGroupChanged { group, .. } if group.status == LoadStatus::Ready => {
            Some(group.items[0].clone())
        }
        _ => None,
    })
    .await;
    send(json!({"type": "getMeta", "kind": item.kind, "id": item.id})).await;
    let open = json!({"type": "openStreamSession", "metaKind": item.kind, "metaId": item.id,
        "videoId": null, "name": item.name});
    let Reply::Session { session } = send(open).await else {
        panic!("no session");
    };
    send(json!({"type": "playBest", "sessionId": session.session_id, "quality": null})).await;
    let playing = wait(&mut events_out, |event| match event {
        AppEvent::PlayerChanged { player } if player.phase == PlayerPhase::Playing => {
            Some(player.clone())
        }
        _ => None,
    })
    .await;
    assert_eq!(playing.title.unwrap().name, "Test film");
    assert!(playing.timing.unwrap().first_frame_ms.unwrap() < 5000);
}
