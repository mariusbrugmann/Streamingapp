//! Saved titles: what the user added, what was watched, and how far.

use std::sync::Arc;

use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{
    database::{Database, DatabaseError},
    model::{PosterShape, Video, read_video},
    registry::SecretBox,
};

/// Enough about a title to show it without its addon.
#[derive(Debug, Clone, PartialEq)]
pub struct TitleInfo {
    pub kind: String,
    pub id: String,
    pub name: String,
    pub release_info: Option<String>,
    pub poster: Option<String>,
    pub poster_shape: PosterShape,
    /// Only the ID, title, season, episode and date of each are kept.
    pub videos: Vec<Video>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WatchState {
    pub video_id: String,
    /// Zero when there is nothing to resume.
    pub position_ms: u64,
    pub duration_ms: Option<u64>,
    pub watched: bool,
    /// Milliseconds since 1970, like every time here.
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SavedTitle {
    pub info: TitleInfo,
    /// Set while the title is in the library.
    pub added_at: Option<i64>,
    /// When it was removed from what to continue.
    pub hidden_at: Option<i64>,
    pub watch: Vec<WatchState>,
}

/// Copies share one database.
#[derive(Clone)]
pub struct Library {
    db: Database,
    secrets: Arc<dyn SecretBox>,
}

impl Library {
    pub fn new(db: Database, secrets: Arc<dyn SecretBox>) -> Library {
        Library { db, secrets }
    }

    /// Must come before anything else is saved about a title. What is missing now but was
    /// known before stays.
    pub fn remember(&self, title: &TitleInfo) -> Result<(), DatabaseError> {
        // Its address can hold a private key. Without a poster the title is still useful.
        let poster = title.poster.as_ref();
        let poster = poster.and_then(|address| self.secrets.seal(address.as_bytes()).ok());
        self.db.lock().execute(
            "INSERT INTO titles (kind, meta_id, name, release_info, poster_shape,
                                 sealed_poster, videos_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
             ON CONFLICT (kind, meta_id) DO UPDATE SET
                 name = excluded.name,
                 release_info = coalesce(excluded.release_info, release_info),
                 poster_shape = iif(excluded.sealed_poster IS NULL,
                                    poster_shape, excluded.poster_shape),
                 sealed_poster = coalesce(excluded.sealed_poster, sealed_poster),
                 videos_json = iif(excluded.videos_json = '[]',
                                   videos_json, excluded.videos_json)",
            params![
                title.kind,
                title.id,
                title.name,
                title.release_info,
                shape_name(title.poster_shape),
                poster,
                videos_json(&title.videos),
            ],
        )?;
        Ok(())
    }

    pub fn set_added(
        &self,
        kind: &str,
        id: &str,
        added: bool,
        now: i64,
    ) -> Result<(), DatabaseError> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        tx.execute(
            "UPDATE titles SET added_at = iif(?3, coalesce(added_at, ?4), NULL)
             WHERE kind = ?1 AND meta_id = ?2",
            params![kind, id, added, now],
        )?;
        forget_if_unused(&tx, kind, id)?;
        Ok(tx.commit()?)
    }

    /// Takes the title out of what to continue until it is watched again.
    pub fn hide(&self, kind: &str, id: &str, now: i64) -> Result<(), DatabaseError> {
        self.db.lock().execute(
            "UPDATE titles SET hidden_at = ?3 WHERE kind = ?1 AND meta_id = ?2",
            params![kind, id, now],
        )?;
        Ok(())
    }

    /// Saves how far a video was watched. A video once watched stays marked.
    pub fn record(&self, kind: &str, id: &str, state: &WatchState) -> Result<(), DatabaseError> {
        save(&self.db.lock(), kind, id, state)
    }

    pub fn set_watched(
        &self,
        kind: &str,
        id: &str,
        videos: &[String],
        watched: bool,
        now: i64,
    ) -> Result<(), DatabaseError> {
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        for video_id in videos {
            if watched {
                let state = WatchState {
                    video_id: video_id.clone(),
                    position_ms: 0,
                    duration_ms: None,
                    watched: true,
                    updated_at: now,
                };
                save(&tx, kind, id, &state)?;
            } else {
                tx.execute(
                    "DELETE FROM watch_state WHERE kind = ? AND meta_id = ? AND video_id = ?",
                    params![kind, id, video_id],
                )?;
            }
        }
        forget_if_unused(&tx, kind, id)?;
        Ok(tx.commit()?)
    }

    /// Forgets what was watched, and titles that are not in the library.
    pub fn clear_history(&self) -> Result<(), DatabaseError> {
        self.db.lock().execute_batch(
            "BEGIN;
             DELETE FROM watch_state;
             DELETE FROM titles WHERE added_at IS NULL;
             UPDATE titles SET hidden_at = NULL;
             COMMIT;",
        )?;
        Ok(())
    }

    pub fn title(&self, kind: &str, id: &str) -> Result<Option<SavedTitle>, DatabaseError> {
        let db = self.db.lock();
        let title = db.query_row(
            "SELECT * FROM titles WHERE kind = ? AND meta_id = ?",
            [kind, id],
            |row| self.read(row),
        );
        let Some(mut title) = title.optional()? else {
            return Ok(None);
        };
        title.watch = read_watch(&db, kind, id)?;
        Ok(Some(title))
    }

    pub fn titles(&self) -> Result<Vec<SavedTitle>, DatabaseError> {
        let db = self.db.lock();
        let mut query = db.prepare_cached("SELECT * FROM titles ORDER BY kind, meta_id")?;
        let titles = query.query_map([], |row| self.read(row))?;
        let mut titles = titles.collect::<Result<Vec<_>, _>>()?;
        for title in &mut titles {
            title.watch = read_watch(&db, &title.info.kind, &title.info.id)?;
        }
        Ok(titles)
    }

    fn read(&self, row: &Row) -> rusqlite::Result<SavedTitle> {
        let sealed: Option<Vec<u8>> = row.get("sealed_poster")?;
        let poster = sealed.and_then(|bytes| self.secrets.open(&bytes).ok());
        Ok(SavedTitle {
            info: TitleInfo {
                kind: row.get("kind")?,
                id: row.get("meta_id")?,
                name: row.get("name")?,
                release_info: row.get("release_info")?,
                poster: poster.and_then(|bytes| String::from_utf8(bytes).ok()),
                poster_shape: shape(&row.get::<_, String>("poster_shape")?),
                videos: read_videos(&row.get::<_, String>("videos_json")?),
            },
            added_at: row.get("added_at")?,
            hidden_at: row.get("hidden_at")?,
            watch: Vec::new(),
        })
    }
}

fn save(db: &Connection, kind: &str, id: &str, state: &WatchState) -> Result<(), DatabaseError> {
    // SQLite has no larger numbers; no video is that long.
    let number = |n: u64| i64::try_from(n).unwrap_or(i64::MAX);
    db.prepare_cached(
        "INSERT INTO watch_state VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (kind, meta_id, video_id) DO UPDATE SET
             position_ms = excluded.position_ms,
             duration_ms = coalesce(excluded.duration_ms, duration_ms),
             watched = max(excluded.watched, watched),
             updated_at = excluded.updated_at",
    )?
    .execute(params![
        kind,
        id,
        state.video_id,
        number(state.position_ms),
        state.duration_ms.map(number),
        state.watched,
        state.updated_at,
    ])?;
    Ok(())
}

fn forget_if_unused(db: &Connection, kind: &str, id: &str) -> Result<(), DatabaseError> {
    db.execute(
        "DELETE FROM titles WHERE kind = ?1 AND meta_id = ?2 AND added_at IS NULL
             AND NOT EXISTS (SELECT 1 FROM watch_state WHERE kind = ?1 AND meta_id = ?2)",
        [kind, id],
    )?;
    Ok(())
}

fn read_watch(db: &Connection, kind: &str, id: &str) -> Result<Vec<WatchState>, DatabaseError> {
    let mut query = db.prepare_cached(
        "SELECT video_id, position_ms, duration_ms, watched, updated_at FROM watch_state
         WHERE kind = ? AND meta_id = ? ORDER BY video_id",
    )?;
    let number = |n: i64| u64::try_from(n).unwrap_or(0);
    let states = query.query_map([kind, id], |row| {
        Ok(WatchState {
            video_id: row.get(0)?,
            position_ms: number(row.get(1)?),
            duration_ms: row.get::<_, Option<i64>>(2)?.map(number),
            watched: row.get(3)?,
            updated_at: row.get(4)?,
        })
    })?;
    Ok(states.collect::<Result<_, _>>()?)
}

fn videos_json(videos: &[Video]) -> String {
    let videos = videos.iter().map(|v| {
        json!({"id": v.id, "title": v.title, "season": v.season, "episode": v.episode,
            "released": v.released})
    });
    Value::from_iter(videos).to_string()
}

fn read_videos(text: &str) -> Vec<Video> {
    let videos: Vec<Value> = serde_json::from_str(text).unwrap_or_default();
    videos.iter().filter_map(read_video).collect()
}

pub(crate) fn shape_name(shape: PosterShape) -> &'static str {
    match shape {
        PosterShape::Poster => "poster",
        PosterShape::Square => "square",
        PosterShape::Landscape => "landscape",
    }
}

pub(crate) fn shape(name: &str) -> PosterShape {
    match name {
        "square" => PosterShape::Square,
        "landscape" => PosterShape::Landscape,
        _ => PosterShape::Poster,
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::registry::SecretError;

    struct Xor;
    impl SecretBox for Xor {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(plain.iter().map(|b| b ^ 0xA5).collect())
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
            self.seal(sealed)
        }
    }

    /// As when the Windows account's key was lost.
    struct Lost;
    impl SecretBox for Lost {
        fn seal(&self, _: &[u8]) -> Result<Vec<u8>, SecretError> {
            Err(SecretError)
        }
        fn open(&self, _: &[u8]) -> Result<Vec<u8>, SecretError> {
            Err(SecretError)
        }
    }

    fn open(dir: &TempDir, secrets: impl SecretBox + 'static) -> Library {
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        Library::new(db, Arc::new(secrets))
    }

    fn library() -> (TempDir, Library) {
        let dir = TempDir::new().unwrap();
        let library = open(&dir, Xor);
        (dir, library)
    }

    fn episode(id: &str, episode: u32) -> Video {
        Video {
            id: id.into(),
            title: format!("Part {episode}"),
            season: Some(1),
            episode: Some(episode),
            released: Some("2020-01-01".into()),
            thumbnail: None,
            overview: None,
            streams: None,
        }
    }

    fn series() -> TitleInfo {
        TitleInfo {
            kind: "series".into(),
            id: "s".into(),
            name: "Series".into(),
            release_info: Some("2020".into()),
            poster: Some("https://img.example/SECRET/s.jpg".into()),
            poster_shape: PosterShape::Square,
            videos: vec![episode("e1", 1), episode("e2", 2)],
        }
    }

    fn at(video_id: &str, position_ms: u64) -> WatchState {
        WatchState {
            video_id: video_id.into(),
            position_ms,
            duration_ms: Some(100_000),
            watched: false,
            updated_at: 7,
        }
    }

    fn saved(l: &Library) -> SavedTitle {
        l.title("series", "s").unwrap().unwrap()
    }

    #[test]
    fn everything_survives_reopening() {
        let (dir, l) = library();
        l.remember(&series()).unwrap();
        l.set_added("series", "s", true, 5).unwrap();
        l.hide("series", "s", 6).unwrap();
        l.record("series", "s", &at("e1", 40_000)).unwrap();
        drop(l);
        let expected = SavedTitle {
            info: series(),
            added_at: Some(5),
            hidden_at: Some(6),
            watch: vec![at("e1", 40_000)],
        };
        let l = open(&dir, Xor);
        assert_eq!(saved(&l), expected);
        assert_eq!(l.titles().unwrap(), [expected]);
        assert_eq!(l.title("movie", "s").unwrap(), None);
    }

    #[test]
    fn positions_of_a_title_are_separate() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.record("series", "s", &at("e1", 1000)).unwrap();
        l.record("series", "s", &at("e2", 2000)).unwrap();
        l.record("series", "s", &at("e1", 3000)).unwrap();
        assert_eq!(saved(&l).watch, [at("e1", 3000), at("e2", 2000)]);
    }

    #[test]
    fn watching_again_keeps_the_mark() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.set_watched("series", "s", &["e1".into()], true, 3)
            .unwrap();
        l.record("series", "s", &at("e1", 1000)).unwrap();
        let watch = &saved(&l).watch[0];
        assert!(watch.watched && watch.position_ms == 1000);
    }

    #[test]
    fn less_information_never_erases_more() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        let less = TitleInfo {
            release_info: None,
            poster: None,
            videos: Vec::new(),
            ..series()
        };
        l.remember(&less).unwrap();
        assert_eq!(saved(&l).info, series());
    }

    #[test]
    fn new_episodes_are_added() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        let mut more = series();
        more.videos.push(episode("e3", 3));
        l.remember(&more).unwrap();
        assert_eq!(saved(&l).info.videos.len(), 3);
    }

    #[test]
    fn unwatched_forgets_the_position() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.record("series", "s", &at("e1", 1000)).unwrap();
        l.record("series", "s", &at("e2", 1000)).unwrap();
        l.set_watched("series", "s", &["e1".into()], false, 8)
            .unwrap();
        assert_eq!(saved(&l).watch, [at("e2", 1000)]);
    }

    #[test]
    fn watched_clears_the_position() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.record("series", "s", &at("e1", 1000)).unwrap();
        let ids = ["e1".to_owned(), "e2".to_owned()];
        l.set_watched("series", "s", &ids, true, 8).unwrap();
        for watch in saved(&l).watch {
            assert_eq!(
                (watch.watched, watch.position_ms, watch.updated_at),
                (true, 0, 8)
            );
        }
    }

    #[test]
    fn leaving_the_library_keeps_positions() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.set_added("series", "s", true, 5).unwrap();
        l.record("series", "s", &at("e1", 1000)).unwrap();
        l.set_added("series", "s", false, 6).unwrap();
        assert_eq!((saved(&l).added_at, saved(&l).watch.len()), (None, 1));
    }

    #[test]
    fn adding_again_keeps_the_first_date() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.set_added("series", "s", true, 5).unwrap();
        l.set_added("series", "s", true, 9).unwrap();
        assert_eq!(saved(&l).added_at, Some(5));
    }

    #[test]
    fn an_untouched_title_is_forgotten() {
        let (_dir, l) = library();
        l.remember(&series()).unwrap();
        l.set_added("series", "s", true, 5).unwrap();
        l.set_added("series", "s", false, 6).unwrap();
        assert_eq!(l.title("series", "s").unwrap(), None);
    }

    #[test]
    fn poster_address_is_not_readable() {
        let (dir, l) = library();
        l.remember(&series()).unwrap();
        for file in fs::read_dir(dir.path()).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            assert!(!bytes.windows(6).any(|part| part == b"SECRET"));
        }
    }

    #[test]
    fn unreadable_poster_is_left_out() {
        let (dir, l) = library();
        l.remember(&series()).unwrap();
        drop(l);
        let l = open(&dir, Lost);
        assert_eq!(
            (saved(&l).info.poster, saved(&l).info.name.as_str()),
            (None, "Series")
        );
        // A poster that cannot be sealed is no reason to lose the rest.
        let other = TitleInfo {
            id: "t".into(),
            ..series()
        };
        l.remember(&other).unwrap();
        assert!(l.title("series", "t").unwrap().is_some());
    }
}
