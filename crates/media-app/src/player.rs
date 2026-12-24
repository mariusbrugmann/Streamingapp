//! Describes playback to the interface.

use std::sync::Arc;

use media_core::{
    playback::{Engine, PlaybackPhase, PlaybackSnapshot},
    player::TrackKind,
};

use crate::{
    Emit,
    api::{AppError, AppEvent, ErrorCode, PlayerSnapshot, Track},
    recorder::Recorder,
    sessions::Titles,
    text::clean,
};

/// Sends every change until the engine is gone.
pub fn report(engine: &Engine, titles: Arc<Titles>, recorder: Arc<Recorder>, emit: Emit) {
    let mut updates = engine.updates();
    tokio::spawn(async move {
        while updates.changed().await.is_ok() {
            let player = {
                let now = updates.borrow_and_update().clone();
                titles.follow(now.session_id.as_deref());
                recorder.follow(&now, |id| titles.watching(id));
                snapshot(&now, &titles)
            };
            emit(AppEvent::PlayerChanged { player });
        }
    });
}

pub fn snapshot(p: &PlaybackSnapshot, titles: &Titles) -> PlayerSnapshot {
    let (title, previous) = titles.playing(p.session_id.as_deref());
    let tracks = |kind: TrackKind| -> Vec<Track> {
        p.tracks
            .iter()
            .filter(|track| track.kind == kind)
            .map(|track| Track {
                id: track.id,
                label: clean(&track.label, 200),
                language: track.language.as_deref().map(|text| clean(text, 20)),
                selected: track.selected,
                source: "file".to_owned(),
            })
            .collect()
    };
    let failed = p.phase == PlaybackPhase::Failed;
    PlayerSnapshot {
        session_id: p.session_id.clone(),
        revision: p.revision,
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
        audio_tracks: tracks(TrackKind::Audio),
        subtitle_tracks: tracks(TrackKind::Subtitle),
        title,
        previous,
        timing: p.timing.as_ref().map(Into::into),
        next: p.next.as_ref().map(Into::into),
        failures: p.failures.iter().map(Into::into).collect(),
        offered_stream_id: p.offered_stream_id.clone(),
        chosen_by_user: p.chosen_by_user,
        notice: p.notice.clone().filter(|_| !failed),
        error: failed.then(|| {
            let message = p.notice.clone();
            AppError::new(
                ErrorCode::NothingToPlay,
                message.unwrap_or_else(|| "No source could be played.".to_owned()),
            )
        }),
    }
}
