//! Filters sources and orders them: fast to start first, then the best quality wanted.

use std::{cmp::Reverse, time::Duration};

use serde::{Deserialize, Serialize, Serializer};

use crate::{
    model::{RawStream, StreamSource},
    registry::Tier,
    stream_text::{ReleaseType, StreamFacts},
};

// Initial values. The release benchmarks will tune them.

/// A source expected to start within this time counts as fast.
const FAST_MS: u32 = 2500;
/// Time from a successful link test to the first frame.
const AFTER_PROBE_MS: u32 = 500;
const LABELLED_CACHED_MS: u32 = 1200;
const LABELLED_UNCACHED_MS: u32 = 20_000;
/// Just under the limit: with no evidence, a direct link is assumed to be fast.
const DIRECT_MS: u32 = 2400;
const HEALTHY_TORRENT_MS: u32 = 8000;
const OTHER_TORRENT_MS: u32 = 20_000;
const HEALTHY_SEEDERS: u32 = 20;
/// A tested torrent with fewer than this counts as slow, however soon it answered.
const FEW_PEERS: u32 = 5;
/// Lowest believable bitrate for each resolution, in Mbps.
const LOWEST_MBPS: [(u16, f64); 6] = [
    (2160, 8.0),
    (1440, 4.0),
    (1080, 2.0),
    (720, 1.0),
    (576, 0.8),
    (480, 0.6),
];
/// Newer codecs reach the same quality with roughly this share of the bitrate.
const EFFICIENT_CODEC_SHARE: f64 = 0.6;
/// Largest share of the measured connection speed a source may need.
const USABLE_THROUGHPUT: f64 = 0.7;

const STANDARD_HEIGHTS: [u16; 6] = [2160, 1440, 1080, 720, 576, 480];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Quality {
    /// The best the display can show.
    Auto,
    Fixed(u16),
    /// Anything below 720p.
    Lower,
}

/// `"auto"`, `"lower"` or the number of lines.
impl Serialize for Quality {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Quality::Auto => serializer.serialize_str("auto"),
            Quality::Fixed(height) => serializer.serialize_u16(*height),
            Quality::Lower => serializer.serialize_str("lower"),
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HdrRule {
    #[default]
    Any,
    Only,
    Never,
}

/// Saved with the profile, so new fields need a default.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Filters {
    pub min_resolution: Option<u16>,
    pub max_resolution: Option<u16>,
    pub max_size_bytes: Option<u64>,
    pub min_mbps: Option<f64>,
    pub max_mbps: Option<f64>,
    /// ISO 639-2 codes. Preferred, never required: many addons do not state a language.
    pub languages: Vec<String>,
    pub hdr: HdrRule,
    pub blocked_codecs: Vec<String>,
    pub blocked_releases: Vec<ReleaseType>,
    pub blocked_words: Vec<String>,
    /// Off until the user has accepted that torrents expose their IP address. Saved
    /// with that answer, not here.
    #[serde(skip)]
    pub allow_torrents: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RankContext {
    pub quality: Quality,
    pub display_height: u16,
    pub runtime: Option<Duration>,
    pub throughput_mbps: Option<f64>,
    /// What the previous episode played from.
    pub follow: Option<Follow>,
    pub filters: Filters,
    pub plays: Plays,
}

/// The kinds of source, beyond direct links, that this app has a player for. Others are
/// listed but never chosen.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Plays {
    pub torrents: bool,
    pub youtube: bool,
}

/// Sources like the previous episode's come first among equals.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Follow {
    pub binge_group: Option<String>,
    pub install_ids: Vec<String>,
}

impl Follow {
    /// Lower is closer: the same release, then the same addon.
    fn distance(&self, c: &Candidate) -> u8 {
        if self.binge_group.is_some() && self.binge_group == c.stream.binge_group {
            0
        } else if c.install_ids.iter().any(|id| self.install_ids.contains(id)) {
            1
        } else {
            2
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Probe {
    #[default]
    None,
    Running,
    Ok {
        ms: u32,
    },
    /// Nothing within the limit. It may still play, only later.
    NoAnswer,
    Failed,
}

/// What a test says about a source, the same for links and torrents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Health {
    NotTested,
    Testing,
    Fast,
    Slow,
    NoAnswer,
    Dead,
}

pub fn health(c: &Candidate) -> Health {
    match c.probe {
        Probe::None => Health::NotTested,
        Probe::Running => Health::Testing,
        Probe::Ok { .. } if starts_fast(c) => Health::Fast,
        Probe::Ok { .. } => Health::Slow,
        Probe::NoAnswer => Health::NoAnswer,
        Probe::Failed => Health::Dead,
    }
}

fn starts_fast(c: &Candidate) -> bool {
    // A few people can leave at any time.
    let is_thin = matches!(c.probe, Probe::Ok { .. }) && c.peers.is_some_and(|n| n < FEW_PEERS);
    c.probe != Probe::NoAnswer && !is_thin && estimate_start_ms(c).is_some_and(|ms| ms <= FAST_MS)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub stream_id: String,
    pub stream: RawStream,
    pub facts: StreamFacts,
    /// Every addon that offered this source.
    pub install_ids: Vec<String>,
    pub addon_names: Vec<String>,
    pub tier: Tier,
    pub addon_order: i64,
    /// Whether at least one of the addons lets the app test its links.
    pub allow_probe: bool,
    pub probe: Probe,
    /// How many people a test of the torrent found.
    pub peers: Option<u32>,
    /// Recent time to first frame for this addon and host.
    pub history_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Ranked {
    pub candidate: Candidate,
    pub playable: bool,
    pub start_ms: Option<u32>,
    pub bitrate_mbps: Option<f64>,
    /// The filter that hides this source, in words the user knows.
    pub hidden_by: Option<String>,
    pub reasons: Vec<String>,
}

impl Ranked {
    pub fn is_fast(&self) -> bool {
        starts_fast(&self.candidate)
    }

    /// Whether the app may start it without the user choosing it.
    pub fn is_candidate(&self) -> bool {
        self.playable && self.hidden_by.is_none() && self.candidate.probe != Probe::Failed
    }
}

impl Quality {
    fn target(self, display_height: u16) -> u16 {
        match self {
            Quality::Auto => STANDARD_HEIGHTS
                .into_iter()
                .find(|height| *height <= display_height)
                .unwrap_or(480),
            Quality::Fixed(height) => height,
            Quality::Lower => 576,
        }
    }

    pub fn is_met_by(self, resolution: Option<u16>, display_height: u16) -> bool {
        let Some(resolution) = resolution else {
            return false;
        };
        match self {
            Quality::Lower => resolution < 720,
            _ => resolution == self.target(display_height),
        }
    }
}

/// Orders sources best first. Hidden ones come last.
pub fn rank(candidates: Vec<Candidate>, ctx: &RankContext) -> Vec<Ranked> {
    let mut ranked: Vec<Ranked> = candidates
        .into_iter()
        .map(|candidate| assess(candidate, ctx))
        .collect();
    ranked.sort_by_cached_key(|r| sort_key(r, ctx));
    ranked
}

/// Uses the strongest evidence available: a test, then past starts, then labels.
pub fn estimate_start_ms(c: &Candidate) -> Option<u32> {
    if let Probe::Ok { ms } = c.probe {
        return Some(ms.saturating_add(AFTER_PROBE_MS));
    }
    if c.history_ms.is_some() {
        return c.history_ms;
    }
    match (&c.stream.source, c.facts.cached) {
        (StreamSource::External { .. } | StreamSource::Unsupported { .. }, _) => None,
        (_, Some(true)) => Some(LABELLED_CACHED_MS),
        (_, Some(false)) => Some(LABELLED_UNCACHED_MS),
        (StreamSource::Torrent { .. }, None) => {
            let healthy = c.facts.seeders.is_some_and(|n| n >= HEALTHY_SEEDERS);
            Some(if healthy {
                HEALTHY_TORRENT_MS
            } else {
                OTHER_TORRENT_MS
            })
        }
        (StreamSource::Direct { .. } | StreamSource::YouTube { .. }, None) => Some(DIRECT_MS),
    }
}

fn assess(candidate: Candidate, ctx: &RankContext) -> Ranked {
    let bitrate_mbps = bitrate(candidate.facts.size_bytes, ctx.runtime);
    let mut ranked = Ranked {
        playable: match candidate.stream.source {
            StreamSource::Direct { .. } => true,
            StreamSource::Torrent { .. } => ctx.plays.torrents,
            StreamSource::YouTube { .. } => ctx.plays.youtube,
            StreamSource::External { .. } | StreamSource::Unsupported { .. } => false,
        },
        start_ms: estimate_start_ms(&candidate),
        bitrate_mbps,
        hidden_by: hidden_by(&candidate, bitrate_mbps, &ctx.filters),
        reasons: Vec::new(),
        candidate,
    };
    ranked.reasons = reasons(&ranked, ctx);
    ranked
}

fn bitrate(size_bytes: Option<u64>, runtime: Option<Duration>) -> Option<f64> {
    let seconds = runtime?.as_secs_f64();
    (seconds > 0.0).then_some(size_bytes? as f64 * 8.0 / seconds / 1e6)
}

fn quality_name(resolution: Option<u16>) -> String {
    match resolution {
        Some(2160) => "4K".to_owned(),
        Some(height) => format!("{height}p"),
        None => "Unknown quality".to_owned(),
    }
}

fn release_name(release: ReleaseType) -> &'static str {
    match release {
        ReleaseType::Cam => "CAM",
        ReleaseType::Telesync => "Telesync",
        ReleaseType::Telecine => "Telecine",
        ReleaseType::Screener => "Screener",
        ReleaseType::WebRip => "WEBRip",
        ReleaseType::WebDl => "WEB-DL",
        ReleaseType::BluRay => "BluRay",
        ReleaseType::Remux => "Remux",
    }
}

fn hidden_by(c: &Candidate, bitrate: Option<f64>, filters: &Filters) -> Option<String> {
    let facts = &c.facts;
    // A limit applies only when both it and the value are known.
    let over =
        |value: Option<f64>, limit: Option<f64>| value.zip(limit).is_some_and(|(v, l)| v > l);
    let under =
        |value: Option<f64>, limit: Option<f64>| value.zip(limit).is_some_and(|(v, l)| v < l);
    let resolution = facts.resolution.map(f64::from);

    if matches!(c.stream.source, StreamSource::Torrent { .. }) && !filters.allow_torrents {
        return Some("Torrents are off".to_owned());
    }
    if let Some(release) = facts.release_type
        && filters.blocked_releases.contains(&release)
    {
        return Some(release_name(release).to_owned());
    }
    if under(resolution, filters.min_resolution.map(f64::from))
        || over(resolution, filters.max_resolution.map(f64::from))
    {
        return Some(quality_name(facts.resolution));
    }
    if over(
        facts.size_bytes.map(|n| n as f64),
        filters.max_size_bytes.map(|n| n as f64),
    ) {
        return Some("File size".to_owned());
    }
    if under(bitrate, filters.min_mbps) || over(bitrate, filters.max_mbps) {
        return Some("Bitrate".to_owned());
    }
    if filters.hdr == HdrRule::Never && facts.hdr.is_some() {
        return facts.hdr.clone();
    }
    if let Some(codec) = &facts.video_codec
        && filters
            .blocked_codecs
            .iter()
            .any(|blocked| blocked.eq_ignore_ascii_case(codec))
    {
        return Some(codec.clone());
    }
    let text = [&c.stream.name, &c.stream.description, &c.stream.filename]
        .into_iter()
        .flatten()
        .map(|text| text.to_lowercase())
        .collect::<Vec<_>>();
    filters
        .blocked_words
        .iter()
        .map(|word| word.trim())
        .find(|word| !word.is_empty() && text.iter().any(|t| t.contains(&word.to_lowercase())))
        .map(|word| format!("Blocked word: {word}"))
}

fn looks_low_quality(r: &Ranked) -> bool {
    let facts = &r.candidate.facts;
    let efficient = matches!(facts.video_codec.as_deref(), Some("HEVC" | "AV1"));
    let share = if efficient {
        EFFICIENT_CODEC_SHARE
    } else {
        1.0
    };
    LOWEST_MBPS
        .iter()
        .find(|(height, _)| Some(*height) == facts.resolution)
        .zip(r.bitrate_mbps)
        .is_some_and(|((_, lowest), bitrate)| bitrate < lowest * share)
}

fn too_heavy(r: &Ranked, ctx: &RankContext) -> bool {
    ctx.throughput_mbps
        .zip(r.bitrate_mbps)
        .is_some_and(|(speed, bitrate)| bitrate > speed * USABLE_THROUGHPUT)
}

fn missing_filtered_value(r: &Ranked, filters: &Filters) -> bool {
    let facts = &r.candidate.facts;
    let resolution_matters = filters.min_resolution.is_some() || filters.max_resolution.is_some();
    let bitrate_matters = filters.min_mbps.is_some() || filters.max_mbps.is_some();
    (resolution_matters && facts.resolution.is_none())
        || (filters.max_size_bytes.is_some() && facts.size_bytes.is_none())
        || (bitrate_matters && r.bitrate_mbps.is_none())
        || (filters.hdr == HdrRule::Only && facts.hdr.is_none())
}

fn reasons(r: &Ranked, ctx: &RankContext) -> Vec<String> {
    let quality = quality_name(r.candidate.facts.resolution);
    let mut reasons = Vec::new();
    match r.candidate.probe {
        Probe::None | Probe::Running if r.candidate.history_ms.is_some() => {
            reasons.push(if r.is_fast() {
                "Usually starts fast".to_owned()
            } else {
                "Usually starts slowly".to_owned()
            });
        }
        _ => {}
    }
    if looks_low_quality(r) {
        reasons.push(format!("{quality} looked low quality"));
    }
    if too_heavy(r, ctx) {
        reasons.push("Too heavy for this connection".to_owned());
    }
    reasons.insert(0, quality);
    reasons
}

/// Compared field by field, smallest first.
fn sort_key(r: &Ranked, ctx: &RankContext) -> impl Ord + use<> {
    let c = &r.candidate;
    let resolution = c.facts.resolution;
    // Someone who names a quality wants it even when another would start sooner.
    let misses_chosen_quality =
        ctx.quality != Quality::Auto && !ctx.quality.is_met_by(resolution, ctx.display_height);
    let target = ctx.quality.target(ctx.display_height);
    let distance = match resolution {
        Some(height) if height <= target => (0, target - height),
        Some(height) => (1, height - target),
        None => (2, 0),
    };
    let is_torrent = matches!(c.stream.source, StreamSource::Torrent { .. });
    let wanted = &ctx.filters.languages;
    let language = if wanted.is_empty() || c.facts.languages.iter().any(|l| wanted.contains(l)) {
        0
    } else if c.facts.languages.is_empty() {
        1
    } else {
        2
    };
    (
        (
            r.hidden_by.is_some(),
            !r.playable,
            match c.probe {
                Probe::Failed => 2,
                Probe::NoAnswer => 1,
                _ => 0,
            },
            matches!(c.stream.source, StreamSource::YouTube { .. }),
            misses_chosen_quality,
            !r.is_fast(),
            // An unknown resolution is a doubt too, never an advantage.
            looks_low_quality(r) || too_heavy(r, ctx) || resolution.is_none(),
        ),
        (
            distance,
            ctx.follow.as_ref().map_or(0, |follow| follow.distance(c)),
            missing_filtered_value(r, &ctx.filters),
            language,
            c.tier,
            r.start_ms.unwrap_or(u32::MAX),
            // For a torrent, more people who have it all is the best sign there is before a test.
            is_torrent.then_some(Reverse(c.facts.seeders)),
            c.addon_order,
            c.stream_id.clone(),
        ),
    )
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;

    const GB: u64 = 1_000_000_000;

    fn direct() -> StreamSource {
        StreamSource::Direct {
            url: Url::parse("https://a.example/v").unwrap(),
            headers: vec![],
        }
    }

    fn torrent(seeders: Option<u32>) -> Candidate {
        let mut c = source("torrent", 1080, 800);
        c.stream.source = StreamSource::Torrent {
            info_hash: "a".repeat(40),
            file_idx: None,
            trackers: vec![],
        };
        c.history_ms = None;
        c.facts.seeders = seeders;
        c
    }

    fn source(id: &str, resolution: u16, history_ms: u32) -> Candidate {
        Candidate {
            stream_id: id.to_owned(),
            stream: RawStream {
                source: direct(),
                name: None,
                description: None,
                filename: None,
                video_size: None,
                video_hash: None,
                binge_group: None,
                subtitles: vec![],
            },
            facts: StreamFacts {
                resolution: Some(resolution),
                ..StreamFacts::default()
            },
            install_ids: vec!["i".into()],
            addon_names: vec!["A".into()],
            tier: Tier::Primary,
            addon_order: 1,
            allow_probe: true,
            probe: Probe::None,
            peers: None,
            history_ms: Some(history_ms),
        }
    }

    fn sized(id: &str, resolution: u16, size: u64) -> Candidate {
        let mut c = source(id, resolution, 800);
        c.facts.size_bytes = Some(size);
        c
    }

    fn context() -> RankContext {
        RankContext {
            plays: Plays {
                torrents: true,
                youtube: true,
            },
            quality: Quality::Auto,
            display_height: 2160,
            runtime: Some(Duration::from_secs(7200)),
            throughput_mbps: None,
            follow: None,
            filters: Filters::default(),
        }
    }

    fn order(ranked: &[Ranked]) -> Vec<&str> {
        ranked
            .iter()
            .map(|r| r.candidate.stream_id.as_str())
            .collect()
    }

    #[test]
    fn fast_1080_beats_slow_4k() {
        let r = rank(
            vec![source("4k", 2160, 6000), source("hd", 1080, 800)],
            &context(),
        );
        assert_eq!(order(&r), ["hd", "4k"]);
    }

    #[test]
    fn display_limits_automatic_quality() {
        let both = || vec![source("4k", 2160, 800), source("hd", 1080, 800)];
        assert_eq!(order(&rank(both(), &context())), ["4k", "hd"]);
        let mut ctx = context();
        ctx.display_height = 1080;
        assert_eq!(order(&rank(both(), &ctx)), ["hd", "4k"]);
        ctx.display_height = 1200;
        assert_eq!(order(&rank(both(), &ctx)), ["hd", "4k"]);
    }

    #[test]
    fn low_bitrate_4k_loses() {
        let r = rank(
            vec![sized("4k", 2160, 3 * GB), sized("hd", 1080, 8 * GB)],
            &context(),
        );
        assert_eq!(order(&r), ["hd", "4k"]);
        assert!(
            r[1].reasons.contains(&"4K looked low quality".to_owned()),
            "{:?}",
            r[1].reasons
        );
        assert!((r[1].bitrate_mbps.unwrap() - 3.33).abs() < 0.01);
        let mut ctx = context();
        ctx.runtime = None;
        let r = rank(
            vec![sized("4k", 2160, 3 * GB), sized("hd", 1080, 8 * GB)],
            &ctx,
        );
        assert_eq!(
            order(&r),
            ["4k", "hd"],
            "without a runtime nothing is known to be wrong"
        );
    }

    #[test]
    fn too_heavy_for_connection_loses() {
        let mut ctx = context();
        ctx.throughput_mbps = Some(100.0);
        let r = rank(
            vec![sized("80", 2160, 72 * GB), sized("20", 1080, 18 * GB)],
            &ctx,
        );
        assert_eq!(order(&r), ["20", "80"]);
    }

    #[test]
    fn unknown_is_kept_but_lower() {
        let mut ctx = context();
        ctx.filters.max_size_bytes = Some(20 * GB);
        let r = rank(
            vec![
                source("unknown", 1080, 100),
                sized("known", 1080, 8 * GB),
                sized("big", 1080, 30 * GB),
            ],
            &ctx,
        );
        assert_eq!(order(&r), ["known", "unknown", "big"]);
        assert_eq!(r[1].hidden_by, None);
        assert!(r[2].hidden_by.is_some());
    }

    #[test]
    fn filtered_is_hidden_with_reason() {
        let mut ctx = context();
        ctx.filters.blocked_releases = vec![ReleaseType::Cam];
        let mut cam = source("cam", 1080, 100);
        cam.facts.release_type = Some(ReleaseType::Cam);
        let r = rank(vec![cam, source("hd", 720, 5000)], &ctx);
        assert_eq!(order(&r), ["hd", "cam"]);
        assert_eq!(r[1].hidden_by.as_deref(), Some("CAM"));
    }

    #[test]
    fn every_filter_hides() {
        let hides = |filters: Filters, change: fn(&mut Candidate)| {
            let mut c = sized("x", 1080, 9 * GB); // 10 Mbps
            change(&mut c);
            let ctx = RankContext {
                filters,
                ..context()
            };
            rank(vec![c], &ctx)[0].hidden_by.is_some()
        };
        let f = Filters::default;
        assert!(!hides(f(), |_| {}));
        assert!(hides(
            Filters {
                min_resolution: Some(1440),
                ..f()
            },
            |_| {}
        ));
        assert!(hides(
            Filters {
                max_resolution: Some(720),
                ..f()
            },
            |_| {}
        ));
        assert!(hides(
            Filters {
                min_mbps: Some(11.0),
                ..f()
            },
            |_| {}
        ));
        assert!(hides(
            Filters {
                max_mbps: Some(9.0),
                ..f()
            },
            |_| {}
        ));
        let hdr = |c: &mut Candidate| c.facts.hdr = Some("HDR10".into());
        assert!(hides(
            Filters {
                hdr: HdrRule::Never,
                ..f()
            },
            hdr
        ));
        assert!(!hides(
            Filters {
                hdr: HdrRule::Only,
                ..f()
            },
            hdr
        ));
        assert!(
            !hides(
                Filters {
                    hdr: HdrRule::Only,
                    ..f()
                },
                |_| {}
            ),
            "unknown is not hidden"
        );
        assert!(hides(
            Filters {
                blocked_codecs: vec!["av1".into()],
                ..f()
            },
            |c| { c.facts.video_codec = Some("AV1".into()) }
        ));
        assert!(hides(
            Filters {
                blocked_words: vec!["Sample".into()],
                ..f()
            },
            |c| { c.stream.filename = Some("film.SAMPLE.mkv".into()) }
        ));
        assert!(!hides(
            Filters {
                blocked_words: vec![" ".into()],
                ..f()
            },
            |c| { c.stream.name = Some("a b".into()) }
        ));
    }

    #[test]
    fn fixed_quality_prefers_exact_then_lower_then_higher() {
        let mut ctx = context();
        ctx.quality = Quality::Fixed(1080);
        let r = rank(vec![source("4k", 2160, 800), source("720", 720, 800)], &ctx);
        assert_eq!(order(&r), ["720", "4k"]);
        let all = vec![
            source("4k", 2160, 800),
            source("720", 720, 800),
            source("hd", 1080, 6000),
        ];
        assert_eq!(
            order(&rank(all, &ctx)),
            ["hd", "720", "4k"],
            "asked for by name, even if slow"
        );
        ctx.quality = Quality::Lower;
        let r = rank(vec![source("720", 720, 800), source("480", 480, 800)], &ctx);
        assert_eq!(order(&r), ["480", "720"]);
    }

    #[test]
    fn only_direct_and_accepted_torrents_play() {
        let mut youtube = source("youtube", 2160, 100);
        youtube.stream.source = StreamSource::YouTube { id: "x".into() };
        let mut external = source("external", 2160, 100);
        external.stream.source = StreamSource::External {
            url: Url::parse("https://a.example").unwrap(),
        };
        let mut unsupported = source("unsupported", 2160, 100);
        unsupported.stream.source = StreamSource::Unsupported { reason: "no" };
        let all = vec![
            unsupported,
            external,
            youtube,
            torrent(Some(50)),
            source("hd", 720, 9000),
        ];
        let r = rank(all.clone(), &context());
        assert_eq!(r[0].candidate.stream_id, "hd");
        assert_eq!(r[1].candidate.stream_id, "youtube");
        let playable = |r: &[Ranked]| {
            r.iter()
                .filter(|r| r.playable && r.hidden_by.is_none())
                .count()
        };
        assert_eq!(playable(&r), 2, "torrents wait until the user accepts them");
        let mut ctx = context();
        ctx.filters.allow_torrents = true;
        assert_eq!(playable(&rank(all, &ctx)), 3);
    }

    fn tested(mut c: Candidate, probe: Probe, peers: Option<u32>) -> Candidate {
        c.probe = probe;
        c.peers = peers;
        c
    }

    #[test]
    fn health_follows_the_expected_start() {
        let link = |probe| health(&tested(source("hd", 1080, 800), probe, None));
        assert_eq!(link(Probe::None), Health::NotTested);
        assert_eq!(link(Probe::Running), Health::Testing);
        assert_eq!(link(Probe::Ok { ms: 2000 }), Health::Fast);
        assert_eq!(link(Probe::Ok { ms: 2001 }), Health::Slow);
        assert_eq!(link(Probe::NoAnswer), Health::NoAnswer);
        assert_eq!(link(Probe::Failed), Health::Dead);
        let swarm = |peers| health(&tested(torrent(None), Probe::Ok { ms: 900 }, Some(peers)));
        assert_eq!(swarm(5), Health::Fast);
        assert_eq!(swarm(4), Health::Slow);
    }

    #[test]
    fn no_answer_ranks_between_untested_and_dead() {
        let r = rank(
            vec![
                tested(source("dead", 1080, 100), Probe::Failed, None),
                tested(source("silent", 1080, 100), Probe::NoAnswer, None),
                source("untested", 480, 9000),
            ],
            &context(),
        );
        assert_eq!(order(&r), ["untested", "silent", "dead"]);
        let may_start: Vec<_> = r.iter().map(Ranked::is_candidate).collect();
        assert_eq!(may_start, [true, true, false]);
        assert!(!r[1].is_fast(), "what it did before does not count now");
    }

    #[test]
    fn a_tested_torrent_beats_a_slower_direct_link() {
        let mut ctx = context();
        ctx.filters.allow_torrents = true;
        let all = |peers| {
            vec![
                tested(source("link", 1080, 800), Probe::Ok { ms: 1900 }, None),
                tested(torrent(None), Probe::Ok { ms: 600 }, Some(peers)),
            ]
        };
        assert_eq!(order(&rank(all(9), &ctx)), ["torrent", "link"]);
        assert_eq!(order(&rank(all(2), &ctx)), ["link", "torrent"]);
    }

    #[test]
    fn order_is_stable() {
        let list = || {
            vec![
                source("c", 1080, 800),
                source("a", 1080, 800),
                source("b", 1080, 800),
            ]
        };
        let mut reversed = list();
        reversed.reverse();
        assert_eq!(order(&rank(list(), &context())), ["a", "b", "c"]);
        assert_eq!(order(&rank(reversed, &context())), ["a", "b", "c"]);
    }

    #[test]
    fn failed_probe_is_last_among_playable() {
        let mut failed = source("failed", 2160, 100);
        failed.probe = Probe::Failed;
        let r = rank(vec![failed, source("slow", 480, 9000)], &context());
        assert_eq!(order(&r), ["slow", "failed"]);
    }

    #[test]
    fn ties_use_language_then_tier_then_speed() {
        let mut ctx = context();
        ctx.filters.languages = vec!["nld".into()];
        let mut dutch = source("dutch", 1080, 2000);
        dutch.facts.languages = vec!["nld".into()];
        dutch.tier = Tier::Backup;
        let mut french = source("french", 1080, 100);
        french.facts.languages = vec!["fra".into()];
        let mut backup = source("backup", 1080, 100);
        backup.tier = Tier::Backup;
        let list = vec![
            french,
            backup,
            source("slower", 1080, 900),
            source("faster", 1080, 300),
            dutch,
        ];
        assert_eq!(
            order(&rank(list, &ctx)),
            ["dutch", "faster", "slower", "backup", "french"]
        );
    }

    #[test]
    fn estimates_use_the_best_evidence() {
        let mut c = source("x", 1080, 700);
        assert_eq!(estimate_start_ms(&c), Some(700));
        c.facts.cached = Some(false);
        assert_eq!(
            estimate_start_ms(&c),
            Some(700),
            "measurements outrank labels"
        );
        c.history_ms = None;
        assert_eq!(estimate_start_ms(&c), Some(20_000));
        c.facts.cached = Some(true);
        assert_eq!(estimate_start_ms(&c), Some(1200));
        c.probe = Probe::Ok { ms: 150 };
        assert_eq!(estimate_start_ms(&c), Some(650));
        assert_eq!(estimate_start_ms(&source_without_evidence()), Some(2400));
        assert_eq!(estimate_start_ms(&torrent(Some(20))), Some(8000));
        assert_eq!(estimate_start_ms(&torrent(None)), Some(20_000));
    }

    fn source_without_evidence() -> Candidate {
        let mut c = source("x", 1080, 0);
        c.history_ms = None;
        c
    }

    #[test]
    fn low_quality_or_unidentified_sources_do_not_beat_a_sound_one() {
        let mut ctx = context();
        ctx.display_height = 1080;
        let mut unlabelled = source("unlabelled", 0, 800);
        unlabelled.facts.resolution = None;
        let mut efficient = sized("1080", 1080, 1_600_000_000);
        efficient.facts.video_codec = Some("HEVC".into());
        let r = rank(
            vec![
                sized("480", 480, GB / 2),
                unlabelled,
                sized("720", 720, 800_000_000),
                efficient,
            ],
            &ctx,
        );
        assert_eq!(order(&r), ["1080", "720", "480", "unlabelled"]);
    }
}
