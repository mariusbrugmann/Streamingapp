//! What happened lately, for a report about a problem. It never leaves memory by itself.
//!
//! Lines are made only from phases, reasons, hosts, addon names and durations. Nothing that
//! an addon or the user wrote may get in otherwise.

use std::{collections::VecDeque, sync::Mutex, time::Instant};

use media_core::{
    playback::{PlaybackPhase, PlaybackSnapshot, StreamFailure},
    router::{AddonStatus, Phase, SessionSnapshot},
};

use crate::{lock, text::clean_without_links};

const MOST_LINES: usize = 1000;

pub struct Journal {
    started: Instant,
    lines: Mutex<VecDeque<String>>,
    seen: Mutex<Seen>,
}

/// What was noted about playback.
#[derive(Default)]
struct Seen {
    playing: Option<(Option<String>, Option<String>, PlaybackPhase)>,
    failures: Vec<StreamFailure>,
    first_frame: bool,
}

/// An addon and a host, which is all that may be said about a source.
pub fn describe_source(addon_name: &str, host: Option<&str>) -> String {
    let addon = clean_without_links(addon_name, 80);
    format!("{addon}, {}", host.unwrap_or("no site"))
}

impl Journal {
    pub fn new() -> Journal {
        Journal {
            started: Instant::now(),
            lines: Mutex::default(),
            seen: Mutex::default(),
        }
    }

    pub fn note(&self, line: String) {
        let mut lines = lock(&self.lines);
        if lines.len() == MOST_LINES {
            lines.pop_front();
        }
        lines.push_back(format!("{:9.1} s  {line}", self.seconds()));
    }

    /// Oldest first.
    pub fn text(&self) -> String {
        let mut text = format!("Written {:.1} s after the start.\n\n", self.seconds());
        for line in &*lock(&self.lines) {
            text.push_str(line);
            text.push('\n');
        }
        text
    }

    pub fn clear(&self) {
        lock(&self.lines).clear();
    }

    fn seconds(&self) -> f64 {
        self.started.elapsed().as_secs_f64()
    }

    /// Must be called for every change of playback. `source` describes one of its sources.
    pub fn follow(&self, now: &PlaybackSnapshot, source: impl Fn(&str) -> Option<String>) {
        let mut seen = lock(&self.seen);
        let of = |stream_id: &str| source(stream_id).unwrap_or_else(|| "a source".to_owned());
        for failure in &now.failures {
            if !seen.failures.contains(failure) {
                // The message is always one of the fixed sentences of `FailReason`.
                let from = of(&failure.stream_id);
                self.note(format!("Failed ({from}): {}", failure.message));
            }
        }
        seen.failures.clone_from(&now.failures);
        let playing = (now.session_id.clone(), now.stream_id.clone(), now.phase);
        if seen.playing.as_ref() != Some(&playing) {
            let what = now.stream_id.as_deref().map(of);
            let what = what.map_or_else(String::new, |what| format!(" ({what})"));
            let try_number = now.attempt;
            self.note(format!("Player: {:?}{what}, try {try_number}", now.phase));
            seen.playing = Some(playing);
        }
        let took = now.timing.as_ref().and_then(|t| t.first_frame_ms);
        if let Some(ms) = took.filter(|_| !seen.first_frame) {
            self.note(format!("First picture {ms} ms after Play"));
        }
        seen.first_frame = took.is_some();
    }

    /// Notes how every addon answered, once all have.
    pub fn answers(&self, session: &SessionSnapshot) {
        if session.phase != Phase::Complete {
            return;
        }
        for addon in &session.addons {
            if addon.status == AddonStatus::Unsupported {
                continue;
            }
            let name = clean_without_links(&addon.name, 80);
            let took = addon.elapsed_ms.map_or(0, |ms| ms);
            let (status, count) = (addon.status, addon.count);
            self.note(format!(
                "Addon {name}: {status:?}, {count} sources in {took} ms"
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_keeps_the_newest_lines() {
        let journal = Journal::new();
        for n in 1..=1500 {
            journal.note(format!("line {n}."));
        }
        let text = journal.text();
        let lines: Vec<_> = text.lines().filter(|l| l.contains("line ")).collect();
        assert_eq!(lines.len(), 1000);
        assert!(lines[0].ends_with("line 501.") && lines[999].ends_with("line 1500."));
        journal.clear();
        assert!(!journal.text().contains("line "));
    }

    #[test]
    fn a_source_is_described_without_links() {
        let told = describe_source("My https://a.example/SECRET addon", Some("cdn.example"));
        assert_eq!(told, "My [link] addon, cdn.example");
    }
}
