//! The app's one SQLite file.

use std::{
    ops::{Deref, DerefMut},
    path::Path,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{Receiver, SyncSender, sync_channel},
    },
    thread,
    time::Duration,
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

/// Several changes in a row are written through together.
const SETTLE: Duration = Duration::from_millis(500);
/// How often moving them is tried while something is in the way.
const TRIES: usize = 20;

/// Copies share one connection.
///
/// A change is first written to a second file, without waiting until it is on the disk, because
/// that can take seconds, and everybody else would wait too. A thread of its own then moves the
/// changes into the database. A power cut can lose the last second, but damages nothing.
#[derive(Clone)]
pub struct Database(Arc<Shared>);

struct Shared {
    connection: Mutex<Connection>,
    changed: SyncSender<()>,
}

/// The connection, for as long as this exists.
pub(crate) struct Held<'a> {
    connection: MutexGuard<'a, Connection>,
    changes: u64,
    changed: &'a SyncSender<()>,
}

impl Deref for Held<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        &self.connection
    }
}

impl DerefMut for Held<'_> {
    fn deref_mut(&mut self) -> &mut Connection {
        &mut self.connection
    }
}

impl Drop for Held<'_> {
    fn drop(&mut self) {
        if self.connection.total_changes() != self.changes {
            // When one is waiting already, that one is enough.
            let _ = self.changed.try_send(());
        }
    }
}

/// Moves changes into the database until it is closed.
fn write_through(db: &Connection, changed: &Receiver<()>) {
    // Says whether everything was moved.
    let fold = |how: &str| {
        let sql = format!("PRAGMA wal_checkpoint({how})");
        db.query_row(&sql, [], |row| {
            Ok(row.get::<_, i64>(0)? == 0 && row.get::<_, i64>(1)? == row.get::<_, i64>(2)?)
        })
        .unwrap_or(false)
    };
    while changed.recv().is_ok() {
        // Not forever: on a full disk it cannot work, and the next change tries again.
        for _ in 0..TRIES {
            thread::sleep(SETTLE);
            let _ = changed.try_recv();
            // The first waits for the disk and holds nobody up. The second has nothing left to
            // move, and empties the file, in which deleted things could still be read.
            if fold("PASSIVE") && fold("TRUNCATE") {
                break;
            }
        }
    }
}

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
        // A transaction that reads before it writes is refused when changes were moved between.
        // So each takes its turn to write at its start, and waits for it when necessary.
        db.set_transaction_behavior(TransactionBehavior::Immediate);
        let (changed, changes) = sync_channel(1);
        // Not possible on some network drives. Then every change waits for the disk, as usual.
        let mode = db.query_row("PRAGMA journal_mode = WAL", [], |row| {
            row.get::<_, String>(0)
        });
        if mode.is_ok_and(|mode| mode == "wal") {
            let writer = Connection::open(path)?;
            // It tries again later instead of waiting.
            writer.busy_timeout(Duration::ZERO)?;
            thread::spawn(move || write_through(&writer, &changes));
            db.pragma_update(None, "synchronous", "NORMAL")?;
            db.pragma_update(None, "wal_autocheckpoint", 0)?;
            // Something can be left from the last time.
            let _ = changed.try_send(());
        }
        Ok(Database(Arc::new(Shared {
            connection: Mutex::new(db),
            changed,
        })))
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
        // The file with the latest changes still holds what was there.
        let _ = db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)");
        Ok(())
    }

    /// The local date, written `YYYY-MM-DD`.
    pub fn today(&self) -> Result<String, DatabaseError> {
        let db = self.lock();
        Ok(db.query_row("SELECT date('now', 'localtime')", [], |row| row.get(0))?)
    }

    pub(crate) fn lock(&self) -> Held<'_> {
        // A panic elsewhere cannot leave the connection half-changed: SQLite rolls back.
        let connection = self.0.connection.lock();
        let connection = connection.unwrap_or_else(PoisonError::into_inner);
        Held {
            changes: connection.total_changes(),
            connection,
            changed: &self.0.changed,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{
        thread,
        time::{Duration, Instant},
    };

    use tempfile::TempDir;

    use super::*;

    /// All that is on the disk, with the files that SQLite puts beside the database.
    fn on_disk(dir: &TempDir) -> Vec<u8> {
        let files = std::fs::read_dir(dir.path()).unwrap().flatten();
        files
            .flat_map(|file| std::fs::read(file.path()).unwrap_or_default())
            .collect()
    }

    fn holds(data: &[u8], text: &str) -> bool {
        data.windows(text.len()).any(|part| part == text.as_bytes())
    }

    /// Waiting for the disk took seconds on some PCs, and whoever wanted to read waited too.
    #[test]
    fn saving_does_not_wait_for_the_disk() {
        let dir = TempDir::new().unwrap();
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        let is = |name: &str| -> String {
            db.lock()
                .query_row(
                    &format!("SELECT CAST({name} AS TEXT) FROM pragma_{name}"),
                    [],
                    |r| r.get(0),
                )
                .unwrap()
        };
        // Its own file for changes, not written through, and never folded in by who saves.
        assert_eq!(is("journal_mode"), "wal");
        assert_eq!(is("synchronous"), "1");
        let folding: i64 = db
            .lock()
            .query_row("PRAGMA wal_autocheckpoint", [], |r| r.get(0))
            .unwrap();
        assert_eq!(folding, 0);
    }

    #[test]
    fn changes_reach_the_file_soon_by_themselves() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let db = Database::open(&path).unwrap();
        db.set_setting("note", "a word to find").unwrap();
        let began = Instant::now();
        let waits = || {
            std::fs::metadata(path.with_extension("db-wal"))
                .unwrap()
                .len()
                > 0
        };
        while waits() || !holds(&std::fs::read(&path).unwrap(), "a word to find") {
            assert!(began.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(20));
        }
        // Again, also while somebody holds the connection.
        db.set_setting("note", "another one").unwrap();
        let _held = db.lock();
        while waits() {
            assert!(began.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// Whoever had read something was refused at once when the changes were moved before it wrote.
    #[test]
    fn a_change_that_reads_first_is_never_refused() {
        let dir = TempDir::new().unwrap();
        let path = dir.path().join("app.db");
        let db = Database::open(&path).unwrap();
        db.set_setting("n", "0").unwrap();
        let other = Connection::open(&path).unwrap();
        other.busy_timeout(Duration::ZERO).unwrap();
        let fold = |how: &str| {
            let sql = format!("PRAGMA wal_checkpoint({how})");
            other.query_row(&sql, [], |_| Ok(())).unwrap();
        };
        fold("PASSIVE");
        let mut held = db.lock();
        let tx = held.transaction().unwrap();
        let count = |tx: &Connection| -> i64 {
            tx.query_row("SELECT count(*) FROM settings", [], |r| r.get(0))
                .unwrap()
        };
        assert!(count(&tx) > 0);
        fold("TRUNCATE");
        tx.execute("DELETE FROM settings", []).unwrap();
        tx.commit().unwrap();
        assert_eq!(count(&held), 0);
    }

    #[test]
    fn nothing_deleted_is_left_in_any_file() {
        let dir = TempDir::new().unwrap();
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        db.set_setting("note", "a private word").unwrap();
        assert!(holds(&on_disk(&dir), "a private word"));
        db.reset().unwrap();
        assert!(!holds(&on_disk(&dir), "a private word"));
    }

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
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        db.set_setting("a", "PRIVATE-TEXT").unwrap();
        assert!(holds(&on_disk(&dir), "PRIVATE-TEXT"));
        db.lock().execute("DELETE FROM settings", []).unwrap();
        let began = Instant::now();
        while holds(&on_disk(&dir), "PRIVATE-TEXT") {
            assert!(began.elapsed() < Duration::from_secs(10));
            thread::sleep(Duration::from_millis(20));
        }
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
