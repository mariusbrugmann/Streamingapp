//! The app's one SQLite file.

use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

/// Each entry moves the database up one version. Released entries never change.
const VERSIONS: [&str; 5] = [
    "
CREATE TABLE settings (name TEXT PRIMARY KEY, value BLOB NOT NULL) STRICT;
CREATE TABLE addons (
    install_id TEXT PRIMARY KEY,
    sealed_input BLOB NOT NULL,
    address_hash BLOB NOT NULL UNIQUE,
    manifest_json TEXT NOT NULL
) STRICT;
CREATE TABLE profiles (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    active INTEGER NOT NULL,
    pinned_meta TEXT REFERENCES addons(install_id) ON DELETE SET NULL
) STRICT;
CREATE TABLE profile_addons (
    profile_id INTEGER NOT NULL REFERENCES profiles(id) ON DELETE CASCADE,
    install_id TEXT NOT NULL REFERENCES addons(install_id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL,
    tier TEXT NOT NULL,
    sort INTEGER NOT NULL,
    timeout_ms INTEGER NOT NULL,
    allow_probe INTEGER NOT NULL,
    share_playback INTEGER NOT NULL,
    share_library INTEGER NOT NULL,
    PRIMARY KEY (profile_id, install_id)
) STRICT;
INSERT INTO profiles (name, active) VALUES ('Default', 1);",
    "
CREATE TABLE start_timings (
    id INTEGER PRIMARY KEY,
    install_id TEXT NOT NULL REFERENCES addons(install_id) ON DELETE CASCADE,
    host TEXT NOT NULL,
    recorded_at INTEGER NOT NULL,
    chosen_ms INTEGER NOT NULL,
    load_sent_ms INTEGER NOT NULL,
    opened_ms INTEGER,
    first_frame_ms INTEGER,
    attempts INTEGER NOT NULL
) STRICT;
CREATE INDEX start_timings_source ON start_timings (install_id, host, id);",
    "
CREATE TABLE titles (
    kind TEXT NOT NULL,
    meta_id TEXT NOT NULL,
    name TEXT NOT NULL,
    release_info TEXT,
    poster_shape TEXT NOT NULL,
    sealed_poster BLOB,
    videos_json TEXT NOT NULL,
    added_at INTEGER,
    hidden_at INTEGER,
    PRIMARY KEY (kind, meta_id)
) STRICT;
CREATE TABLE watch_state (
    kind TEXT NOT NULL,
    meta_id TEXT NOT NULL,
    video_id TEXT NOT NULL,
    position_ms INTEGER NOT NULL,
    duration_ms INTEGER,
    watched INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (kind, meta_id, video_id),
    FOREIGN KEY (kind, meta_id) REFERENCES titles (kind, meta_id) ON DELETE CASCADE
) STRICT;
ALTER TABLE profiles ADD COLUMN filters_json TEXT NOT NULL DEFAULT '{}';",
    "ALTER TABLE profiles ADD COLUMN missing_json TEXT NOT NULL DEFAULT '[]';",
    "
CREATE TABLE list_titles (
    id INTEGER PRIMARY KEY,
    install_id TEXT NOT NULL REFERENCES addons(install_id) ON DELETE CASCADE,
    list_kind TEXT NOT NULL,
    catalog_id TEXT NOT NULL,
    kind TEXT NOT NULL,
    meta_id TEXT NOT NULL,
    name TEXT NOT NULL,
    release_info TEXT,
    poster_shape TEXT NOT NULL,
    sealed_poster BLOB,
    details_json TEXT NOT NULL,
    seen_at INTEGER NOT NULL,
    UNIQUE (install_id, list_kind, catalog_id, kind, meta_id)
) STRICT;
CREATE INDEX list_titles_title ON list_titles (kind, meta_id);
CREATE INDEX list_titles_seen ON list_titles (seen_at);
CREATE TABLE list_reads (
    install_id TEXT NOT NULL REFERENCES addons(install_id) ON DELETE CASCADE,
    kind TEXT NOT NULL,
    catalog_id TEXT NOT NULL,
    read_at INTEGER NOT NULL,
    PRIMARY KEY (install_id, kind, catalog_id)
) STRICT;
CREATE VIRTUAL TABLE list_words USING fts5 (
    name, content = 'list_titles', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 2'
);
INSERT INTO list_words (list_words, rank) VALUES ('secure-delete', 1);
CREATE TRIGGER list_words_added AFTER INSERT ON list_titles BEGIN
    INSERT INTO list_words (rowid, name) VALUES (new.id, new.name);
END;
CREATE TRIGGER list_words_removed AFTER DELETE ON list_titles BEGIN
    INSERT INTO list_words (list_words, rowid, name) VALUES ('delete', old.id, old.name);
END;
CREATE TRIGGER list_words_changed AFTER UPDATE OF name ON list_titles
WHEN old.name <> new.name BEGIN
    INSERT INTO list_words (list_words, rowid, name) VALUES ('delete', old.id, old.name);
    INSERT INTO list_words (rowid, name) VALUES (new.id, new.name);
END;",
];

#[derive(Debug, thiserror::Error)]
pub enum DatabaseError {
    #[error("This app is older than its saved data. Install the latest version.")]
    Newer,
    #[error("The saved data could not be read or changed: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// Copies share one connection.
#[derive(Clone)]
pub struct Database(Arc<Mutex<Connection>>);

impl Database {
    pub fn open(path: &Path) -> Result<Database, DatabaseError> {
        let mut db = Connection::open(path)?;
        db.pragma_update(None, "foreign_keys", true)?;
        // Removed links and history must not stay readable in the file.
        db.pragma_update(None, "secure_delete", true)?;
        // In kB. A search can touch every title, and reading them from the file again takes longer.
        db.pragma_update(None, "cache_size", -24_000)?;
        // Immediate, so a second copy starting now waits instead of upgrading as well.
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: u32 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        let missing = VERSIONS
            .get(version as usize..)
            .ok_or(DatabaseError::Newer)?;
        for upgrade in missing {
            tx.execute_batch(upgrade)?;
        }
        if !missing.is_empty() {
            tx.pragma_update(None, "user_version", VERSIONS.len() as u32)?;
        }
        tx.commit()?;
        Ok(Database(Arc::new(Mutex::new(db))))
    }

    pub fn setting(&self, name: &str) -> Result<Option<String>, DatabaseError> {
        let db = self.lock();
        let value = db.query_row(
            "SELECT CAST(value AS TEXT) FROM settings WHERE name = ?",
            [name],
            |row| row.get(0),
        );
        Ok(value.optional()?)
    }

    pub fn set_setting(&self, name: &str, value: &str) -> Result<(), DatabaseError> {
        self.lock().execute(
            "INSERT INTO settings VALUES (?1, CAST(?2 AS BLOB))
             ON CONFLICT (name) DO UPDATE SET value = excluded.value",
            [name, value],
        )?;
        Ok(())
    }

    /// Deletes everything, as if the app had never been used. Only the key that recognises
    /// repeated links stays: it says nothing about anyone, and the app holds on to it.
    pub fn reset(&self) -> Result<(), DatabaseError> {
        let mut db = self.lock();
        let tx = db.transaction()?;
        tx.pragma_update(None, "defer_foreign_keys", true)?;
        let tables: Vec<String> = tx
            // The words belong to SQLite, and go with the titles they are from.
            .prepare(
                "SELECT name FROM sqlite_schema
                 WHERE type = 'table' AND name NOT GLOB 'list_words*'",
            )?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for table in tables {
            let kept = match table.as_str() {
                "settings" => " WHERE name <> 'hash_key'",
                _ => "",
            };
            tx.execute(&format!("DELETE FROM {table}{kept}"), [])?;
        }
        tx.execute(
            "INSERT INTO profiles (name, active) VALUES ('Default', 1)",
            [],
        )?;
        tx.commit()?;
        // Only makes the file smaller. What was deleted is already overwritten.
        let _ = db.execute_batch("VACUUM");
        Ok(())
    }

    /// The local date, written `YYYY-MM-DD`.
    pub fn today(&self) -> Result<String, DatabaseError> {
        let db = self.lock();
        Ok(db.query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))?)
    }

    #[track_caller]
    pub(crate) fn lock(&self) -> Held<'_> {
        let asked = std::time::Instant::now();
        // A panic elsewhere cannot leave the connection half-changed: SQLite rolls back.
        let guard = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        Held {
            guard,
            waited: asked.elapsed(),
            since: std::time::Instant::now(),
            by: std::panic::Location::caller(),
        }
    }
}

/// Temporary: says who held the database for long.
pub(crate) struct Held<'a> {
    guard: MutexGuard<'a, Connection>,
    waited: std::time::Duration,
    since: std::time::Instant,
    by: &'static std::panic::Location<'static>,
}

impl std::ops::Deref for Held<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.guard
    }
}

impl std::ops::DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.guard
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        use std::io::Write;
        let held = self.since.elapsed();
        if (held + self.waited).as_millis() > 100
            && let Some(path) = std::env::var_os("STREAMINGAPP_TRACE")
            && let Ok(mut file) = std::fs::OpenOptions::new().append(true).open(path)
        {
            let at = std::time::SystemTime::UNIX_EPOCH
                .elapsed()
                .unwrap_or_default();
            let _ = writeln!(
                file,
                "DATABASE at {} waited {} held {} by {}",
                at.as_millis(),
                self.waited.as_millis(),
                held.as_millis(),
                self.by
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use std::thread;

    use tempfile::TempDir;

    use super::*;

    #[test]
    fn upgrades_version_1_keeping_data() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(VERSIONS[0]).unwrap();
        old.execute_batch(
            "PRAGMA user_version = 1;
             INSERT INTO addons VALUES ('a', x'00', x'01', '{}');",
        )
        .unwrap();
        drop(old);
        let db = Database::open(&path).unwrap();
        let count = |table: &str| -> i64 {
            db.lock()
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!((count("addons"), count("start_timings")), (1, 0));
    }

    #[test]
    fn upgrades_version_2_keeping_data() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(&VERSIONS[..2].concat()).unwrap();
        old.execute_batch(
            "PRAGMA user_version = 2;
             INSERT INTO addons VALUES ('a', x'00', x'01', '{}');
             INSERT INTO start_timings VALUES (1, 'a', 'h', 1, 1, 1, NULL, NULL, 1);",
        )
        .unwrap();
        drop(old);
        let db = Database::open(&path).unwrap();
        let count = |table: &str| -> i64 {
            db.lock()
                .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
                .unwrap()
        };
        assert_eq!((count("addons"), count("start_timings")), (1, 1));
        assert_eq!((count("titles"), count("watch_state")), (0, 0));
        assert_eq!(count("profiles WHERE filters_json = '{}'"), 1);
    }

    #[test]
    fn upgrades_version_3_keeping_data() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(&VERSIONS[..3].concat()).unwrap();
        old.execute_batch(
            r#"PRAGMA user_version = 3;
             UPDATE profiles SET filters_json = '{"hdr":"never"}';
             INSERT INTO titles VALUES ('movie', 'm', 'M', NULL, 'poster', NULL, '[]', 1, NULL);
             INSERT INTO watch_state VALUES ('movie', 'm', 'm', 5000, 9000, 0, 1);"#,
        )
        .unwrap();
        drop(old);
        let db = Database::open(&path).unwrap();
        let text = |sql: &str| -> String {
            let db = db.lock();
            db.query_row(sql, [], |row| row.get(0)).unwrap()
        };
        assert_eq!(
            text("SELECT filters_json FROM profiles"),
            r#"{"hdr":"never"}"#
        );
        assert_eq!(text("SELECT missing_json FROM profiles"), "[]");
        assert_eq!(text("SELECT name FROM titles WHERE added_at = 1"), "M");
        assert_eq!(
            text("SELECT CAST(position_ms AS TEXT) FROM watch_state"),
            "5000"
        );
    }

    #[test]
    fn deleted_data_is_overwritten() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let db = Database::open(&path).unwrap();
        db.set_setting("a", "PRIVATE-TEXT").unwrap();
        let holds = || {
            let data = std::fs::read(&path).unwrap();
            data.windows(12).any(|part| part == b"PRIVATE-TEXT")
        };
        assert!(holds());
        db.lock().execute("DELETE FROM settings", []).unwrap();
        assert!(!holds());
    }

    #[test]
    fn a_version_4_database_keeps_everything() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let old = Connection::open(&path).unwrap();
        old.execute_batch(&VERSIONS[..4].concat()).unwrap();
        old.execute_batch(
            "PRAGMA user_version = 4;
             UPDATE profiles SET missing_json = '[1]';
             INSERT INTO addons VALUES ('a', x'00', x'01', '{}');
             INSERT INTO start_timings VALUES (1, 'a', 'h', 1, 1, 1, NULL, NULL, 1);
             INSERT INTO titles VALUES ('movie', 'm', 'M', NULL, 'poster', NULL, '[]', 1, NULL);
             INSERT INTO watch_state VALUES ('movie', 'm', 'm', 5000, 9000, 0, 1);
             INSERT INTO settings VALUES ('volume', CAST('40' AS BLOB));",
        )
        .unwrap();
        drop(old);
        let db = Database::open(&path).unwrap();
        assert_eq!(db.setting("volume").unwrap().as_deref(), Some("40"));
        let counts: (i64, i64, i64, i64, i64, String) = db
            .lock()
            .query_row(
                "SELECT (SELECT count(*) FROM addons), (SELECT count(*) FROM start_timings),
                     (SELECT count(*) FROM titles), (SELECT count(*) FROM watch_state),
                     (SELECT count(*) FROM list_titles), (SELECT missing_json FROM profiles)",
                [],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .unwrap();
        assert_eq!(counts, (1, 1, 1, 1, 0, "[1]".into()));
    }

    #[test]
    fn opening_a_new_file_twice_at_once() {
        for _ in 0..20 {
            let dir = TempDir::new().unwrap();
            let path = dir.path().join("app.db");
            thread::scope(|scope| {
                let open = || Database::open(&path).map(|_| ());
                let (a, b) = (scope.spawn(open), scope.spawn(open));
                a.join().unwrap().unwrap();
                b.join().unwrap().unwrap();
            });
        }
    }

    #[test]
    fn newer_database_is_refused() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let new = Connection::open(&path).unwrap();
        new.pragma_update(None, "user_version", 99).unwrap();
        assert!(matches!(Database::open(&path), Err(DatabaseError::Newer)));
    }

    #[test]
    fn settings_are_kept() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let db = Database::open(&path).unwrap();
        assert_eq!(db.setting("volume").unwrap(), None);
        db.set_setting("volume", "40").unwrap();
        db.set_setting("volume", "50").unwrap();
        let reopened = Database::open(&path).unwrap();
        assert_eq!(reopened.setting("volume").unwrap().as_deref(), Some("50"));
    }

    #[test]
    fn today_is_a_date() {
        let dir = TempDir::new().unwrap();
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        let today = db.today().unwrap();
        assert_eq!((today.len(), &today[4..5], &today[7..8]), (10, "-", "-"));
    }
}
