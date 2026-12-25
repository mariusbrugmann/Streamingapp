//! Going on when Windows can no longer open what was saved, for example after the password
//! was reset from outside, or when the app's folder was copied to another computer.

use rusqlite::{Connection, OptionalExtension, params};

use super::{
    AddonChoices, MissingAddon, RegistryError, SecretBox, SecretError, StoredInput, Tier,
    from_json, hash, profiles::read_missing, read_input, to_json,
};
use crate::manifest::Manifest;

/// Turns every addon that cannot be read into one its profiles wait for, with what was chosen
/// for it. Returns how many there were.
pub(super) fn recover(tx: &Connection, secrets: &dyn SecretBox) -> Result<usize, RegistryError> {
    let mut lost = Vec::new();
    for (install_id, sealed) in sealed_inputs(tx)? {
        if read_input(secrets, &sealed).is_err() {
            lost.push(install_id);
        }
    }
    if lost.is_empty() {
        return Ok(0);
    }
    let mut query = tx.prepare(
        "SELECT profile_id, install_id, manifest_json, enabled, tier, timeout_ms, allow_probe,
                pinned_meta IS install_id
         FROM profile_addons JOIN addons USING (install_id)
              JOIN profiles ON profiles.id = profile_id
         ORDER BY profile_id, sort",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        if !lost.contains(&row.get(1)?) {
            continue;
        }
        // Without it there is no name to show.
        let Ok(manifest) = from_json::<Manifest>(&row.get::<_, String>(2)?) else {
            continue;
        };
        let addon = MissingAddon {
            addon_id: manifest.id,
            name: manifest.name,
            choices: AddonChoices {
                enabled: row.get(3)?,
                tier: Tier::read(&row.get::<_, String>(4)?),
                timeout_ms: row.get(5)?,
                allow_probe: row.get(6)?,
                pinned: row.get(7)?,
            },
        };
        let profile: i64 = row.get(0)?;
        let sql = "SELECT missing_json FROM profiles WHERE id = ?";
        let text: String = tx.query_row(sql, [profile], |row| row.get(0))?;
        let mut missing = read_missing(&text);
        missing.push(addon);
        tx.execute(
            "UPDATE profiles SET missing_json = ? WHERE id = ?",
            params![to_json(&missing)?, profile],
        )?;
    }
    for install_id in &lost {
        tx.execute("DELETE FROM addons WHERE install_id = ?", [install_id])?;
    }
    Ok(lost.len())
}

/// The key that recognises repeated links. When none can be opened there will be a new one, for
/// which every addon must be readable.
pub(super) fn hash_key(tx: &Connection, secrets: &dyn SecretBox) -> Result<Vec<u8>, RegistryError> {
    let sql = "SELECT value FROM settings WHERE name = 'hash_key'";
    let saved = tx.query_row(sql, [], |row| row.get::<_, Vec<u8>>(0));
    if let Some(key) = saved.optional()?.and_then(|key| secrets.open(&key).ok()) {
        return Ok(key);
    }
    let mut key = vec![0; 32];
    getrandom::fill(&mut key).map_err(|_| SecretError)?;
    tx.execute(
        "INSERT OR REPLACE INTO settings (name, value) VALUES ('hash_key', ?)",
        [secrets.seal(&key)?],
    )?;
    for (install_id, sealed) in sealed_inputs(tx)? {
        let stored = to_json(&StoredInput::from(&read_input(secrets, &sealed)?))?;
        tx.execute(
            "UPDATE addons SET address_hash = ? WHERE install_id = ?",
            params![hash(&key, &stored), install_id],
        )?;
    }
    Ok(key)
}

fn sealed_inputs(tx: &Connection) -> rusqlite::Result<Vec<(String, Vec<u8>)>> {
    let mut query = tx.prepare("SELECT install_id, sealed_input FROM addons")?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

#[cfg(test)]
mod tests {
    use std::sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
    };

    use rusqlite::types::Value;
    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::{
        database::Database,
        input::{AddonInput, parse_input},
        registry::{NewProfile, Registry},
    };

    /// Opens only what was sealed with the same number, as Windows does with its keys.
    #[derive(Clone)]
    struct Keyed(Arc<AtomicU8>);
    impl SecretBox for Keyed {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
            let key = self.0.load(Ordering::Relaxed);
            Ok([&[key], plain].concat())
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
            match sealed.split_first() {
                Some((key, plain)) if *key == self.0.load(Ordering::Relaxed) => Ok(plain.to_vec()),
                _ => Err(SecretError),
            }
        }
    }

    fn database(dir: &TempDir) -> Database {
        Database::open(&dir.path().join("app.db")).unwrap()
    }

    fn open(dir: &TempDir, key: u8) -> Registry {
        let secrets = Keyed(Arc::new(AtomicU8::new(key)));
        Registry::new(database(dir), Arc::new(secrets)).unwrap()
    }

    fn manifest(id: &str) -> Manifest {
        Manifest::from_value(&json!({
            "id": id, "name": format!("Addon {id}"), "types": ["movie"], "resources": ["meta"]
        }))
        .unwrap()
    }

    fn url(id: &str) -> AddonInput {
        parse_input(&format!("https://a.example/{id}/manifest.json")).unwrap()
    }

    fn slow() -> AddonChoices {
        AddonChoices {
            enabled: false,
            tier: Tier::Backup,
            timeout_ms: 4000,
            allow_probe: false,
            pinned: true,
        }
    }

    /// "Default" has A. "Second", which is active, has A too, and B with its own choices.
    fn two_profiles(dir: &TempDir) -> Registry {
        let r = open(dir, 1);
        r.install(url("a"), manifest("a")).unwrap();
        r.add_profile(NewProfile {
            name: "Second".into(),
            filters: Default::default(),
            addons: vec![
                (url("b"), manifest("b"), slow()),
                (url("a"), manifest("a"), AddonChoices::default()),
            ],
            missing: Vec::new(),
        })
        .unwrap();
        r
    }

    fn missing(id: &str, choices: AddonChoices) -> MissingAddon {
        MissingAddon {
            addon_id: id.into(),
            name: format!("Addon {id}"),
            choices,
        }
    }

    fn rows(dir: &TempDir) -> Vec<Vec<Value>> {
        let db = database(dir);
        let db = db.lock();
        let mut all = Vec::new();
        for table in ["settings", "addons", "profiles", "profile_addons"] {
            let mut query = db.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let width = query.column_count();
            let found = query
                .query_map([], |row| (0..width).map(|at| row.get(at)).collect())
                .unwrap();
            all.extend(found.map(Result::unwrap));
        }
        all
    }

    #[test]
    fn a_lost_key_keeps_the_library_and_names_the_addons() {
        let dir = TempDir::new().unwrap();
        drop(two_profiles(&dir));
        let add_title = "INSERT INTO titles (kind, meta_id, name, poster_shape, videos_json)
                         VALUES ('movie', 'm', 'Film', 'poster', '[]')";
        database(&dir).lock().execute(add_title, []).unwrap();

        let r = open(&dir, 2);
        assert_eq!(r.lost(), 2);
        assert_eq!(r.list().unwrap(), []);
        let profiles = r.profiles().unwrap();
        assert_eq!(profiles[0].missing, [missing("a", AddonChoices::default())]);
        assert_eq!(
            profiles[1].missing,
            [missing("b", slow()), missing("a", AddonChoices::default())]
        );
        let titles = "SELECT count(*) FROM titles";
        let titles: u32 = r.db().query_row(titles, [], |row| row.get(0)).unwrap();
        assert_eq!(titles, 1);

        let again = r.install(url("b"), manifest("b")).unwrap();
        assert!(!again.enabled && !again.allow_probe && again.tier == Tier::Backup);
        assert_eq!(again.timeout.as_millis(), 4000);
        assert_eq!(r.pinned_meta().unwrap(), Some(again.install_id.clone()));
        drop(r);

        let r = open(&dir, 2);
        assert_eq!(r.lost(), 0);
        assert_eq!(r.list().unwrap(), [again]);
    }

    #[test]
    fn one_unreadable_addon_leaves_the_others() {
        let dir = TempDir::new().unwrap();
        let r = two_profiles(&dir);
        let a = r.find(&url("a")).unwrap();
        let b = r.find(&url("b")).unwrap();
        drop(r);
        let damage = "UPDATE addons SET sealed_input = x'01ff' WHERE install_id = ?";
        assert_eq!(database(&dir).lock().execute(damage, [b]).unwrap(), 1);

        let r = open(&dir, 1);
        assert_eq!(r.lost(), 1);
        assert_eq!(r.find(&url("a")).unwrap(), a);
        assert_eq!(r.list().unwrap().len(), 1);
        assert_eq!(r.profiles().unwrap()[1].missing, [missing("b", slow())]);
    }

    #[test]
    fn a_lost_hash_key_alone_loses_no_addon() {
        let dir = TempDir::new().unwrap();
        let r = two_profiles(&dir);
        let a = r.find(&url("a")).unwrap();
        drop(r);
        let damage = "UPDATE settings SET value = x'09' WHERE name = 'hash_key'";
        assert_eq!(database(&dir).lock().execute(damage, []).unwrap(), 1);

        let r = open(&dir, 1);
        assert_eq!((r.lost(), r.list().unwrap().len()), (0, 2));
        assert_eq!(r.find(&url("a")).unwrap(), a);
        assert!(matches!(
            r.install(url("a"), manifest("a")),
            Err(RegistryError::AlreadyInstalled(_))
        ));
    }

    #[test]
    fn a_key_that_works_again_changes_nothing() {
        let dir = TempDir::new().unwrap();
        drop(two_profiles(&dir));
        let before = rows(&dir);
        drop(open(&dir, 1));
        assert_eq!(rows(&dir), before);
    }
}
