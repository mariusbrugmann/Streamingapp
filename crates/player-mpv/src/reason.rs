//! Finds out why a file failed.
//!
//! mpv's own error only says "loading failed"; the cause appears in its log. Those lines
//! contain private addresses, so they are classified here and never passed on.

use media_core::player::FailReason;

pub(crate) fn from_log(line: &str) -> Option<FailReason> {
    // FFmpeg on Windows may give only the system's error number.
    const TEXTS: [(&str, FailReason); 6] = [
        ("Connection refused", FailReason::Refused),
        ("Error number -10061", FailReason::Refused),
        ("Failed to resolve hostname", FailReason::HostNotFound),
        ("timed out", FailReason::TimedOut),
        ("Error number -10060", FailReason::TimedOut),
        ("Error number -138", FailReason::TimedOut),
    ];
    if let Some((_, rest)) = line.split_once("HTTP error ") {
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        return digits.parse().ok().map(FailReason::HttpStatus);
    }
    TEXTS
        .iter()
        .find(|(text, _)| line.contains(text))
        .map(|(_, reason)| *reason)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_log_lines() {
        for (line, want) in [
            (
                "http: HTTP error 403 Forbidden\n",
                Some(FailReason::HttpStatus(403)),
            ),
            (
                "https: HTTP error 503 Service Unavailable",
                Some(FailReason::HttpStatus(503)),
            ),
            (
                "tcp: Connection to tcp://127.0.0.1:1 failed: Connection refused",
                Some(FailReason::Refused),
            ),
            (
                "tcp: Failed to resolve hostname a.invalid: Name or service not known",
                Some(FailReason::HostNotFound),
            ),
            (
                "tcp: Connection to tcp://a:1 failed: Connection timed out",
                Some(FailReason::TimedOut),
            ),
            ("Failed to open http://a.example/x.", None),
            ("", None),
        ] {
            assert_eq!(from_log(line), want, "{line}");
        }
    }
}
