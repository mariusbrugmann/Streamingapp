//! Tells addons what is watched and saved, if the user switched that on for them.

use std::{collections::HashMap, sync::Arc, sync::Mutex, time::Duration};

use media_core::{
    registry::InstalledAddon,
    transport::{Request, Transport},
};
use tokio::{
    sync::{mpsc, watch},
    time::timeout,
};

use crate::{addons::Addons, lock};

const LIMIT: Duration = Duration::from_secs(3);
/// More than this only waits for an addon that has stopped answering.
const MAX_WAITING: usize = 100;
/// More would make the address too long for some servers.
const IDS_PER_EVENT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayerAction {
    Start,
    Pause,
    Stop,
}

pub enum LibraryAction<'a> {
    Add,
    Remove,
    /// The episodes, or none for a film.
    Watched(&'a [String]),
    Unwatched(&'a [String]),
}

struct Job {
    transport: Arc<dyn Transport>,
    request: Request,
}

pub struct Activity {
    addons: Arc<Addons>,
    /// One for each addon, so that its events arrive in order and never wait for another's.
    queues: Mutex<HashMap<String, mpsc::Sender<Job>>>,
    waiting: Arc<watch::Sender<usize>>,
    /// What plays, and the profile in which it started. Its addons hear the rest of it, also
    /// after a switch to another profile.
    playing: Mutex<Option<(String, String, i64)>>,
}

impl Activity {
    pub fn new(addons: Arc<Addons>) -> Activity {
        Activity {
            addons,
            queues: Mutex::default(),
            waiting: Arc::new(watch::Sender::new(0)),
            playing: Mutex::default(),
        }
    }

    pub fn player(
        &self,
        action: PlayerAction,
        kind: &str,
        video_id: &str,
        position_ms: u64,
        duration_ms: u64,
    ) {
        let Some(profile) = self.profile_for(kind, video_id) else {
            return;
        };
        if action == PlayerAction::Stop {
            *lock(&self.playing) = None;
        }
        let action = match action {
            PlayerAction::Start => "start",
            PlayerAction::Pause => "pause",
            PlayerAction::Stop => "stop",
        };
        let extra = [
            ("action", action.to_owned()),
            ("currentTime", position_ms.to_string()),
            ("duration", duration_ms.to_string()),
        ];
        let request = request("player", kind, video_id, &extra);
        self.send(&request, Some(profile), |addon| addon.share_playback);
    }

    pub fn library(&self, action: LibraryAction, kind: &str, meta_id: &str) {
        let (action, ids) = match action {
            LibraryAction::Add => ("libraryAdd", None),
            LibraryAction::Remove => ("libraryRemove", None),
            LibraryAction::Watched(ids) => ("watched", Some(ids)),
            LibraryAction::Unwatched(ids) => ("unwatched", Some(ids)),
        };
        let action = ("action", action.to_owned());
        let parts = ids.unwrap_or_default().chunks(IDS_PER_EVENT);
        let mut events: Vec<_> = parts
            .map(|ids| vec![action.clone(), ("videoId", ids.join(","))])
            .collect();
        if events.is_empty() {
            events.push(vec![action]);
        }
        for extra in events {
            let request = request("library", kind, meta_id, &extra);
            self.send(&request, None, |addon| addon.share_library);
        }
    }

    /// Returns once every event is out, or after this time.
    pub async fn finish(&self, limit: Duration) {
        let mut waiting = self.waiting.subscribe();
        let _ = timeout(limit, waiting.wait_for(|count| *count == 0)).await;
    }

    fn profile_for(&self, kind: &str, video_id: &str) -> Option<i64> {
        let mut playing = lock(&self.playing);
        if let Some((known_kind, known_id, profile)) = &*playing
            && known_kind == kind
            && known_id == video_id
        {
            return Some(*profile);
        }
        let profile = self.addons.registry.active_profile().ok()?;
        *playing = Some((kind.to_owned(), video_id.to_owned(), profile));
        Some(profile)
    }

    /// To the addons of this profile, or of the active one.
    fn send(&self, request: &Request, profile: Option<i64>, allowed: fn(&InstalledAddon) -> bool) {
        let registry = &self.addons.registry;
        let addons = profile.map_or_else(|| registry.list(), |id| registry.list_of(id));
        // An event that gets lost here is one that no addon can miss.
        let mut addons = addons.unwrap_or_default();
        addons.retain(|addon| {
            let Request {
                resource, kind, id, ..
            } = request;
            addon.enabled && allowed(addon) && addon.manifest.handles(resource, kind, id)
        });
        let mut queues = lock(&self.queues);
        for addon in addons {
            let job = Job {
                transport: self.addons.transport(&addon.input),
                request: request.clone(),
            };
            let queue = queues
                .entry(addon.install_id)
                .or_insert_with(|| self.start_queue());
            self.waiting.send_modify(|count| *count += 1);
            if queue.try_send(job).is_err() {
                self.waiting.send_modify(|count| *count -= 1);
            }
        }
    }

    fn start_queue(&self) -> mpsc::Sender<Job> {
        let (queue, mut jobs) = mpsc::channel::<Job>(MAX_WAITING);
        let waiting = self.waiting.clone();
        tokio::spawn(async move {
            while let Some(Job { transport, request }) = jobs.recv().await {
                // Whatever the addon says, there is nothing to do about it.
                let _ = timeout(LIMIT, transport.get(&request)).await;
                waiting.send_modify(|count| *count -= 1);
            }
        });
        queue
    }
}

fn request(resource: &str, kind: &str, id: &str, extra: &[(&str, String)]) -> Request {
    let mut request = Request::new(resource, kind, id);
    let extra = extra.iter();
    request.extra = extra
        .map(|(name, value)| ((*name).to_owned(), value.clone()))
        .collect();
    request
}
