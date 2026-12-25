//! Titles, and a player that does what the test says.

#![allow(dead_code)] // Each test file uses part of this.

use std::time::Duration;

use media_app::api::{
    AppEvent, PlayerPhase, PlayerSnapshot, Reply, StreamPhase, StreamSessionView,
};
use media_core::player::PlayerEvent;
use serde_json::{Value, json};

use super::{Addon, Rig, manifest};

pub fn sources(names: &[&str]) -> Value {
    let list: Vec<Value> = names
        .iter()
        .map(|name| {
            json!({"name": name, "url": format!("https://cdn.example/SECRET/{name}"),
                "behaviorHints": {"proxyHeaders": {"request": {"X-Key": "SECRET"}}}})
        })
        .collect();
    json!({"streams": list})
}

/// An addon with a film `m` and a series `s`.
pub async fn library(r: &Rig) -> Addon {
    let addon = Addon::start(manifest("Library", json!({}))).await;
    let film = json!({"id": "m", "type": "movie", "name": "Film", "runtime": "100 min",
        "background": "https://img.example/b.jpg"});
    addon
        .reply("/meta/movie/m.json", json!({"meta": film}))
        .await;
    let video = |id: &str, season: u32, episode: u32, released: &str| {
        json!({"id": id, "title": format!("Part {id}"), "season": season, "episode": episode,
            "released": released})
    };
    let series = json!({"id": "s", "type": "series", "name": "Series", "videos": [
        video("s0", 0, 1, "2020-01-01"),
        video("s3", 1, 3, "2999-01-01"),
        video("s1", 1, 1, "2020-01-01T00:00:00Z"),
        video("s2", 1, 2, "2020-01-08"),
    ]});
    addon
        .reply("/meta/series/s.json", json!({"meta": series}))
        .await;
    addon
        .reply("/stream/movie/m.json", sources(&["1080p", "720p"]))
        .await;
    for id in ["s0", "s1", "s2", "s3"] {
        addon
            .reply(&format!("/stream/series/{id}.json"), sources(&["1080p"]))
            .await;
    }
    r.install(&addon.address()).await;
    addon
}

pub async fn open(r: &Rig, kind: &str, id: &str, video: Option<&str>) -> StreamSessionView {
    let command = json!({"type": "openStreamSession", "metaKind": kind, "metaId": id,
        "videoId": video, "name": "Known name"});
    match r.ok(command).await {
        Reply::Session { session } => session,
        other => panic!("{other:?}"),
    }
}

/// The latest state of a session once it is as wanted.
pub async fn session(
    r: &Rig,
    id: &str,
    wanted: impl Fn(&StreamSessionView) -> bool,
) -> StreamSessionView {
    r.event(|event| match event {
        AppEvent::StreamSessionChanged { session } if session.session_id == id => {
            wanted(session).then(|| session.clone())
        }
        _ => None,
    })
    .await
}

pub async fn complete(r: &Rig, session_id: &str) -> StreamSessionView {
    session(r, session_id, |s| s.phase == StreamPhase::Complete).await
}

pub async fn player(r: &Rig, wanted: impl Fn(&PlayerSnapshot) -> bool) -> PlayerSnapshot {
    for _ in 0..500 {
        let now = r.snapshot().await.player;
        if wanted(&now) {
            return now;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("{:#?}", r.snapshot().await.player);
}

pub fn loaded(r: &Rig) -> Vec<String> {
    let loads = r.player.loads.lock().unwrap();
    loads
        .iter()
        .map(|load| load.url.path().trim_start_matches("/SECRET/").to_owned())
        .collect()
}

impl Rig {
    pub fn say(&self, event: PlayerEvent) {
        self.player_events.send(event).unwrap();
    }

    /// Plays from one second to another, in real steps.
    pub async fn watch(&self, from: u32, to: u32) {
        let load_id = loaded(self).len() as u64;
        for second in from..=to {
            let seconds = f64::from(second);
            self.say(PlayerEvent::Position { load_id, seconds });
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    }

    /// Lets the latest load show its first picture.
    pub async fn show(&self) -> PlayerSnapshot {
        let load_id = loaded(self).len() as u64;
        self.say(PlayerEvent::Opened { load_id });
        self.say(PlayerEvent::Duration {
            load_id,
            seconds: 6000.0,
        });
        self.say(PlayerEvent::FirstFrame { load_id });
        player(self, |p| p.phase == PlayerPhase::Playing).await
    }

    pub async fn play(&self, session_id: &str) {
        self.ok(json!({"type": "playBest", "sessionId": session_id, "quality": null}))
            .await;
        player(self, |p| p.phase == PlayerPhase::Opening).await;
    }
}

/// Long enough for something unwanted to have happened.
pub async fn a_while() {
    tokio::time::sleep(Duration::from_millis(150)).await;
}

/// Lets this much time pass at once.
pub async fn skip(seconds: u64) {
    tokio::time::pause();
    tokio::time::advance(Duration::from_secs(seconds)).await;
    tokio::time::resume();
}

/// Answers only after something else had time to happen.
pub async fn slowly(addon: &Addon, at: &str, body: serde_json::Value) {
    let answer = wiremock::ResponseTemplate::new(200).set_body_json(body);
    addon
        .answer(at, answer.set_delay(std::time::Duration::from_millis(700)))
        .await;
}
