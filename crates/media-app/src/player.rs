//! Describes playback to the interface.

use std::sync::{Arc, Mutex};

use media_core::{
    playback::{Engine, PlaybackPhase, PlaybackSnapshot},
    player::TrackKind,
};
use tokio::sync::watch;

use crate::{
    Emit,
    api::{AppError, AppEvent, ErrorCode, PlayerSnapshot},
    journal::Journal,
    lock,
    recorder::Recorder,
    sessions::Titles,
    subtitles::{Subtitles, in_video},
};

/// Describes playback, with a number for every description. The interface drops one that is
/// not newer, and subtitles can arrive while the engine has nothing to say.
pub struct Reporter {
    updates: watch::Receiver<PlaybackSnapshot>,
    titles: Arc<Titles>,
    subtitles: Arc<Subtitles>,
    revision: Mutex<u64>,
}

impl Reporter {
    /// Sends every change until the engine is gone. Nothing here may use the database.
    pub fn start(
        engine: &Engine,
        titles: Arc<Titles>,
        recorder: Arc<Recorder>,
        subtitles: Arc<Subtitles>,
        journal: Arc<Journal>,
        emit: Emit,
    ) -> Arc<Reporter> {
        let mut updates = engine.updates();
        let reporter = Arc::new(Reporter {
            updates: updates.clone(),
            titles: titles.clone(),
            subtitles: subtitles.clone(),
            revision: Mutex::default(),
        });
        // On its own: what it saves can wait for the disk, and the picture must not.
        let (mut played, videos) = (engine.updates(), titles.clone());
        tokio::spawn(async move {
            while played.changed().await.is_ok() {
                let now = played.borrow_and_update().clone();
                recorder.follow(&now, |id| videos.watching(id));
            }
        });
        let this = reporter.clone();
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = updates.changed() => if changed.is_err() { break },
                    () = subtitles.changed.notified() => {}
                }
                let now = updates.borrow_and_update().clone();
                titles.follow(now.session_id.as_deref());
                subtitles.follow(&now);
                journal.follow(&now, |stream| titles.describe_source(&now, stream));
                this.with_next(|player| emit(AppEvent::PlayerChanged { player }));
            }
        });
        reporter
    }

    pub fn now(&self) -> PlayerSnapshot {
        self.with_next(|player| player)
    }

    /// In turn, so that a higher number never describes something older.
    fn with_next<T>(&self, act: impl FnOnce(PlayerSnapshot) -> T) -> T {
        let mut revision = lock(&self.revision);
        *revision += 1;
        let now = self.updates.borrow().clone();
        act(self.describe(&now, *revision))
    }

    fn describe(&self, p: &PlaybackSnapshot, revision: u64) -> PlayerSnapshot {
        let (title, previous) = self.titles.playing(p.session_id.as_deref());
        let failed = p.phase == PlaybackPhase::Failed;
        PlayerSnapshot {
            session_id: p.session_id.clone(),
            revision,
            phase: p.phase.into(),
            paused: p.paused,
            stream_id: p.stream_id.clone(),
            attempt: p.attempt,
            max_attempts: p.max_attempts,
            position_ms: p.position_ms,
            duration_ms: p.duration_ms,
            buffered_ms: p.buffered_ms,
            buffering_percent: p.buffering_percent,
            volume: p.volume,
            muted: p.muted,
            speed: p.speed,
            quality: p.quality.into(),
            qualities: p.qualities.iter().map(Into::into).collect(),
            subtitle_delay_ms: (p.subtitle_delay * 1000.0).round() as i32,
            subtitle_size: (p.subtitle_scale * 100.0).round() as u16,
            audio_tracks: in_video(p.tracks.iter(), TrackKind::Audio),
            subtitle_tracks: self.subtitles.list(p),
            title,
            previous,
            timing: p.timing.as_ref().map(Into::into),
            next: p.next.as_ref().map(Into::into),
            failures: p.failures.iter().map(Into::into).collect(),
            offered_stream_id: p.offered_stream_id.clone(),
            chosen_by_user: p.chosen_by_user,
            notice: p.notice.clone().filter(|_| !failed),
            torrent: p.torrent.map(Into::into),
            torrent_notice: p.torrent_notice.as_ref().map(Into::into),
            error: failed.then(|| {
                let message = p.notice.clone();
                AppError::new(
                    ErrorCode::NothingToPlay,
                    message.unwrap_or_else(|| "No source could be played.".to_owned()),
                )
            }),
        }
    }
}
