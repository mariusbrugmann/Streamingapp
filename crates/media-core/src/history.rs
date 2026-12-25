//! How long sources took to start, so later choices can prefer the quick ones.

use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::params;
use serde::Serialize;

use crate::database::{Database, DatabaseError};

const FRESH_SECONDS: i64 = 14 * 24 * 60 * 60;
const STARTS_USED: u32 = 5;
const STARTS_NEEDED: usize = 2;
const KEPT: u32 = 500;

/// Milliseconds since Play was pressed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StartTiming {
    pub chosen_ms: u32,
    pub load_sent_ms: u32,
    pub opened_ms: Option<u32>,
    /// `None` when the source never showed a picture.
    pub first_frame_ms: Option<u32>,
    pub attempts: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StartRecord {
    pub install_id: String,
    pub host: String,
    /// Seconds since 1970.
    pub recorded_at: i64,
    pub timing: StartTiming,
}

#[derive(Clone)]
pub struct StartHistory {
    db: Database,
}

impl StartHistory {
    pub fn new(db: Database) -> StartHistory {
        StartHistory { db }
    }

    /// Typical time from handing the link to the player until the first frame.
    pub fn expected_ms(&self, install_id: &str, host: &str) -> Option<u32> {
        self.expected_at(install_id, host, now())
    }

    /// Newest first.
    pub fn recent(&self, limit: u32) -> Result<Vec<StartRecord>, DatabaseError> {
        let db = self.db.lock();
        let mut query = db.prepare_cached(
            "SELECT install_id, host, recorded_at, chosen_ms, load_sent_ms, opened_ms, first_frame_ms, attempts
             FROM start_timings ORDER BY id DESC LIMIT ?",
        )?;
        let rows = query.query_map([limit], |row| {
            Ok(StartRecord {
                install_id: row.get(0)?,
                host: row.get(1)?,
                recorded_at: row.get(2)?,
                timing: StartTiming {
                    chosen_ms: row.get(3)?,
                    load_sent_ms: row.get(4)?,
                    opened_ms: row.get(5)?,
                    first_frame_ms: row.get(6)?,
                    attempts: row.get(7)?,
                },
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn clear(&self) -> Result<(), DatabaseError> {
        self.db.lock().execute("DELETE FROM start_timings", [])?;
        Ok(())
    }

    pub fn record(&self, record: &StartRecord) -> Result<(), DatabaseError> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        // Inserts nothing if the addon was removed while its source was playing.
        tx.execute(
            "INSERT INTO start_timings (install_id, host, recorded_at, chosen_ms, load_sent_ms,
                                        opened_ms, first_frame_ms, attempts)
             SELECT install_id, ?, ?, ?, ?, ?, ?, ? FROM addons WHERE install_id = ?",
            params![
                record.host,
                record.recorded_at,
                record.timing.chosen_ms,
                record.timing.load_sent_ms,
                record.timing.opened_ms,
                record.timing.first_frame_ms,
                record.timing.attempts,
                record.install_id,
            ],
        )?;
        tx.execute(
            "DELETE FROM start_timings WHERE id <= (SELECT max(id) FROM start_timings) - ?",
            [KEPT],
        )?;
        Ok(tx.commit()?)
    }

    fn expected_at(&self, install_id: &str, host: &str, now: i64) -> Option<u32> {
        let db = self.db.lock();
        let mut query = db
            .prepare_cached(
                "SELECT max(first_frame_ms - load_sent_ms, 0) FROM start_timings
                 WHERE install_id = ? AND host = ? AND first_frame_ms IS NOT NULL
                       AND recorded_at >= ?
                 ORDER BY id DESC LIMIT ?",
            )
            .ok()?;
        let rows = query.query_map(
            params![install_id, host, now - FRESH_SECONDS, STARTS_USED],
            |row| row.get(0),
        );
        let mut starts: Vec<u32> = rows.ok()?.collect::<Result<_, _>>().ok()?;
        starts.sort_unstable();
        // With an even number, the slower of the middle two: promising too much is worse.
        (starts.len() >= STARTS_NEEDED).then(|| starts[starts.len() / 2])
    }
}

/// Seconds since 1970.
pub fn now() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0, |time| i64::try_from(time.as_secs()).unwrap_or(i64::MAX))
}

#[cfg(test)]
mod tests {
    use rusqlite::params;
    use tempfile::TempDir;

    use super::*;

    const DAY: i64 = 24 * 60 * 60;
    const NOW: i64 = 1_800_000_000;

    fn history() -> (TempDir, StartHistory) {
        let dir = TempDir::new().unwrap();
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        for id in ["a", "b"] {
            db.lock()
                .execute(
                    "INSERT INTO addons VALUES (?, x'00', CAST(? AS BLOB), '{}')",
                    params![id, id],
                )
                .unwrap();
        }
        (dir, StartHistory::new(db))
    }

    fn record(install_id: &str, host: &str, took: Option<u32>) -> StartRecord {
        StartRecord {
            install_id: install_id.into(),
            host: host.into(),
            recorded_at: NOW,
            timing: StartTiming {
                chosen_ms: 1,
                load_sent_ms: 100,
                opened_ms: None,
                first_frame_ms: took.map(|ms| ms + 100),
                attempts: 1,
            },
        }
    }

    #[test]
    fn needs_two_starts() {
        let (_dir, h) = history();
        assert_eq!(h.expected_at("a", "x", NOW), None);
        h.record(&record("a", "x", Some(400))).unwrap();
        assert_eq!(h.expected_at("a", "x", NOW), None);
        h.record(&record("a", "x", Some(600))).unwrap();
        assert!(h.expected_at("a", "x", NOW).is_some());
    }

    #[test]
    fn median_ignores_failures_and_old() {
        let (_dir, h) = history();
        let old = StartRecord {
            recorded_at: NOW - 15 * DAY,
            ..record("a", "x", Some(9000))
        };
        h.record(&old).unwrap();
        for took in [Some(400), None, Some(5000), Some(600)] {
            h.record(&record("a", "x", took)).unwrap();
        }
        assert_eq!(h.expected_at("a", "x", NOW), Some(600));
    }

    #[test]
    fn uses_the_last_five_starts() {
        let (_dir, h) = history();
        for took in [9000, 9000, 9000, 100, 200, 300, 400, 500] {
            h.record(&record("a", "x", Some(took))).unwrap();
        }
        assert_eq!(h.expected_at("a", "x", NOW), Some(300));
    }

    #[test]
    fn other_host_or_addon_is_separate() {
        let (_dir, h) = history();
        for _ in 0..2 {
            h.record(&record("a", "x", Some(400))).unwrap();
        }
        assert_eq!(h.expected_at("a", "y", NOW), None);
        assert_eq!(h.expected_at("b", "x", NOW), None);
    }

    #[test]
    fn keeps_newest_500() {
        let (_dir, h) = history();
        for n in 0..510 {
            h.record(&record("a", "x", Some(n))).unwrap();
        }
        let kept = h.recent(1000).unwrap();
        assert_eq!(kept.len(), 500);
        assert_eq!(kept[0], record("a", "x", Some(509)));
        assert_eq!(h.recent(3).unwrap().len(), 3);
        h.clear().unwrap();
        assert!(h.recent(1000).unwrap().is_empty());
    }

    #[test]
    fn a_removed_addon_leaves_no_history() {
        let (_dir, h) = history();
        h.record(&record("a", "x", Some(1))).unwrap();
        h.db.lock()
            .execute("DELETE FROM addons WHERE install_id = 'a'", [])
            .unwrap();
        assert!(h.recent(10).unwrap().is_empty());
        h.record(&record("a", "x", Some(1))).unwrap();
        assert!(
            h.recent(10).unwrap().is_empty(),
            "it was removed while playing"
        );
    }
}
