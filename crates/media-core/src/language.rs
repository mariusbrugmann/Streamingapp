//! Languages come as "en", "eng", "pt-BR" or "English". They are compared by one code.

/// The code that is used everywhere, other codes for the same language, and its name.
const LANGUAGES: &[(&str, &str, &str)] = &[
    ("ara", "ar", "arabic"),
    ("ben", "bn", "bengali"),
    ("bos", "bs", "bosnian"),
    ("bul", "bg", "bulgarian"),
    ("cat", "ca", "catalan"),
    ("ces", "cs cze", "czech"),
    ("dan", "da", "danish"),
    ("deu", "de ger", "german"),
    ("ell", "el gre", "greek"),
    ("eng", "en", "english"),
    ("est", "et", "estonian"),
    ("eus", "eu baq", "basque"),
    ("fas", "fa per", "persian"),
    ("fil", "tl tgl", "filipino"),
    ("fin", "fi", "finnish"),
    ("fra", "fr fre", "french"),
    ("glg", "gl", "galician"),
    ("heb", "he iw", "hebrew"),
    ("hin", "hi", "hindi"),
    ("hrv", "hr scr", "croatian"),
    ("hun", "hu", "hungarian"),
    ("hye", "hy arm", "armenian"),
    ("ind", "id in", "indonesian"),
    ("isl", "is ice", "icelandic"),
    ("ita", "it", "italian"),
    ("jpn", "ja", "japanese"),
    ("kan", "kn", "kannada"),
    ("kat", "ka geo", "georgian"),
    ("kor", "ko", "korean"),
    ("lav", "lv", "latvian"),
    ("lit", "lt", "lithuanian"),
    ("mal", "ml", "malayalam"),
    ("mar", "mr", "marathi"),
    ("mkd", "mk mac", "macedonian"),
    ("msa", "ms may", "malay"),
    ("nld", "nl dut", "dutch"),
    ("nor", "no nb nn nob nno", "norwegian"),
    ("pol", "pl", "polish"),
    ("por", "pt pob", "portuguese"),
    ("ron", "ro rum", "romanian"),
    ("rus", "ru", "russian"),
    ("sin", "si", "sinhala"),
    ("slk", "sk slo", "slovak"),
    ("slv", "sl", "slovenian"),
    ("spa", "es spl", "spanish"),
    ("sqi", "sq alb", "albanian"),
    ("srp", "sr scc", "serbian"),
    ("swe", "sv", "swedish"),
    ("tam", "ta", "tamil"),
    ("tel", "te", "telugu"),
    ("tha", "th", "thai"),
    ("tur", "tr", "turkish"),
    ("ukr", "uk", "ukrainian"),
    ("urd", "ur", "urdu"),
    ("vie", "vi", "vietnamese"),
    ("zho", "zh chi zht zhe", "chinese"),
];

/// The three-letter code of ISO 639-2/T, or `None` when the text names no known language.
pub fn code(text: &str) -> Option<String> {
    let text = text.trim().to_lowercase();
    // A code stands alone, or before a region. Elsewhere "no" and "it" are only words.
    let first = text.split(['-', '_']).next().unwrap_or_default();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphabetic()).collect();
    let found = LANGUAGES.iter().find(|(code, others, name)| {
        first == *code || others.split(' ').any(|other| first == other) || words.contains(name)
    });
    found.map(|(code, ..)| (*code).to_owned())
}

/// Whether two texts mean the same language, also one that is not known here.
pub fn same(a: &str, b: &str) -> bool {
    match (code(a), code(b)) {
        (None, None) => a.eq_ignore_ascii_case(b),
        (a, b) => a == b,
    }
}

#[cfg(test)]
mod tests {
    use super::code;

    #[test]
    fn reads_every_form() {
        let known = [
            ("en", "eng"),
            ("eng", "eng"),
            ("ger", "deu"),
            ("pt-BR", "por"),
            ("pob", "por"),
            ("English", "eng"),
            ("English (SDH)", "eng"),
            ("fre", "fra"),
            ("NL", "nld"),
            ("zh_Hant", "zho"),
            ("nb", "nor"),
        ];
        for (text, expected) in known {
            assert_eq!(code(text).as_deref(), Some(expected), "{text}");
        }
    }

    #[test]
    fn other_text_is_no_language() {
        for text in [
            "",
            "Commentary",
            "und",
            "No commentary",
            "It is loud",
            "Track 2",
            "é",
        ] {
            assert_eq!(code(text), None, "{text}");
        }
    }
}
