//! Which source comes next. Pure rules without state.

use std::collections::HashSet;

use serde::Serialize;

use crate::{
    model::StreamSource,
    ranking::{Quality, RankContext, Ranked},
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
    r.hidden_by.is_none() && has_player(r, torrents)
}

fn has_player(r: &Ranked, torrents: bool) -> bool {
    match r.candidate.stream.source {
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
            has_player(r, torrents)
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
