//! Follows playback and saves how far each video was watched.

use std::{
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use media_core::{
    library::{Library, TitleInfo, WatchState},
    playback::{PlaybackPhase, PlaybackSnapshot},
    watching::is_finished,
};
use tokio::time::Instant;

use crate::lock;

/// Playing for less than this is only a look, and changes nothing.
const COUNTS_AFTER: Duration = Duration::from_secs(30);
const SAVE_EVERY: Duration = Duration::from_secs(10);
/// News while playing comes several times a second. A longer gap was not spent watching.
const LONGEST_GAP: Duration = Duration::from_secs(2);
/// Shorter films and episodes are clips that some addons show while a file is missing.
const SHORTEST_MS: u64 = 180_000;

/// The video behind a session.
pub struct Watching {
    pub info: TitleInfo,
    /// Whether an addon described the title, rather than the page that opened it.
    pub has_details: bool,
    pub video_id: String,
}

pub struct Recorder {
    library: Library,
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
}

impl Recorder {
    pub fn new(library: Library) -> Recorder {
        Recorder {
            library,
            sitting: Mutex::default(),
        }
    }

    /// Must be called for every change. `watching` is asked once per video.
    pub fn follow(&self, now: &PlaybackSnapshot, watching: impl FnOnce(&str) -> Option<Watching>) {
        let mut current = lock(&self.sitting);
        if current.as_ref().map(|s| &s.session_id) != now.session_id.as_ref() {
            if let Some(mut old) = current.take() {
                old.save(&self.library);
            }
            *current = now.session_id.as_ref().map(|id| {
                let watching = watching(id).filter(|w| w.info.kind != "tv");
                Sitting::new(id, watching)
            });
        }
        if let Some(sitting) = current.as_mut().filter(|sitting| !sitting.left)
            && sitting.take(now)
        {
            sitting.save(&self.library);
        }
    }

    /// Saves the last position now. Later news about this sitting no longer counts.
    pub fn leave(&self) {
        if let Some(sitting) = lock(&self.sitting).as_mut().filter(|s| !s.left) {
            sitting.save(&self.library);
            sitting.left = true;
        }
    }

    /// Must be called before a video starts, also when it is the one before it again.
    pub fn begin(&self) {
        self.leave();
        *lock(&self.sitting) = None;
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
        }
    }

    /// Notes what is new, and whether to save it now.
    fn take(&mut self, now: &PlaybackSnapshot) -> bool {
        let at = Instant::now();
        if self.playing {
            self.played += at.duration_since(self.seen_at).min(LONGEST_GAP);
        }
        self.seen_at = at;
        let phase = now.phase;
        self.playing =
            matches!(phase, PlaybackPhase::Playing | PlaybackPhase::Switching) && !now.paused;
        self.position_ms = now.position_ms;
        // Unknown while another source opens, which is about as long.
        self.duration_ms = now.duration_ms.or(self.duration_ms);
        let ended = phase == PlaybackPhase::Ended;
        let stopped = (now.paused && !self.paused) || (ended && !self.ended);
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
        stopped || (at - self.saved_at >= SAVE_EVERY && !passing)
    }

    fn is_finished(&self) -> bool {
        self.ended || is_finished(self.position_ms, self.duration_ms)
    }

    fn save(&mut self, library: &Library) {
        let Some(watching) = &self.watching else {
            return;
        };
        let info = &watching.info;
        let finished = self.is_finished();
        let clip = matches!(info.kind.as_str(), "movie" | "series")
            && self.duration_ms.is_some_and(|all| all < SHORTEST_MS);
        if self.left || clip || (self.played < COUNTS_AFTER && !finished) {
            return;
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
        let _ = library.record(&info.kind, &info.id, &state);
    }
}

/// Milliseconds since 1970.
pub fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| {
        i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
    })
}
