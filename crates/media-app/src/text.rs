//! Makes addon text safe to show. Addons are written by strangers.

use std::{sync::LazyLock, time::Duration};

use regex::Regex;
use url::Url;

/// Drops characters that could rearrange or hide text. Emoji and line breaks stay.
pub fn clean(text: &str, max_chars: usize) -> String {
    let text = text.replace("\r\n", "\n");
    let mut kept = text
        .trim()
        .chars()
        .filter(|c| *c == '\n' || !c.is_control())
        .filter(|c| {
            // Direction overrides and isolates, and a mark that shows as nothing.
            !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
        });
    let mut out: String = kept.by_ref().take(max_chars).collect();
    if kept.next().is_some() {
        out.push('…');
    }
    out
}

/// For text about a source. Some addons repeat private links in it.
pub fn clean_without_links(text: &str, max_chars: usize) -> String {
    static LINK: LazyLock<Regex> = LazyLock::new(|| pattern(r"\S*(?:://|magnet:\?)\S*"));
    clean(&LINK.replace_all(text, "[link]"), max_chars)
}

/// Whether text that must go back to the addon unchanged can also be shown.
pub fn is_clean(text: &str) -> bool {
    clean(text, 100) == text
}

/// Web addresses only: others could read local files or run code.
pub fn image(address: &str) -> Option<String> {
    let url = Url::parse(address.trim()).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.into())
}

/// Addons write running times by hand, in many ways.
pub fn runtime(text: &str) -> Option<Duration> {
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| pattern(r"^(\d+):(\d\d)(?::(\d\d))?$"));
    static HOURS: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)(\d+) ?h"));
    static MINUTES: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?i)(\d+) ?m"));
    let text = text.trim();
    let read = |digits: &str| digits.parse::<u64>().ok();
    let part = |pattern: &Regex| pattern.captures(text).and_then(|found| read(&found[1]));
    let seconds = if let Some(found) = CLOCK.captures(text) {
        let seconds = found.get(3).map_or(Some(0), |s| read(s.as_str()))?;
        read(&found[1])?
            .checked_mul(3600)?
            .checked_add(read(&found[2])? * 60 + seconds)?
    } else {
        let (hours, minutes) = match (part(&HOURS), part(&MINUTES)) {
            (None, None) => (0, read(text)?),
            (hours, minutes) => (hours.unwrap_or(0), minutes.unwrap_or(0)),
        };
        hours
            .checked_mul(3600)?
            .checked_add(minutes.checked_mul(60)?)?
    };
    // Anything beyond a day is a mistake.
    (1..=86_400)
        .contains(&seconds)
        .then(|| Duration::from_secs(seconds))
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("built-in patterns are valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_removes_direction_overrides() {
        assert_eq!(clean("a\u{202e}b\u{1b}c", 9), "abc");
        assert_eq!(clean("👨‍👩‍👧", 9), "👨‍👩‍👧");
        assert_eq!(clean(" a\r\nb\u{2066}\0 ", 9), "a\nb");
        assert_eq!(clean("<b>x</b>", 99), "<b>x</b>", "shown as it is, as text");
    }

    #[test]
    fn links_are_replaced() {
        let text = "Film 1080p\nhttps://a.example/KEY?x=1 (magnet:?xt=KEY) 5:1";
        assert_eq!(
            clean_without_links(text, 99),
            "Film 1080p\n[link] [link] 5:1"
        );
    }

    #[test]
    fn long_text_is_cut() {
        assert_eq!(clean("äbcd", 4), "äbcd");
        assert_eq!(clean("äbcde", 4), "äbcd…");
    }

    #[test]
    fn images_come_from_the_web() {
        assert_eq!(
            image("https://a.example/p.jpg").unwrap(),
            "https://a.example/p.jpg"
        );
        assert!(image("http://a.example/p.jpg").is_some());
        for bad in [
            "javascript:alert(1)",
            "file:///etc/passwd",
            "data:image/svg+xml,x",
            "/p.jpg",
            "",
        ] {
            assert_eq!(image(bad), None, "{bad}");
        }
    }

    #[test]
    fn runtime_forms() {
        for (text, minutes) in [
            ("148 min", 148),
            ("148min", 148),
            ("2h 28min", 148),
            ("2 h 28 m", 148),
            ("2h", 120),
            ("2:28:00", 148),
            ("2:28", 148),
            ("148", 148),
            ("~24 min per episode", 24),
        ] {
            assert_eq!(
                runtime(text),
                Some(Duration::from_secs(minutes * 60)),
                "{text}"
            );
        }
        for bad in [
            "",
            "0",
            "N/A",
            "99999999999999999999 min",
            "18446744073709551615h",
            "9999",
        ] {
            assert_eq!(runtime(bad), None, "{bad}");
        }
    }
}
