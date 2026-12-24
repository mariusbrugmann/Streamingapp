//! Which source comes next. Pure rules without state.

use std::collections::HashSet;

use serde::Serialize;

use crate::{
    model::{StreamSource, Video},
    ranking::{Candidate, Quality, RankContext, Ranked},
};

/// Good enough to start at once instead of waiting for more addons.
pub fn acceptable(r: &Ranked, ctx: &RankContext) -> bool {
    r.is_candidate()
        && r.is_fast()
        && ctx
            .quality
            .is_met_by(r.candidate.facts.resolution, ctx.display_height)
}

/// Whether the engine can start it without a click. Hidden sources stay hidden.
pub fn startable(r: &Ranked, torrents: bool) -> bool {
    r.hidden_by.is_none() && has_player(&r.candidate, torrents)
}

/// Whether the engine can play it at all.
pub fn has_player(candidate: &Candidate, torrents: bool) -> bool {
    match candidate.stream.source {
        StreamSource::Direct { .. } => true,
        StreamSource::Torrent { .. } => torrents,
        _ => false,
    }
}

/// The best source not tried yet. One whose test failed is still worth a try, last.
pub fn next_candidate<'a>(
    ranked: &'a [Ranked],
    tried: &HashSet<String>,
    torrents: bool,
) -> Option<&'a Ranked> {
    ranked
        .iter()
        .find(|r| startable(r, torrents) && !tried.contains(&r.candidate.stream_id))
}

/// The episode to open a series with: the first released one that is not a special.
/// `today` is written `YYYY-MM-DD`.
pub fn first_video<'a>(videos: &'a [Video], today: &str) -> Option<&'a Video> {
    let released = || videos.iter().filter(|v| is_released(v, today));
    released()
        .filter_map(|v| Some((number(v)?, v)))
        .filter(|(at, _)| at.0 > 0)
        .min_by_key(|(at, _)| *at)
        .map(|(_, v)| v)
        .or_else(|| released().next())
        .or_else(|| videos.first())
}

/// The episode before this one. Specials and the story stay apart.
pub fn previous_video<'a>(videos: &'a [Video], current_id: &str) -> Option<&'a Video> {
    let index = videos.iter().position(|v| v.id == current_id)?;
    let Some(current) = number(&videos[index]) else {
        return videos[..index].last();
    };
    videos
        .iter()
        .filter_map(|v| Some((number(v)?, v)))
        .filter(|(at, _)| *at < current && (at.0 == 0) == (current.0 == 0))
        .max_by_key(|(at, _)| *at)
        .map(|(_, v)| v)
}

pub(crate) fn is_released(video: &Video, today: &str) -> bool {
    video
        .released
        .as_ref()
        .is_none_or(|date| date.chars().take(10).le(today.chars()))
}

/// The episode after this one. `today` is written `YYYY-MM-DD`; episodes released later
/// are skipped, those without a date are not.
pub fn next_video<'a>(videos: &'a [Video], current_id: &str, today: &str) -> Option<&'a Video> {
    let index = videos.iter().position(|v| v.id == current_id)?;
    let released = |v: &&Video| is_released(v, today);
    let Some(current) = number(&videos[index]) else {
        return videos[index + 1..].iter().find(released);
    };
    videos
        .iter()
        .filter(released)
        .filter_map(|v| Some((number(v)?, v)))
        // Season 0 holds specials, which stand outside the story.
        .filter(|(next, _)| *next > current && (next.0 == 0) == (current.0 == 0))
        .min_by_key(|(next, _)| *next)
        .map(|(_, v)| v)
}

/// For example `S2 E4 · Title`.
pub fn video_label(video: &Video) -> String {
    let number = number(video).map(|(season, episode)| format!("S{season} E{episode}"));
    match number {
        Some(number) if video.title.is_empty() => number,
        Some(number) => format!("{number} · {}", video.title),
        None => video.title.clone(),
    }
}

pub(crate) fn number(video: &Video) -> Option<(u32, u32)> {
    Some((video.season?, video.episode?))
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QualityOption {
    pub value: Quality,
    pub available: bool,
    /// Why it is not available.
    pub reason: Option<String>,
}

/// The quality menu, highest first.
pub fn quality_options(ranked: &[Ranked], ctx: &RankContext, torrents: bool) -> Vec<QualityOption> {
    [
        Quality::Auto,
        Quality::Fixed(2160),
        Quality::Fixed(1440),
        Quality::Fixed(1080),
        Quality::Fixed(720),
        Quality::Lower,
    ]
    .into_iter()
    .map(|value| {
        let mut matching = ranked.iter().filter(|r| {
            has_player(&r.candidate, torrents)
                && (value == Quality::Auto
                    || value.is_met_by(r.candidate.facts.resolution, ctx.display_height))
        });
        let hidden = matching.clone().next().is_some();
        let available = matching.any(|r| r.hidden_by.is_none());
        let reason = match (available, hidden) {
            (true, _) => None,
            (false, true) => Some("Hidden by your filters".to_owned()),
            (false, false) => Some("No source at this quality".to_owned()),
        };
        QualityOption {
            value,
            available,
            reason,
        }
    })
    .collect()
}
