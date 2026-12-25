//! The titles in the user's addon lists, so that they can be searched without asking anyone.

use std::sync::Arc;

use rusqlite::{OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};

use crate::{
    database::{Database, DatabaseError},
    library::{shape, shape_name},
    model::MetaPreview,
    registry::SecretBox,
};

const KEPT_FOR: i64 = 30 * 24 * 60 * 60;
const MOST_TITLES: u32 = 50_000;
const COMPARED: u32 = 2_000;

// An addon can send anything, and all of it for every title.
const LONGEST_ID: usize = 500;
const LONGEST_NAME: usize = 300;
const LONGEST_DESCRIPTION: usize = 500;
const MOST_GENRES: usize = 10;

/// One list of an addon.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ListKey {
    pub install_id: String,
    pub kind: String,
    pub catalog_id: String,
}

/// What a list says about a title that is not searched.
#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Details {
    rating: Option<String>,
    genres: Vec<String>,
    description: Option<String>,
}

/// Copies share one database.
#[derive(Clone)]
pub struct TitleIndex {
    db: Database,
    secrets: Arc<dyn SecretBox>,
}

impl TitleIndex {
    pub fn new(db: Database, secrets: Arc<dyn SecretBox>) -> TitleIndex {
        TitleIndex { db, secrets }
    }

    /// Says how many of the titles were not in this list before. Does nothing if the addon was
    /// removed in the meantime.
    pub fn save(
        &self,
        list: &ListKey,
        items: &[MetaPreview],
        now: i64,
    ) -> Result<usize, DatabaseError> {
        // The address can hold a private key. Without a poster the title is still useful.
        let seal = |address: &String| self.secrets.seal(address.as_bytes()).ok();
        let items: Vec<_> = items
            .iter()
            .filter(|item| item.id.len() <= LONGEST_ID && !item.name.trim().is_empty())
            .map(|item| (item, item.poster.as_ref().and_then(seal)))
            .collect();
        let mut db = self.db.lock();
        let tx = db.transaction()?;
        let ListKey {
            install_id,
            kind: list_kind,
            catalog_id,
        } = list;
        let is_installed = tx
            .prepare_cached("SELECT 1 FROM addons WHERE install_id = ?")?
            .exists([install_id])?;
        if !is_installed {
            return Ok(0);
        }
        let mut new = 0;
        for (item, poster) in items {
            let known = tx
                .prepare_cached(
                    "SELECT 1 FROM list_titles
                     WHERE install_id = ? AND list_kind = ? AND catalog_id = ? AND kind = ?
                         AND meta_id = ?",
                )?
                .exists([install_id, list_kind, catalog_id, &item.kind, &item.id])?;
            new += usize::from(!known);
            let details = Details {
                rating: item.imdb_rating.as_deref().map(|text| cut(text, 20)),
                genres: item
                    .genres
                    .iter()
                    .take(MOST_GENRES)
                    .map(|g| cut(g, 50))
                    .collect(),
                description: item
                    .description
                    .as_deref()
                    .map(|d| cut(d, LONGEST_DESCRIPTION)),
            };
            tx.prepare_cached(
                "INSERT INTO list_titles (install_id, list_kind, catalog_id, kind, meta_id, name,
                     release_info, poster_shape, sealed_poster, details_json, seen_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT (install_id, list_kind, catalog_id, kind, meta_id) DO UPDATE SET
                     name = excluded.name,
                     release_info = excluded.release_info,
                     poster_shape = excluded.poster_shape,
                     sealed_poster = excluded.sealed_poster,
                     details_json = excluded.details_json,
                     seen_at = excluded.seen_at",
            )?
            .execute(params![
                install_id,
                list_kind,
                catalog_id,
                item.kind,
                item.id,
                cut(item.name.trim(), LONGEST_NAME),
                item.release_info.as_deref().map(|text| cut(text, 50)),
                shape_name(item.poster_shape),
                poster,
                serde_json::to_string(&details).unwrap_or_else(|_| "{}".into()),
                now,
            ])?;
        }
        tx.commit()?;
        Ok(new)
    }

    /// Titles in which every word of the text begins a word of the name, best first. A year may
    /// be that of the title instead.
    pub fn search(
        &self,
        text: &str,
        addons: &[String],
        limit: usize,
    ) -> Result<Vec<MetaPreview>, DatabaseError> {
        let words: Vec<&str> = text
            .split_whitespace()
            .filter(|word| word.contains(char::is_alphanumeric))
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        let phrase = quoted(&words.join(" "));
        let mut fits = "SELECT rowid AS id FROM list_words WHERE list_words MATCH ?1".to_owned();
        let (mut year, mut rest) = ("", String::new());
        if let Some(at) = words.iter().rposition(|word| is_year(word)) {
            year = words[at];
            rest = all_begin(&[&words[..at], &words[at + 1..]].concat());
            fits += " UNION SELECT id FROM list_titles WHERE instr(release_info, ?6) > 0";
            if !rest.is_empty() {
                fits += " AND id IN (SELECT rowid FROM list_words WHERE list_words MATCH ?7)";
            }
        }
        // First the name itself, then names that begin with the words, then with the text.
        // Tens of thousands can fit, so only the best are compared by how many lists have them.
        let sql = format!(
            "WITH fits AS ({fits}), good AS (
                 SELECT t.id, kind, meta_id, name, CASE
                     WHEN t.id IN (SELECT rowid FROM list_words WHERE list_words MATCH ?3)
                         THEN iif(length(name) = ?5, 0, 1)
                     WHEN t.id IN (SELECT rowid FROM list_words WHERE list_words MATCH ?4)
                         THEN 2
                     ELSE 3 END AS place
                 FROM fits CROSS JOIN list_titles t ON t.id = fits.id
                 WHERE install_id IN (SELECT value FROM json_each(?2))
                 ORDER BY place, length(name) LIMIT {COMPARED}),
             best AS (
                 SELECT min(id) AS id, min(place) AS place, count(*) AS lists
                 FROM good GROUP BY kind, meta_id)
             SELECT t.* FROM best JOIN list_titles t USING (id)
             ORDER BY place, lists DESC, length(name), name, id LIMIT ?8"
        );
        let addons = serde_json::to_string(addons).unwrap_or_else(|_| "[]".into());
        let db = self.db.lock();
        let mut query = db.prepare_cached(&sql)?;
        let values = params![
            all_begin(&words),
            addons,
            format!("^ {phrase}"),
            format!("^ {phrase} *"),
            text.trim().chars().count() as i64,
            year,
            rest,
            limit as i64,
        ];
        let titles = query.query_map(values, |row| self.read(row))?;
        Ok(titles.collect::<Result<_, _>>()?)
    }

    /// What the lists say about a title, the latest first.
    pub fn find(
        &self,
        kind: &str,
        id: &str,
        addons: &[String],
    ) -> Result<Option<MetaPreview>, DatabaseError> {
        let db = self.db.lock();
        let addons = serde_json::to_string(addons).unwrap_or_else(|_| "[]".into());
        let mut query = db.prepare_cached(
            "SELECT * FROM list_titles
             WHERE kind = ?1 AND meta_id = ?2 AND install_id IN (SELECT value FROM json_each(?3))
             ORDER BY seen_at DESC, id LIMIT 1",
        )?;
        let found = query.query_row([kind, id, &addons], |row| self.read(row));
        Ok(found.optional()?)
    }

    /// When the list was last read to its end, or as far as the app reads.
    pub fn last_read(&self, list: &ListKey) -> Result<Option<i64>, DatabaseError> {
        let read = self.db.lock().query_row(
            "SELECT read_at FROM list_reads
             WHERE install_id = ? AND kind = ? AND catalog_id = ?",
            [&list.install_id, &list.kind, &list.catalog_id],
            |row| row.get(0),
        );
        Ok(read.optional()?)
    }

    pub fn finish_reading(&self, list: &ListKey, now: i64) -> Result<(), DatabaseError> {
        self.db.lock().execute(
            "INSERT OR REPLACE INTO list_reads
             SELECT install_id, ?2, ?3, ?4 FROM addons WHERE install_id = ?1",
            params![list.install_id, list.kind, list.catalog_id, now],
        )?;
        Ok(())
    }

    /// Deletes what no list has had for long, and then what is too much.
    pub fn tidy(&self, now: i64) -> Result<(), DatabaseError> {
        self.db.lock().execute(
            "DELETE FROM list_titles WHERE seen_at < ?1 OR id IN (
                 SELECT id FROM list_titles ORDER BY seen_at DESC, id LIMIT -1 OFFSET ?2)",
            params![now - KEPT_FOR, MOST_TITLES],
        )?;
        Ok(())
    }

    /// Whether none of these addons has anything to search.
    pub fn is_empty(&self, addons: &[String]) -> Result<bool, DatabaseError> {
        let db = self.db.lock();
        let addons = serde_json::to_string(addons).unwrap_or_else(|_| "[]".into());
        let mut query = db.prepare_cached(
            "SELECT 1 FROM list_titles WHERE install_id IN (SELECT value FROM json_each(?))",
        )?;
        Ok(!query.exists([addons])?)
    }

    fn read(&self, row: &Row) -> rusqlite::Result<MetaPreview> {
        let sealed: Option<Vec<u8>> = row.get("sealed_poster")?;
        let poster = sealed.and_then(|bytes| self.secrets.open(&bytes).ok());
        let details: String = row.get("details_json")?;
        let details: Details = serde_json::from_str(&details).unwrap_or_default();
        Ok(MetaPreview {
            id: row.get("meta_id")?,
            kind: row.get("kind")?,
            name: row.get("name")?,
            poster: poster.and_then(|bytes| String::from_utf8(bytes).ok()),
            poster_shape: shape(&row.get::<_, String>("poster_shape")?),
            release_info: row.get("release_info")?,
            imdb_rating: details.rating,
            genres: details.genres,
            description: details.description,
        })
    }
}

fn cut(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

fn is_year(word: &str) -> bool {
    word.len() == 4
        && word
            .parse()
            .is_ok_and(|year: u16| (1870..2100).contains(&year))
}

/// In quotes, nothing has a meaning of its own.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('"', "\"\""))
}

fn all_begin(words: &[&str]) -> String {
    let each = words.iter().map(|word| format!("{} *", quoted(word)));
    each.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::{
        manifest::Manifest,
        model::PosterShape,
        registry::{Registry, SecretError},
    };

    struct Xor;
    impl SecretBox for Xor {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(plain.iter().map(|b| b ^ 0xA5).collect())
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
            self.seal(sealed)
        }
    }

    struct Setup {
        dir: TempDir,
        db: Database,
        index: TitleIndex,
    }

    /// With the addons "a" and "b".
    fn setup() -> Setup {
        let dir = TempDir::new().unwrap();
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        for id in ["a", "b"] {
            let sql = "INSERT INTO addons VALUES (?1, x'00', CAST(?1 AS BLOB), '{}')";
            db.lock().execute(sql, [id]).unwrap();
        }
        let index = TitleIndex::new(db.clone(), Arc::new(Xor));
        Setup { dir, db, index }
    }

    fn list(addon: &str, catalog: &str) -> ListKey {
        ListKey {
            install_id: addon.into(),
            kind: "movie".into(),
            catalog_id: catalog.into(),
        }
    }

    /// "Name (year)", whose ID is the text.
    fn film(text: &str) -> MetaPreview {
        let (name, year) = match text.split_once(" (") {
            Some((name, year)) => (name, Some(year.trim_end_matches(')').to_owned())),
            None => (text, None),
        };
        MetaPreview {
            id: text.into(),
            kind: "movie".into(),
            name: name.into(),
            poster: Some(format!("https://img.example/SECRET/{}", text.len())),
            poster_shape: PosterShape::Square,
            release_info: year,
            imdb_rating: Some("7.1".into()),
            genres: vec!["Drama".into()],
            description: Some("About it.".into()),
        }
    }

    fn films(texts: &[&str]) -> Vec<MetaPreview> {
        texts.iter().map(|text| film(text)).collect()
    }

    fn both() -> Vec<String> {
        vec!["a".into(), "b".into()]
    }

    impl Setup {
        fn with(self, texts: &[&str]) -> Setup {
            let new = self.index.save(&list("a", "top"), &films(texts), 100);
            assert_eq!(new.unwrap(), texts.len());
            self
        }

        fn ids(&self, text: &str) -> Vec<String> {
            let found = self.index.search(text, &both(), 20).unwrap();
            found.into_iter().map(|title| title.id).collect()
        }

        fn count(&self, table: &str) -> i64 {
            let sql = format!("SELECT count(*) FROM {table}");
            self.db.lock().query_row(&sql, [], |r| r.get(0)).unwrap()
        }

        fn check(&self) {
            let sql = "INSERT INTO list_words (list_words, rank) VALUES ('integrity-check', 1)";
            self.db
                .lock()
                .execute(sql, [])
                .expect("the words differ from the titles");
        }
    }

    #[test]
    fn finds_by_the_start_of_every_word() {
        let s = setup().with(&["The Secret Garden (1993)", "Secret Window", "Spider-Man"]);
        assert_eq!(s.ids("sec gar"), ["The Secret Garden (1993)"]);
        assert_eq!(s.ids("GARDEN secret"), ["The Secret Garden (1993)"]);
        assert_eq!(s.ids("ecret"), [] as [&str; 0]);
        for text in ["spider man", "spider-man", "spid", "man"] {
            assert_eq!(s.ids(text), ["Spider-Man"], "{text}");
        }
    }

    #[test]
    fn what_was_saved_comes_back() {
        let s = setup().with(&["The Secret Garden (1993)"]);
        let want = film("The Secret Garden (1993)");
        assert_eq!(
            s.index.search("garden", &both(), 9).unwrap(),
            [want.clone()]
        );
        let find = |kind, id| s.index.find(kind, id, &both()).unwrap();
        assert_eq!(find("movie", &want.id), Some(want.clone()));
        assert_eq!(find("series", &want.id), None);
        assert_eq!(find("movie", "x"), None);
    }

    #[test]
    fn ignores_accents_and_capitals() {
        let s = setup().with(&["Amélie", "Ame\u{301}lie 2", "Æon"]);
        assert_eq!(s.ids("amelie"), ["Amélie", "Ame\u{301}lie 2"]);
        assert_eq!(s.ids("AMÉLIE"), ["Amélie", "Ame\u{301}lie 2"]);
    }

    #[test]
    fn a_year_narrows() {
        let s = setup().with(&[
            "Dune (1984)",
            "Dune (2021)",
            "1984 (1956)",
            "Other (1984)",
            "Blade Runner 2049 (2017)",
            "Long Show (1983-1985)",
        ]);
        assert_eq!(s.ids("dune 1984"), ["Dune (1984)"]);
        assert_eq!(s.ids("2021 du"), ["Dune (2021)"]);
        assert_eq!(s.ids("blade runner 2049"), ["Blade Runner 2049 (2017)"]);
        assert_eq!(s.ids("long 1983"), ["Long Show (1983-1985)"]);
        assert_eq!(
            s.ids("1984"),
            ["1984 (1956)", "Dune (1984)", "Other (1984)"]
        );
    }

    #[test]
    fn the_exact_name_comes_first() {
        let s = setup().with(&[
            "Italian Job",
            "It Follows",
            "Is It Cake",
            "It",
            "Let It Be",
            "It: Chapter Two",
        ]);
        let want = [
            "It",
            "It Follows",
            "It: Chapter Two",
            "Italian Job",
            "Let It Be",
            "Is It Cake",
        ];
        assert_eq!(s.ids("it"), want);
        let first = s.index.search("it", &both(), 2).unwrap();
        assert_eq!(
            first.iter().map(|t| &t.name).collect::<Vec<_>>(),
            ["It", "It Follows"]
        );
    }

    #[test]
    fn signs_are_ordinary_text() {
        let s = setup().with(&["Near Dark", "What? (2000)", "a OR b", "50/50"]);
        for text in [
            "\"", "*", "-", "NEAR(", "a OR b", "", "  ", "(", "^x", "name:x", "a\"b", "\0", "+",
            "{a}",
        ] {
            let found = s.index.search(text, &both(), 5);
            assert!(found.is_ok(), "{text}: {found:?}");
        }
        assert_eq!(s.ids("NEAR("), ["Near Dark"]);
        assert_eq!(s.ids("a or b"), ["a OR b"]);
        assert_eq!(s.ids("near OR x"), [] as [&str; 0]);
        assert_eq!(s.ids("50/50"), ["50/50"]);
        assert_eq!(s.ids("what ?"), ["What? (2000)"]);
        assert_eq!(s.ids("?"), [] as [&str; 0]);
    }

    #[test]
    fn one_title_in_two_lists_appears_once() {
        let s = setup().with(&["Ab", "Abc"]);
        s.index
            .save(&list("b", "top"), &films(&["Abc"]), 200)
            .unwrap();
        s.index
            .save(&list("a", "new"), &films(&["Abd"]), 200)
            .unwrap();
        assert_eq!(s.ids("ab"), ["Ab", "Abc", "Abd"]);
        // The same title again is not new.
        let again = s.index.save(&list("a", "top"), &films(&["Ab", "New"]), 200);
        assert_eq!(again.unwrap(), 1);
        // A new name replaces the old one.
        let mut renamed = film("Ab");
        renamed.name = "Zoo".into();
        s.index.save(&list("a", "top"), &[renamed], 300).unwrap();
        assert_eq!(s.ids("zoo"), ["Ab"]);
        assert_eq!(s.ids("ab"), ["Abc", "Abd"]);
        s.check();
    }

    #[test]
    fn only_given_addons_count() {
        let s = setup().with(&["Ab"]);
        s.index
            .save(&list("b", "top"), &films(&["Abc"]), 1)
            .unwrap();
        let of = |addon: &str| {
            let found = s.index.search("ab", &[addon.into()], 9).unwrap();
            found.into_iter().map(|t| t.id).collect::<Vec<_>>()
        };
        assert_eq!((of("a"), of("b")), (vec!["Ab".into()], vec!["Abc".into()]));
        assert_eq!(s.index.find("movie", "Ab", &["b".into()]).unwrap(), None);
        assert!(!s.index.is_empty(&both()).unwrap());
        assert!(s.index.is_empty(&["c".into()]).unwrap());
        assert!(s.index.is_empty(&[]).unwrap());
    }

    #[test]
    fn removing_an_addon_removes_its_titles() {
        let dir = TempDir::new().unwrap();
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        let registry = Registry::new(db.clone(), Arc::new(Xor)).unwrap();
        let input = crate::input::parse_input("https://a.example/manifest.json").unwrap();
        let manifest = serde_json::json!({"id": "a", "name": "A", "types": ["movie"],
            "resources": ["catalog"], "catalogs": []});
        let manifest = Manifest::parse(manifest.to_string().as_bytes()).unwrap();
        let id = registry.install(input, manifest).unwrap().install_id;
        let s = Setup {
            index: TitleIndex::new(db.clone(), Arc::new(Xor)),
            dir,
            db,
        };
        let key = list(&id, "top");
        s.index.save(&key, &films(&["PRIVATENAME"]), 1).unwrap();
        s.index.finish_reading(&key, 1).unwrap();
        registry.remove(&id).unwrap();
        assert_eq!((s.count("list_titles"), s.count("list_reads")), (0, 0));
        s.check();
        // What arrives late is not saved.
        assert_eq!(s.index.save(&key, &films(&["PRIVATENAME"]), 2).unwrap(), 0);
        s.index.finish_reading(&key, 2).unwrap();
        assert_eq!(s.index.last_read(&key).unwrap(), None);
        let data = fs::read(s.dir.path().join("app.db")).unwrap();
        let data = String::from_utf8_lossy(&data).to_lowercase();
        assert!(
            !data.contains("privatename"),
            "it can still be read in the file"
        );
    }

    #[test]
    fn posters_are_sealed() {
        let s = setup().with(&["Ab"]);
        let data = fs::read(s.dir.path().join("app.db")).unwrap();
        assert!(!String::from_utf8_lossy(&data).contains("SECRET"));
        let found = s.index.search("ab", &both(), 1).unwrap();
        assert_eq!(found[0].poster, film("Ab").poster);
    }

    #[test]
    fn old_and_surplus_titles_go() {
        let s = setup().with(&["Old"]);
        s.index
            .save(&list("a", "top"), &films(&["Kept"]), 101)
            .unwrap();
        s.index.tidy(100 + KEPT_FOR).unwrap();
        assert_eq!(s.count("list_titles"), 2);
        s.index.tidy(101 + KEPT_FOR).unwrap();
        assert_eq!(s.ids("old"), [] as [&str; 0]);
        assert_eq!(s.ids("kept"), ["Kept"]);
        let many: Vec<_> = (0..MOST_TITLES)
            .map(|n| film(&format!("Film {n}")))
            .collect();
        s.index.save(&list("a", "all"), &many, 200).unwrap();
        s.index.tidy(300).unwrap();
        assert_eq!(s.count("list_titles"), i64::from(MOST_TITLES));
        assert_eq!(s.ids("kept"), [] as [&str; 0], "it was unseen for longest");
        s.check();
    }

    #[test]
    fn remembers_when_a_list_was_read() {
        let s = setup();
        let key = list("a", "top");
        assert_eq!(s.index.last_read(&key).unwrap(), None);
        s.index.finish_reading(&key, 5).unwrap();
        s.index.finish_reading(&key, 9).unwrap();
        assert_eq!(s.index.last_read(&key).unwrap(), Some(9));
        assert_eq!(s.index.last_read(&list("a", "new")).unwrap(), None);
    }

    #[test]
    fn a_reset_leaves_a_working_index() {
        let s = setup().with(&["PRIVATENAME one"]);
        s.db.reset().unwrap();
        s.check();
        let data = fs::read(s.dir.path().join("app.db")).unwrap();
        let data = String::from_utf8_lossy(&data).to_lowercase();
        assert!(!data.contains("privatename"));
        let sql = "INSERT INTO addons VALUES ('a', x'00', x'01', '{}')";
        s.db.lock().execute(sql, []).unwrap();
        let s = s.with(&["Two"]);
        assert_eq!(s.ids("two"), ["Two"]);
    }

    #[test]
    #[cfg_attr(
        debug_assertions,
        ignore = "only a release build is as fast as the app"
    )]
    fn fifty_thousand_titles_answer_within_50_ms() {
        let s = setup();
        let names = ["The Night", "A Day of", "Return to", "Lost in"];
        let all: Vec<_> = (0..MOST_TITLES as usize)
            .map(|n| film(&format!("{} Place {n} ({})", names[n % 4], 1950 + n % 70)))
            .collect();
        s.index.save(&list("a", "all"), &all, 1).unwrap();
        for text in [
            "th",
            "place",
            "the ni pl",
            "place 1984",
            "1984",
            "lost in place 41",
            "zz",
        ] {
            let started = std::time::Instant::now();
            s.index.search(text, &both(), 60).unwrap();
            let took = started.elapsed().as_millis();
            println!("{text}: {took} ms");
            assert!(took <= 50, "{text} took {took} ms");
        }
    }
}
