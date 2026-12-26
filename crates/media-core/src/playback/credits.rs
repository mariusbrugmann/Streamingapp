//! When an episode is over in all but name.

use std::sync::LazyLock;

use regex::Regex;

use crate::{player::Chapter, watching::WATCHED_SHARE};

/// For a file that does not say where its credits are.
const USUAL_LENGTH: f64 = 40.0;

/// Where to offer the next episode, in seconds. Never before this one counts as watched.
pub fn credits_at(duration: f64, chapters: &[Chapter]) -> f64 {
    let named = named(duration, chapters);
    named
        .unwrap_or(duration - USUAL_LENGTH)
        .max(duration * WATCHED_SHARE)
}

/// The start of the chapter that is called credits. Story after them must not be skipped, so
/// they only count when nothing but a preview follows.
fn named(duration: f64, chapters: &[Chapter]) -> Option<f64> {
    let last = chapters.iter().rposition(|c| !is_preview(&c.title))?;
    let credits = &chapters[last];
    (is_credits(&credits.title) && credits.seconds < duration).then_some(credits.seconds)
}

fn is_credits(title: &str) -> bool {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)\b(credits?|closing|outro|ending|ed ?\d?|end titles?|abspann|g[eé]n[eé]rique|cr[eé]ditos|titoli di coda|aftiteling|napisy|титры)\b|エンディング|クレジット|片尾",
        )
    });
    WORDS.is_match(title)
}

fn is_preview(title: &str) -> bool {
    static WORDS: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?i)\b(previews?|next (episode|time|week)|vorschau|avance)\b|予告|预告")
    });
    WORDS.is_match(title)
}

fn pattern(text: &str) -> Regex {
    Regex::new(text).expect("the pattern is valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(duration: f64, chapters: &[(&str, f64)]) -> f64 {
        let chapters: Vec<_> = chapters
            .iter()
            .map(|(title, seconds)| Chapter {
                title: (*title).to_owned(),
                seconds: *seconds,
            })
            .collect();
        credits_at(duration, &chapters)
    }

    #[test]
    fn the_file_says_where() {
        assert_eq!(
            at(3000.0, &[("Story", 0.0), ("End Credits", 2850.0)]),
            2850.0
        );
        let words = [
            "credits",
            "Ending",
            "ED",
            "ED1",
            "Outro",
            "Abspann",
            "Générique de fin",
            "Créditos",
            "エンディング",
            "Титры",
        ];
        for word in words {
            assert_eq!(at(3000.0, &[("A", 0.0), (word, 2800.0)]), 2800.0, "{word}");
        }
    }

    #[test]
    fn otherwise_shortly_before_the_end() {
        assert_eq!(at(3000.0, &[]), 2960.0);
        for other in ["Chapter 9", "", "Edward", "The pending case", "Opening"] {
            assert_eq!(
                at(3000.0, &[("A", 0.0), (other, 2800.0)]),
                2960.0,
                "{other}"
            );
        }
        // It lies behind the end, so it is of no use.
        assert_eq!(at(3000.0, &[("Credits", 3000.0)]), 2960.0);
    }

    #[test]
    fn story_after_the_credits_is_not_skipped() {
        let story = [("Ending", 2800.0), ("Epilogue", 2900.0)];
        assert_eq!(at(3000.0, &story), 2960.0);
        let preview = [("Ending", 2800.0), ("Preview", 2970.0)];
        assert_eq!(at(3000.0, &preview), 2800.0);
        assert_eq!(
            at(3000.0, &[("Ending", 2800.0), ("Next Episode", 2970.0)]),
            2800.0
        );
    }

    #[test]
    fn never_before_it_counts_as_watched() {
        assert_eq!(at(3000.0, &[("Credits", 1500.0)]), 2700.0);
        assert_eq!(at(100.0, &[]), 90.0);
    }
}
