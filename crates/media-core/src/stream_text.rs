//! Reads quality, size and similar details from the free text addons attach to streams.
//!
//! The protocol has no fields for these. Anything not clearly stated stays unknown.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::model::RawStream;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct StreamFacts {
    pub resolution: Option<u16>,
    pub size_bytes: Option<u64>,
    pub seeders: Option<u32>,
    /// What the addon claims, not something the app has checked.
    pub cached: Option<bool>,
    pub hdr: Option<String>,
    pub video_codec: Option<String>,
    pub audio: Option<String>,
    /// ISO 639-2 codes, in order of appearance.
    pub languages: Vec<String>,
    pub release_type: Option<ReleaseType>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseType {
    Cam,
    Telesync,
    Telecine,
    Screener,
    WebRip,
    WebDl,
    BluRay,
    Remux,
}

type Rules<T> = LazyLock<Vec<(Regex, T)>>;

fn rules<T: Copy>(table: &[(&str, T)]) -> Vec<(Regex, T)> {
    table
        .iter()
        .map(|(pattern, value)| (regex(pattern), *value))
        .collect()
}

fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("built-in patterns are valid")
}

// In every table the first matching row wins.

static RESOLUTION: Rules<u16> = LazyLock::new(|| {
    rules(&[
        (r"(?i)\b(2160[pi]|\d{4}x2160)\b", 2160),
        (r"(?i)\b(1440[pi]|\d{4}x1440)\b", 1440),
        (r"(?i)\b(1080[pi]|\d{4}x1080)\b", 1080),
        (r"(?i)\b(720[pi]|\d{3,4}x720)\b", 720),
        (r"(?i)\b576[pi]\b", 576),
        (r"(?i)\b540[pi]\b", 540),
        (r"(?i)\b480[pi]\b", 480),
        (r"(?i)\b360[pi]\b", 360),
        // Weaker evidence: a 1080p file can be "4K Remastered" or come from a UHD disc.
        (r"(?i)\b(4k|uhd)\b", 2160),
        (r"(?i)\b(2k|qhd)\b", 1440),
        (r"(?i)\bfhd\b", 1080),
    ])
});

static HDR: Rules<&str> = LazyLock::new(|| {
    rules(&[
        (r"(?i)\b(dv|dovi|dolby[ .]?vision)\b", "Dolby Vision"),
        (r"(?i)\bhdr10(\+|plus\b)", "HDR10+"),
        (r"(?i)\bhdr10\b", "HDR10"),
        (r"(?i)\bhdr\b", "HDR"),
        (r"\bHLG\b", "HLG"),
    ])
});

static VIDEO_CODEC: Rules<&str> = LazyLock::new(|| {
    rules(&[
        (r"(?i)\b(hevc|[xh][ .]?265)\b", "HEVC"),
        (r"(?i)\bav1\b", "AV1"),
        (r"(?i)\b(avc|[xh][ .]?264)\b", "H.264"),
        (r"(?i)\bvp9\b", "VP9"),
        (r"(?i)\b(xvid|divx)\b", "MPEG-4"),
    ])
});

static AUDIO: Rules<&str> = LazyLock::new(|| {
    rules(&[
        (r"(?i)\batmos\b", "Atmos"),
        (r"(?i)\btruehd\b", "TrueHD"),
        (r"(?i)\bdts[-: .]?(hd|x)\b", "DTS-HD"),
        (r"(?i)\bdts\b", "DTS"),
        (r"(?i)\b(ddp|e-?ac-?3|dd\+)", "E-AC3"),
        (r"(?i)\b(ac-?3\b|dd ?[257]\.[01])", "AC3"),
        (r"(?i)\bflac\b", "FLAC"),
        (r"(?i)\baac", "AAC"),
        (r"(?i)\bopus\b", "Opus"),
    ])
});

static RELEASE: Rules<ReleaseType> = LazyLock::new(|| {
    rules(&[
        (r"(?i)\b(h[dq]-?cam|cam-?rip)\b", ReleaseType::Cam),
        (r"(?i)\b(hd-?ts|telesync|ts-?rip)\b", ReleaseType::Telesync),
        (r"(?i)\b(hd-?tc|telecine)\b", ReleaseType::Telecine),
        (r"(?i)\b(dvd-?scr|screener|scr)\b", ReleaseType::Screener),
        (r"(?i)\bremux\b", ReleaseType::Remux),
        (r"(?i)\b(blu-?ray|b[dr]-?rip)\b", ReleaseType::BluRay),
        (r"(?i)\bweb-?rip\b", ReleaseType::WebRip),
        (r"(?i)\bweb[-. ]?dl\b", ReleaseType::WebDl),
    ])
});

// Also ordinary words, so these are read only after the title. Capitals matter for TS:
// ".ts" is a file type.
static SHORT_RELEASE: Rules<ReleaseType> = LazyLock::new(|| {
    rules(&[
        (r"\bCAM\b|[ .]cam[ .]", ReleaseType::Cam),
        (r"\bTS\b", ReleaseType::Telesync),
        (r"\bTC\b", ReleaseType::Telecine),
    ])
});

static CACHED: Rules<bool> = LazyLock::new(|| {
    rules(&[
        (
            r"(?i)⏳|\b(un|not|non|no)[- ]?cached\b|\[[a-z]{2,3} download\]",
            false,
        ),
        (r"⚡|(?i:\bcached\b)|\[[A-Z]{2,3}\+\]", true),
    ])
});

static LANGUAGE: Rules<&str> = LazyLock::new(|| {
    rules(&[
        (r"🇬🇧|🇺🇸|\bENG\b|(?i:\benglish\b)", "eng"),
        (r"🇳🇱|\b(NLD|DUT)\b|(?i:\bdutch\b)", "nld"),
        (r"🇫🇷|\b(FRA|FRE)\b|(?i:\bfrench\b)", "fra"),
        (r"🇩🇪|\b(DEU|GER)\b|(?i:\bgerman\b)", "deu"),
        (r"🇪🇸|🇲🇽|\b(SPA|ESP)\b|(?i:\bspanish\b)", "spa"),
        (r"🇮🇹|\bITA\b|(?i:\bitalian\b)", "ita"),
        (r"🇵🇹|🇧🇷|\bPOR\b|(?i:\bportuguese\b)", "por"),
        (r"🇷🇺|\bRUS\b|(?i:\brussian\b)", "rus"),
        (r"🇵🇱|\bPOL\b|(?i:\bpolish\b)", "pol"),
        (r"🇯🇵|\bJPN\b|(?i:\bjapanese\b)", "jpn"),
        (r"🇰🇷|\bKOR\b|(?i:\bkorean\b)", "kor"),
        (r"🇨🇳|🇹🇼|\b(ZHO|CHI)\b|(?i:\bchinese\b)", "zho"),
        (r"🇮🇳|\bHIN\b|(?i:\bhindi\b)", "hin"),
        (r"🇹🇷|\bTUR\b|(?i:\bturkish\b)", "tur"),
        (r"🇸🇪|\bSWE\b|(?i:\bswedish\b)", "swe"),
        (r"🇳🇴|\bNOR\b|(?i:\bnorwegian\b)", "nor"),
        (r"🇩🇰|\bDAN\b|(?i:\bdanish\b)", "dan"),
        (r"🇫🇮|\bFIN\b|(?i:\bfinnish\b)", "fin"),
        (r"🇺🇦|\bUKR\b|(?i:\bukrainian\b)", "ukr"),
        (r"\bARA\b|(?i:\barabic\b)", "ara"),
    ])
});

/// The last part catches speeds, such as "8 MB/s".
static SIZE: LazyLock<Regex> = LazyLock::new(|| {
    regex(r"(?i)(\d{1,3}(?:,\d{3})+(?:\.\d+)?|\d+(?:[.,]\d+)?) ?([kmgt])(i?)b\b(/s)?")
});
static SIZE_THOUSANDS: LazyLock<Regex> = LazyLock::new(|| regex(r",\d{3}"));
static SEEDERS: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)(?:👤|👥|\bseed(?:er)?s?:?) ?(\d+)"));
static YEAR: LazyLock<Regex> = LazyLock::new(|| regex(r"\b(19|20)\d\d\b"));
/// Where a release name's title ends and its technical part begins.
static TITLE_END: LazyLock<Regex> =
    LazyLock::new(|| regex(r"(?i)\b((19|20)\d\d|\d{3,4}[pi]|4k|s\d\de\d\d)\b"));

pub fn read_facts(stream: &RawStream) -> StreamFacts {
    // Most specific first: the file's own name describes exactly what will play.
    let texts: Vec<String> = [&stream.filename, &stream.name, &stream.description]
        .into_iter()
        .flatten()
        .map(|text| text.replace('_', " "))
        .collect();
    let text = |rules: &Rules<&'static str>| first(&texts, rules).map(str::to_owned);
    StreamFacts {
        resolution: first(&texts, &RESOLUTION),
        size_bytes: stream
            .video_size
            .or_else(|| texts.iter().find_map(|text| read_size(text))),
        seeders: texts
            .iter()
            .find_map(|text| SEEDERS.captures(text)?[1].parse().ok()),
        cached: first(&texts, &CACHED),
        hdr: text(&HDR),
        video_codec: text(&VIDEO_CODEC),
        audio: text(&AUDIO),
        languages: read_languages(&texts),
        release_type: read_release(&texts),
    }
}

fn first<T: Copy>(texts: &[String], rules: &Rules<T>) -> Option<T> {
    texts.iter().find_map(|text| {
        rules
            .iter()
            .find(|(pattern, _)| pattern.is_match(text))
            .map(|(_, value)| *value)
    })
}

fn read_release(texts: &[String]) -> Option<ReleaseType> {
    let after_title: Vec<String> = texts
        .iter()
        .map(|text| {
            YEAR.find(text)
                .map_or(text.as_str(), |year| &text[year.end()..])
        })
        .map(str::to_owned)
        .collect();
    first(&after_title, &SHORT_RELEASE).or_else(|| first(texts, &RELEASE))
}

fn read_size(text: &str) -> Option<u64> {
    let found = SIZE
        .captures_iter(text)
        .find(|found| found.get(4).is_none())?;
    let unit = found[2].to_ascii_lowercase();
    let number = &found[1];
    // A comma can mark thousands or decimals. No video is over a thousand gigabytes.
    let decimal = !number.contains('.') && matches!(unit.as_str(), "g" | "t")
        || !SIZE_THOUSANDS.is_match(number);
    let amount: f64 = number
        .replace(',', if decimal { "." } else { "" })
        .parse()
        .ok()?;
    let step: f64 = if found[3].is_empty() { 1000.0 } else { 1024.0 };
    let power = match unit.as_str() {
        "k" => 1,
        "m" => 2,
        "g" => 3,
        _ => 4,
    };
    let bytes = (amount * step.powi(power)).round();
    // Sizes are far below the point where f64 loses whole numbers.
    (bytes > 0.0).then_some(bytes as u64)
}

fn only_languages(text: &str) -> bool {
    let rest = LANGUAGE.iter().fold(text.to_owned(), |text, (pattern, _)| {
        pattern.replace_all(&text, "").into_owned()
    });
    !rest.contains(char::is_alphanumeric)
}

fn read_languages(texts: &[String]) -> Vec<String> {
    let mut found: Vec<(usize, usize, &str)> = Vec::new();
    for (line_number, line) in texts.iter().flat_map(|text| text.lines()).enumerate() {
        // "The Italian Job 2003 German" is in German, so skip the title.
        // When only languages stand there, there is no title.
        let line = match TITLE_END.find(line) {
            Some(end) if !only_languages(&line[..end.start()]) => &line[end.end()..],
            _ => line,
        };
        for (pattern, language) in LANGUAGE.iter() {
            if let Some(place) = pattern.find(line) {
                found.push((line_number, place.start(), language));
            }
        }
    }
    found.sort_unstable();
    let mut languages: Vec<String> = Vec::new();
    for (_, _, language) in found {
        if !languages.iter().any(|known| known == language) {
            languages.push(language.to_owned());
        }
    }
    languages
}

#[cfg(test)]
mod tests {
    use url::Url;

    use super::*;
    use crate::model::StreamSource;

    fn stream(name: &str) -> RawStream {
        RawStream {
            source: StreamSource::Direct {
                url: Url::parse("https://a.example/v").unwrap(),
                headers: vec![],
            },
            name: Some(name.to_owned()),
            description: None,
            filename: None,
            video_size: None,
            video_hash: None,
            binge_group: None,
            subtitles: vec![],
        }
    }

    fn facts(name: &str) -> StreamFacts {
        read_facts(&stream(name))
    }

    #[test]
    fn reads_resolution() {
        for (text, want) in [
            ("4K HDR10 HEVC", Some(2160)),
            ("UHD Remux DV", Some(2160)),
            ("Film.2019.1080p.BluRay.x264.DTS", Some(1080)),
            ("Film_2019_1080p_x264", Some(1080)),
            ("1440p WEB-DL", Some(1440)),
            ("2K", Some(1440)),
            ("1920x1080", Some(1080)),
            ("Blade Runner 2049 720p", Some(720)),
            ("Cameron.Story.720p", Some(720)),
            ("SD 480p", Some(480)),
            ("1917 (2019)", None),
            ("1080 Snowboarding", None),
            ("", None),
        ] {
            assert_eq!(facts(text).resolution, want, "{text}");
        }
    }

    #[test]
    fn reads_video_and_audio() {
        let f = facts("4K HDR10 HEVC");
        assert_eq!(
            (f.hdr.as_deref(), f.video_codec.as_deref()),
            (Some("HDR10"), Some("HEVC"))
        );
        let f = facts("Film.2019.1080p.BluRay.x264.DTS");
        assert_eq!(
            (f.video_codec.as_deref(), f.audio.as_deref()),
            (Some("H.264"), Some("DTS"))
        );
        assert_eq!(f.hdr, None);
        assert_eq!(
            facts("UHD Remux DV HDR10").hdr.as_deref(),
            Some("Dolby Vision")
        );
        assert_eq!(facts("2160p HDR10+ h.265").hdr.as_deref(), Some("HDR10+"));
        assert_eq!(facts("x HDR AV1 DDP5.1").audio.as_deref(), Some("E-AC3"));
        assert_eq!(facts("TrueHD 7.1 Atmos").audio.as_deref(), Some("Atmos"));
        assert_eq!(facts("DTS-HD MA").audio.as_deref(), Some("DTS-HD"));
    }

    #[test]
    fn reads_size_and_seeders() {
        let f = facts("💾 1,4 GB 👤 52");
        assert_eq!((f.size_bytes, f.seeders), (Some(1_400_000_000), Some(52)));
        assert_eq!(facts("Size: 2.5 GiB").size_bytes, Some(2_684_354_560));
        assert_eq!(facts("700MB Seeders: 3").size_bytes, Some(700_000_000));
        assert_eq!(facts("700MB Seeders: 3").seeders, Some(3));
        let mut with_hint = stream("9 GB");
        with_hint.video_size = Some(5);
        assert_eq!(read_facts(&with_hint).size_bytes, Some(5));
    }

    #[test]
    fn reads_cached_labels() {
        for (text, want) in [
            ("[X+] 1080p", None),
            ("[XY+] 1080p", Some(true)),
            ("[XYZ+] 1080p", Some(true)),
            ("⚡ 1080p", Some(true)),
            ("Cached 1080p", Some(true)),
            ("Uncached 1080p", Some(false)),
            ("[XY download] 1080p", Some(false)),
            ("⏳ 1080p", Some(false)),
            ("1080p HDR10+", None),
        ] {
            assert_eq!(facts(text).cached, want, "{text}");
        }
    }

    #[test]
    fn reads_release_type() {
        for (text, want) in [
            ("Movie.2024.HDCAM", Some(ReleaseType::Cam)),
            ("Movie 2024 CAM 1080p", Some(ReleaseType::Cam)),
            ("Movie.2024.CAMRip", Some(ReleaseType::Cam)),
            ("Movie.2024.HDTS", Some(ReleaseType::Telesync)),
            ("Movie.2024.TS.x264", Some(ReleaseType::Telesync)),
            ("Movie.2024.HDTC", Some(ReleaseType::Telecine)),
            ("Movie.2024.DVDSCR", Some(ReleaseType::Screener)),
            ("1440p WEB-DL", Some(ReleaseType::WebDl)),
            ("WEBRip", Some(ReleaseType::WebRip)),
            ("Film.2019.1080p.BluRay.x264", Some(ReleaseType::BluRay)),
            ("UHD BluRay Remux DV", Some(ReleaseType::Remux)),
            ("Cameron.Story.720p", None),
            ("Camelot 720p", None),
            ("Cam 2018 1080p", None),
            ("recording.ts", None),
            ("1080p DTS", None),
        ] {
            assert_eq!(facts(text).release_type, want, "{text}");
        }
    }

    #[test]
    fn reads_unusual_sizes() {
        for (text, want) in [
            ("1,234.5 MB", Some(1_234_500_000)),
            ("1,234 MB", Some(1_234_000_000)),
            ("1,234 GB", Some(1_234_000_000)),
            ("1,5 GB", Some(1_500_000_000)),
            ("1080p 8.5 Mb/s", None),
            ("8.5 MB/s 2 GB", Some(2_000_000_000)),
        ] {
            assert_eq!(facts(text).size_bytes, want, "{text}");
        }
    }

    #[test]
    fn reads_small_resolutions() {
        assert_eq!(facts("540p").resolution, Some(540));
        assert_eq!(facts("Film 360p").resolution, Some(360));
    }

    #[test]
    fn reads_languages_before_the_resolution() {
        assert_eq!(facts("ENG 1080p").languages, ["eng"]);
        assert_eq!(facts("🇫🇷 / Dutch | 1080p").languages, ["fra", "nld"]);
        assert_eq!(facts("DAN IN LIFE 1080p").languages, [""; 0]);
    }

    #[test]
    fn reads_languages() {
        assert_eq!(facts("ENG / Dutch / 🇫🇷").languages, ["eng", "nld", "fra"]);
        assert_eq!(facts("🇬🇧 English").languages, ["eng"]);
        assert_eq!(facts("The Italian Job 2003 1080p").languages, [""; 0]);
        assert_eq!(
            facts("The Italian Job 2003 1080p German").languages,
            ["deu"]
        );
    }

    #[test]
    fn filename_wins_over_other_text() {
        let mut s = stream("4K");
        s.description = Some("720p".into());
        assert_eq!(read_facts(&s).resolution, Some(2160));
        s.filename = Some("film.1080p.mkv".into());
        assert_eq!(read_facts(&s).resolution, Some(1080));
    }

    #[test]
    fn empty_text_is_all_unknown() {
        assert_eq!(facts(""), StreamFacts::default());
    }

    #[test]
    fn stated_resolution_beats_marketing_words() {
        for text in [
            "Film.2019.1080p.UHD.BluRay.x265",
            "Film.1984.4K.Remastered.1080p.BluRay",
        ] {
            assert_eq!(facts(text).resolution, Some(1080), "{text}");
        }
    }

    #[test]
    fn negated_cached_is_not_cached() {
        for text in ["Not cached 1080p", "Un-cached 1080p", "non-cached"] {
            assert_eq!(facts(text).cached, Some(false), "{text}");
        }
    }

    #[test]
    fn reads_short_release_tags_after_the_title() {
        for (text, want) in [
            ("Movie.2024.HQCAM", Some(ReleaseType::Cam)),
            ("Movie.2024.cam.x264", Some(ReleaseType::Cam)),
            ("Movie 2024 1080p TS", Some(ReleaseType::Telesync)),
            ("TS 720p", Some(ReleaseType::Telesync)),
            ("Movie.2024.TC.x264", Some(ReleaseType::Telecine)),
            ("The TS Eliot Story 2020", None),
            ("Movie.2024.1080p.ts", None),
        ] {
            assert_eq!(facts(text).release_type, want, "{text}");
        }
    }
}
