//! Startup timings as text that is safe to share: addresses are reduced to their host.

use std::fmt::Write;

#[derive(Debug, Clone, Default)]
pub struct StartTiming {
    pub host: String,
    pub opened_ms: Option<u64>,
    pub first_frame_ms: Option<u64>,
    pub error: Option<String>,
}

pub struct SystemInfo {
    pub app: String,
    pub mpv: String,
    pub windows: String,
    pub decoder: Option<String>,
    pub scale: f64,
    pub monitors: usize,
}

/// The host alone: no sign-in details, port, path or query, any of which may be private.
pub fn host_only(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or("");
    let host = authority.rsplit('@').next().unwrap_or("");
    match host.find(']') {
        Some(end) => host[..=end].to_owned(),
        None => host.split(':').next().unwrap_or("").to_owned(),
    }
}

fn redact(text: &str) -> String {
    text.split(' ')
        .map(|word| {
            if word.contains("://") {
                host_only(word)
            } else {
                word.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn format_report(info: &SystemInfo, starts: &[StartTiming]) -> String {
    let ms = |value: Option<u64>| value.map_or("-".to_owned(), |ms| format!("{ms} ms"));
    let mut out = String::new();
    // Writing to a String cannot fail.
    let _ = writeln!(out, "Video proof {}", info.app);
    let _ = writeln!(out, "Windows: {}", info.windows);
    let _ = writeln!(out, "mpv: {}", info.mpv);
    let decoder = info.decoder.as_deref().unwrap_or("software");
    let _ = writeln!(out, "Decoder: {decoder}");
    let _ = writeln!(out, "Scale: {}  Monitors: {}", info.scale, info.monitors);
    if starts.is_empty() {
        out.push_str("No starts recorded\n");
        return out;
    }
    for (n, start) in starts.iter().enumerate() {
        let _ = write!(
            out,
            "{}. {}  opened {}  first frame {}",
            n + 1,
            start.host,
            ms(start.opened_ms),
            ms(start.first_frame_ms)
        );
        if let Some(error) = &start.error {
            let _ = write!(out, "  error: {}", redact(error));
        }
        out.push('\n');
    }
    let mut frames: Vec<u64> = starts.iter().filter_map(|s| s.first_frame_ms).collect();
    frames.sort_unstable();
    let median = frames.get(frames.len() / 2).copied();
    let _ = writeln!(out, "Median first frame: {}", ms(median));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info() -> SystemInfo {
        SystemInfo {
            app: "0.1.0".into(),
            mpv: "mpv 0.41".into(),
            windows: "10.0.26100".into(),
            decoder: Some("d3d11va".into()),
            scale: 1.5,
            monitors: 2,
        }
    }

    fn start(first_frame_ms: u64) -> StartTiming {
        StartTiming {
            host: "cdn.example.com".into(),
            opened_ms: Some(first_frame_ms / 2),
            first_frame_ms: Some(first_frame_ms),
            error: None,
        }
    }

    #[test]
    fn host_hides_private_parts() {
        assert_eq!(
            host_only("https://u:p@cdn.example.com:8443/a/b.mkv?token=SECRET"),
            "cdn.example.com"
        );
        assert_eq!(
            host_only("https://cdn.example.com?t=SECRET"),
            "cdn.example.com"
        );
        assert_eq!(host_only("http://[::1]:80/SECRET"), "[::1]");
    }

    #[test]
    fn report_has_median_and_no_secret() {
        let failed = StartTiming {
            host: "bad.example".into(),
            opened_ms: None,
            first_frame_ms: None,
            error: Some("failed: https://bad.example/x?token=SECRET (404)".into()),
        };
        let text = format_report(&info(), &[start(900), start(400), failed, start(700)]);
        assert!(text.contains("Median first frame: 700 ms"), "{text}");
        assert!(text.contains("failed: bad.example (404)"), "{text}");
        assert!(!text.contains("SECRET"), "{text}");
    }

    #[test]
    fn report_works_with_no_starts() {
        assert!(format_report(&info(), &[]).contains("No starts recorded"));
    }
}
