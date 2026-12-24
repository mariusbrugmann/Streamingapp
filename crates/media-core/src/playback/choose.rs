//! Which source comes next. Pure rules without state.

use std::collections::HashSet;

use crate::{
    model::StreamSource,
    ranking::{RankContext, Ranked},
};

/// Good enough to start at once instead of waiting for more addons.
pub fn acceptable(r: &Ranked, ctx: &RankContext) -> bool {
    r.is_candidate()
        && r.is_fast()
        && ctx
            .quality
            .is_met_by(r.candidate.facts.resolution, ctx.display_height)
}

/// The best source not tried yet. One whose test failed is still worth a try, last.
pub fn next_candidate<'a>(
    ranked: &'a [Ranked],
    tried: &HashSet<String>,
    torrents: bool,
) -> Option<&'a Ranked> {
    ranked.iter().find(|r| {
        let startable = match r.candidate.stream.source {
            StreamSource::Direct { .. } => true,
            StreamSource::Torrent { .. } => torrents,
            _ => false,
        };
        startable && r.hidden_by.is_none() && !tried.contains(&r.candidate.stream_id)
    })
}
