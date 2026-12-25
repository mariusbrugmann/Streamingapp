//! The app's one SQLite file.

use std::{
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

/// Each entry moves the database up one version. Released entries never change.
const VERSIONS: [&str; 4] = [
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
            .prepare("SELECT name FROM sqlite_schema WHERE type = 'table'")?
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

    pub(crate) fn lock(&self) -> MutexGuard<'_, Connection> {
        // A panic elsewhere cannot leave the connection half-changed: SQLite rolls back.
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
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
