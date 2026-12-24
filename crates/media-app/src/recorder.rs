//! Follows playback, saves how far each video was watched, and tells addons that may know.

use std::{
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use media_core::{
    library::{Library, TitleInfo, WatchState},
    playback::{PlaybackPhase, PlaybackSnapshot},
    watching::is_finished,
};
use tokio::time::Instant;

use crate::{
    activity::{Activity, PlayerAction},
    library::Shelf,
    lock,
};

/// Playing for less than this is only a look, and changes nothing.
const COUNTS_AFTER: Duration = Duration::from_secs(30);
const SAVE_EVERY: Duration = Duration::from_secs(10);
/// News while playing comes several times a second. A longer gap was not spent watching.
const LONGEST_GAP: Duration = Duration::from_secs(2);
/// Shorter films and episodes are clips that some addons show while a file is missing.
const SHORTEST_MS: u64 = 180_000;

/// A position this far from the expected one means that the user jumped there.
const JUMP_MS: u64 = 2000;
const JUMPS_EVERY: Duration = Duration::from_secs(1);

/// The video behind a session.
pub struct Watching {
    pub info: TitleInfo,
    /// Whether an addon described the title, rather than the page that opened it.
    pub has_details: bool,
    pub video_id: String,
}

pub struct Recorder {
    library: Library,
    shelf: Arc<Shelf>,
    activity: Arc<Activity>,
    sitting: Mutex<Option<Sitting>>,
}

/// One video, from its start until it is left.
struct Sitting {
    session_id: String,
    /// `None` when it is not worth saving, such as a live channel.
    watching: Option<Watching>,
    remembered: bool,
    left: bool,
    seen_at: Instant,
    played: Duration,
    saved_at: Instant,
    finished_since: Option<Instant>,
    paused: bool,
    playing: bool,
    ended: bool,
    position_ms: u64,
    duration_ms: Option<u64>,
    signal: Signal,
}

/// What addons last heard about this video.
#[derive(Default)]
struct Signal {
    told: Option<PlayerAction>,
    told_at: Option<Instant>,
    /// When something was last on screen, where, and how fast it moved on.
    seen: Option<(Instant, u64, f64)>,
    /// A jump that nobody was told about yet.
    jumped: bool,
}

impl Recorder {
    pub fn new(library: Library, shelf: Arc<Shelf>, activity: Arc<Activity>) -> Recorder {
        Recorder {
            library,
            shelf,
            activity,
            sitting: Mutex::default(),
        }
    }

    /// Must be called for every change. `watching` is only asked about a new video.
    pub fn follow(&self, now: &PlaybackSnapshot, watching: impl Fn(&str) -> Option<Watching>) {
        let is_new =
            |s: &Option<Sitting>| s.as_ref().map(|s| &s.session_id) != now.session_id.as_ref();
        let mut found = None;
        let mut current = lock(&self.sitting);
        if is_new(&current) {
            // It locks the open titles. Whoever starts a video holds those, and then waits for
            // `sitting`, so it must be free meanwhile.
            drop(current);
            found = now.session_id.as_deref().and_then(&watching);
            current = lock(&self.sitting);
        }
        if is_new(&current) {
            if let Some(mut old) = current.take() {
                self.save(&mut old);
                let stop = old.signal.stop();
                self.tell(&old, stop);
            }
            *current = now
                .session_id
                .as_ref()
                .map(|id| Sitting::new(id, found.filter(|w| w.info.kind != "tv")));
        }
        if let Some(sitting) = current.as_mut().filter(|sitting| !sitting.left) {
            match sitting.take(now) {
                Some(true) => self.save(sitting),
                Some(false) => {
                    sitting.save(&self.library);
                }
                None => {}
            }
            let action = sitting.signal.take(now);
            self.tell(sitting, action);
        }
    }

    /// Saves the last position now. Later news about this sitting no longer counts.
    pub fn leave(&self) {
        if let Some(sitting) = lock(&self.sitting).as_mut().filter(|s| !s.left) {
            self.save(sitting);
            let stop = sitting.signal.stop();
            self.tell(sitting, stop);
            sitting.left = true;
        }
    }

    /// Must be called before a video starts, also when it is the one before it again.
    pub fn begin(&self) {
        self.leave();
        *lock(&self.sitting) = None;
    }

    fn tell(&self, sitting: &Sitting, action: Option<PlayerAction>) {
        if let (Some(action), Some(watching)) = (action, &sitting.watching)
            && !sitting.is_clip()
        {
            self.activity.player(
                action,
                &watching.info.kind,
                &watching.video_id,
                sitting.position_ms,
                sitting.duration_ms.unwrap_or(0),
            );
        }
    }

    /// Also tells the interface, which is not worth doing for every position.
    fn save(&self, sitting: &mut Sitting) {
        if sitting.save(&self.library)
            && let Some(Watching { info, .. }) = &sitting.watching
        {
            // It finds out the next time it asks.
            let _ = self.shelf.changed(&info.kind, &info.id);
        }
    }
}

impl Sitting {
    fn new(session_id: &str, watching: Option<Watching>) -> Sitting {
        let now = Instant::now();
        Sitting {
            session_id: session_id.to_owned(),
            watching,
            remembered: false,
            left: false,
            seen_at: now,
            played: Duration::ZERO,
            saved_at: now,
            finished_since: None,
            paused: false,
            playing: false,
            ended: false,
            position_ms: 0,
            duration_ms: None,
            signal: Signal::default(),
        }
    }

    /// Notes what is new. Returns something when it should be saved now, and then whether
    /// the interface should hear of it.
    fn take(&mut self, now: &PlaybackSnapshot) -> Option<bool> {
        let at = Instant::now();
        if self.playing {
            self.played += at.duration_since(self.seen_at).min(LONGEST_GAP);
        }
        self.seen_at = at;
        let phase = now.phase;
        self.playing =
            matches!(phase, PlaybackPhase::Playing | PlaybackPhase::Switching) && !now.paused;
        self.position_ms = now.position_ms;
        // That of a source which never showed a picture says nothing about this video.
        let shown = matches!(
            phase,
            PlaybackPhase::Playing
                | PlaybackPhase::Paused
                | PlaybackPhase::Buffering
                | PlaybackPhase::Switching
                | PlaybackPhase::Ended
        );
        if shown && now.duration_ms.is_some() {
            self.duration_ms = now.duration_ms;
        }
        let ended = phase == PlaybackPhase::Ended;
        let just_paused = now.paused && !self.paused;
        let just_ended = ended && !self.ended;
        self.paused = now.paused;
        self.ended = ended;
        self.finished_since = if self.is_finished() {
            self.finished_since.or(Some(at))
        } else {
            None
        };
        // Someone looking for a scene passes the end without having watched it.
        let passing = self
            .finished_since
            .is_some_and(|since| at - since < SAVE_EVERY);
        let due = at - self.saved_at >= SAVE_EVERY && !passing;
        (just_paused || just_ended || due).then_some(just_ended)
    }

    fn is_finished(&self) -> bool {
        self.ended || is_finished(self.position_ms, self.duration_ms)
    }

    fn is_clip(&self) -> bool {
        let kind = self.watching.as_ref().map(|w| w.info.kind.as_str());
        matches!(kind, Some("movie" | "series"))
            && self.duration_ms.is_some_and(|all| all < SHORTEST_MS)
    }

    /// Returns whether it was worth saving.
    fn save(&mut self, library: &Library) -> bool {
        let Some(watching) = &self.watching else {
            return false;
        };
        let info = &watching.info;
        let finished = self.is_finished();
        if self.left || self.is_clip() || (self.played < COUNTS_AFTER && !finished) {
            return false;
        }
        self.saved_at = Instant::now();
        if !self.remembered {
            // Without details, what is known from before is better.
            let known =
                !watching.has_details && matches!(library.title(&info.kind, &info.id), Ok(Some(_)));
            self.remembered = known || library.remember(info).is_ok();
        }
        let state = WatchState {
            video_id: watching.video_id.clone(),
            position_ms: if finished { 0 } else { self.position_ms },
            duration_ms: self.duration_ms,
            watched: finished,
            updated_at: now_ms(),
        };
        // Losing a position is better than disturbing playback.
        library.record(&info.kind, &info.id, &state).is_ok()
    }
}

impl Signal {
    /// What to tell now, if anything.
    fn take(&mut self, now: &PlaybackSnapshot) -> Option<PlayerAction> {
        if now.phase == PlaybackPhase::Ended {
            return self.stop();
        }
        let at = Instant::now();
        let shown = matches!(
            now.phase,
            PlaybackPhase::Playing | PlaybackPhase::Paused | PlaybackPhase::Buffering
        );
        if !shown {
            // Changing the source is nobody else's business.
            return None;
        }
        let jumped = self.seen.is_some_and(|(since, from, speed)| {
            let moved = (at - since).as_secs_f64() * 1000.0 * speed;
            let furthest = from as f64 + moved + JUMP_MS as f64;
            now.position_ms as f64 > furthest || now.position_ms + JUMP_MS < from
        });
        let speed = if now.paused { 0.0 } else { now.speed };
        self.seen = Some((at, now.position_ms, speed));
        let action = if now.paused {
            PlayerAction::Pause
        } else {
            PlayerAction::Start
        };
        // Nothing has begun while the first picture stands still.
        if self.told.is_none() && now.paused {
            return None;
        }
        self.jumped |= jumped;
        let again = self.jumped && self.told_at.is_none_or(|told| at - told >= JUMPS_EVERY);
        if self.told == Some(action) && !again {
            return None;
        }
        self.jumped = false;
        self.told = Some(action);
        self.told_at = Some(at);
        self.told
    }

    fn stop(&mut self) -> Option<PlayerAction> {
        self.jumped = false;
        self.told.take().map(|_| PlayerAction::Stop)
    }
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| {
        i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
    })
}
