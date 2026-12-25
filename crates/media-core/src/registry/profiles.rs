//! Several addon setups side by side. One of them is active.

use std::collections::HashMap;

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use super::{
    Registry, RegistryError, Tier, active_profile, delete_unused, found, from_json, millis, to_json,
};
use crate::{input::AddonInput, manifest::Manifest, profile_file, ranking::Filters};

const MOST_PROFILES: usize = 50;
pub const LONGEST_NAME: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub id: i64,
    pub name: String,
    pub addon_count: u32,
    pub active: bool,
    pub missing: Vec<MissingAddon>,
    /// Names of the addons that no other profile uses.
    pub only_here: Vec<String>,
}

/// An addon whose link did not come with the profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MissingAddon {
    /// The ID its manifest will have.
    pub addon_id: String,
    pub name: String,
    pub choices: AddonChoices,
}

/// What the user set for an addon, except sharing, which is asked again on every computer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AddonChoices {
    pub enabled: bool,
    pub tier: Tier,
    pub timeout_ms: u32,
    pub allow_probe: bool,
    /// Whether it is asked first for title details.
    pub pinned: bool,
}

impl Default for AddonChoices {
    fn default() -> AddonChoices {
        let tier = Tier::Primary;
        AddonChoices {
            enabled: true,
            tier,
            timeout_ms: u32::try_from(millis(tier.default_timeout())).unwrap_or(u32::MAX),
            allow_probe: true,
            pinned: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewProfile {
    pub name: String,
    pub filters: Filters,
    pub addons: Vec<(AddonInput, Manifest, AddonChoices)>,
    pub missing: Vec<MissingAddon>,
}

impl Registry {
    /// By name, ignoring case.
    pub fn profiles(&self) -> Result<Vec<Profile>, RegistryError> {
        let db = self.db();
        let mut query = db.prepare(
            "SELECT profile_id, manifest_json,
                    (SELECT count(*) FROM profile_addons o WHERE o.install_id = p.install_id)
             FROM profile_addons p JOIN addons USING (install_id) ORDER BY profile_id, sort",
        )?;
        let mut addons: HashMap<i64, (u32, Vec<String>)> = HashMap::new();
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let (count, only_here) = addons.entry(row.get(0)?).or_default();
            *count += 1;
            if row.get::<_, u32>(2)? == 1 {
                let manifest: Manifest = from_json(&row.get::<_, String>(1)?)?;
                only_here.push(manifest.name);
            }
        }
        let mut query = db.prepare("SELECT id, name, active, missing_json FROM profiles")?;
        let profiles = query.query_map([], |row| {
            let id = row.get(0)?;
            let (addon_count, only_here) = addons.remove(&id).unwrap_or_default();
            Ok(Profile {
                id,
                name: row.get(1)?,
                addon_count,
                active: row.get(2)?,
                missing: read_missing(&row.get::<_, String>(3)?),
                only_here,
            })
        })?;
        let mut profiles: Vec<Profile> = profiles.collect::<Result<_, _>>()?;
        profiles.sort_by_cached_key(|profile| profile.name.to_lowercase());
        Ok(profiles)
    }

    /// The names of all addons, whatever the profile, by install ID.
    pub fn names(&self) -> Result<HashMap<String, String>, RegistryError> {
        let db = self.db();
        let mut query = db.prepare("SELECT install_id, manifest_json FROM addons")?;
        let mut rows = query.query([])?;
        let mut names = HashMap::new();
        while let Some(row) = rows.next()? {
            let manifest: Manifest = from_json(&row.get::<_, String>(1)?)?;
            names.insert(row.get(0)?, manifest.name);
        }
        Ok(names)
    }

    /// An empty one. Switches to it.
    pub fn create_profile(&self, name: &str) -> Result<i64, RegistryError> {
        self.add_profile(NewProfile {
            name: name.to_owned(),
            filters: Filters::default(),
            addons: Vec::new(),
            missing: Vec::new(),
        })
    }

    /// Copies everything in a profile, and switches to the copy.
    pub fn duplicate_profile(&self, id: i64, name: &str) -> Result<i64, RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        exists(&tx, id)?;
        let new = insert(&tx, name)?;
        tx.execute(
            "UPDATE profiles SET (pinned_meta, filters_json, missing_json) =
                 (SELECT pinned_meta, filters_json, missing_json FROM profiles WHERE id = ?)
             WHERE id = ?",
            [id, new],
        )?;
        tx.execute(
            "INSERT INTO profile_addons
             SELECT ?, install_id, enabled, tier, sort, timeout_ms, allow_probe,
                    share_playback, share_library
             FROM profile_addons WHERE profile_id = ?",
            [new, id],
        )?;
        activate(&tx, new)?;
        tx.commit()?;
        Ok(new)
    }

    /// Adds a whole profile or nothing, and switches to it.
    pub fn add_profile(&self, new: NewProfile) -> Result<i64, RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let id = insert(&tx, &new.name)?;
        tx.execute(
            "UPDATE profiles SET filters_json = ?, missing_json = ? WHERE id = ?",
            params![to_json(&new.filters)?, to_json(&new.missing)?, id],
        )?;
        for (input, manifest, choices) in new.addons {
            self.put(&tx, id, input, manifest, choices)?;
        }
        activate(&tx, id)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn rename_profile(&self, id: i64, name: &str) -> Result<(), RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        exists(&tx, id)?;
        let name = free_name(&tx, name, Some(id))?;
        tx.execute(
            "UPDATE profiles SET name = ? WHERE id = ?",
            params![name, id],
        )?;
        Ok(tx.commit()?)
    }

    pub fn switch_profile(&self, id: i64) -> Result<(), RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        exists(&tx, id)?;
        activate(&tx, id)?;
        Ok(tx.commit()?)
    }

    /// Also deletes the links that no other profile uses. If it was active, the first of the
    /// others becomes active.
    pub fn delete_profile(&self, id: i64) -> Result<(), RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let was_active: bool = exists(&tx, id)?;
        let mut others = names(&tx)?;
        others.retain(|(other, _)| *other != id);
        others.sort_by_cached_key(|(_, name)| name.to_lowercase());
        let first = others.first().ok_or(RegistryError::LastProfile)?.0;
        tx.execute("DELETE FROM profiles WHERE id = ?", [id])?;
        delete_unused(&tx)?;
        if was_active {
            activate(&tx, first)?;
        }
        Ok(tx.commit()?)
    }

    /// The name of any profile, and its content as [`profile_file`] writes it.
    pub fn export_profile(
        &self,
        id: i64,
        with_links: bool,
    ) -> Result<(String, String), RegistryError> {
        let db = self.db();
        exists(&db, id)?;
        let (name, pinned, filters, missing): (String, Option<String>, String, String) = db
            .query_row(
                "SELECT name, pinned_meta, filters_json, missing_json FROM profiles WHERE id = ?",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
            )?;
        let text = profile_file::write(
            &name,
            &serde_json::from_str(&filters).unwrap_or_default(),
            &self.list_in(&db, id)?,
            pinned.as_deref(),
            &read_missing(&missing),
            with_links,
        );
        Ok((name, text))
    }

    /// Stops the active profile from waiting for this addon.
    pub fn forget_missing(&self, addon_id: &str) -> Result<(), RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let profile = active_profile(&tx)?;
        let forgotten = take_missing(&tx, profile, addon_id)?;
        found(usize::from(forgotten.is_some()))?;
        Ok(tx.commit()?)
    }
}

/// Removes the entry for this addon and returns its choices.
pub(super) fn take_missing(
    db: &Connection,
    profile: i64,
    addon_id: &str,
) -> Result<Option<AddonChoices>, RegistryError> {
    let sql = "SELECT missing_json FROM profiles WHERE id = ?";
    let text: String = db.query_row(sql, [profile], |row| row.get(0))?;
    let mut missing = read_missing(&text);
    let Some(at) = missing.iter().position(|addon| addon.addon_id == addon_id) else {
        return Ok(None);
    };
    let taken = missing.remove(at);
    db.execute(
        "UPDATE profiles SET missing_json = ? WHERE id = ?",
        params![to_json(&missing)?, profile],
    )?;
    Ok(Some(taken.choices))
}

pub(super) fn read_missing(text: &str) -> Vec<MissingAddon> {
    // Losing the reminder is better than not starting.
    serde_json::from_str(text).unwrap_or_default()
}

/// Whether it is the active one.
pub(super) fn exists(db: &Connection, id: i64) -> Result<bool, RegistryError> {
    let sql = "SELECT active FROM profiles WHERE id = ?";
    let active = db.query_row(sql, [id], |row| row.get(0)).optional()?;
    active.ok_or(RegistryError::NoSuchProfile)
}

fn names(db: &Connection) -> rusqlite::Result<Vec<(i64, String)>> {
    let mut query = db.prepare("SELECT id, name FROM profiles")?;
    let rows = query.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    rows.collect()
}

/// Checks a name for a new profile, or for the one with this ID.
fn free_name(db: &Connection, name: &str, id: Option<i64>) -> Result<String, RegistryError> {
    let name = name.trim();
    let length = name.chars().count();
    if !(1..=LONGEST_NAME).contains(&length) || name.chars().any(char::is_control) {
        return Err(RegistryError::BadName);
    }
    let taken = names(db)?
        .iter()
        .any(|(other, text)| Some(*other) != id && text.to_lowercase() == name.to_lowercase());
    if taken {
        return Err(RegistryError::NameTaken);
    }
    Ok(name.to_owned())
}

fn insert(db: &Connection, name: &str) -> Result<i64, RegistryError> {
    let name = free_name(db, name, None)?;
    if names(db)?.len() >= MOST_PROFILES {
        return Err(RegistryError::TooManyProfiles);
    }
    db.execute("INSERT INTO profiles (name, active) VALUES (?, 0)", [name])?;
    Ok(db.last_insert_rowid())
}

fn activate(db: &Connection, id: i64) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE profiles SET active = 0 WHERE active = 1 AND id <> ?",
        [id],
    )?;
    db.execute("UPDATE profiles SET active = 1 WHERE id = ?", [id])?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::{
        database::Database,
        input::parse_input,
        ranking::HdrRule,
        registry::{AddonPatch, SecretBox, SecretError},
    };

    struct PlainBox;
    impl SecretBox for PlainBox {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(plain.to_vec())
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(sealed.to_vec())
        }
    }

    fn open(dir: &TempDir) -> Registry {
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        Registry::new(db, Arc::new(PlainBox)).unwrap()
    }

    fn manifest(id: &str) -> Manifest {
        Manifest::from_value(&json!({
            "id": id, "name": format!("Addon {id}"), "types": ["movie"], "resources": ["meta"]
        }))
        .unwrap()
    }

    fn url(path: &str) -> AddonInput {
        parse_input(&format!("https://a.example/{path}/manifest.json")).unwrap()
    }

    fn install(r: &Registry, id: &str) -> String {
        r.install(url(id), manifest(id)).unwrap().install_id
    }

    fn listed(r: &Registry) -> Vec<String> {
        let list = r.list().unwrap();
        list.into_iter().map(|addon| addon.manifest.id).collect()
    }

    fn active(r: &Registry) -> Profile {
        let mut active = r.profiles().unwrap();
        active.retain(|profile| profile.active);
        assert_eq!(active.len(), 1, "exactly one is active");
        active.remove(0)
    }

    fn names(r: &Registry) -> Vec<String> {
        let all = r.profiles().unwrap();
        all.into_iter().map(|profile| profile.name).collect()
    }

    fn count(r: &Registry, table: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        r.db().query_row(&sql, [], |row| row.get(0)).unwrap()
    }

    fn missing(id: &str) -> MissingAddon {
        MissingAddon {
            addon_id: id.to_owned(),
            name: format!("Addon {id}"),
            choices: AddonChoices {
                enabled: false,
                tier: Tier::Backup,
                timeout_ms: 4000,
                allow_probe: false,
                pinned: true,
            },
        }
    }

    fn new(name: &str) -> NewProfile {
        NewProfile {
            name: name.to_owned(),
            filters: Filters::default(),
            addons: Vec::new(),
            missing: Vec::new(),
        }
    }

    #[test]
    fn each_profile_has_its_own_choices() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        let (a, b) = (install(&r, "a"), install(&r, "b"));
        r.pin_meta(Some(&a)).unwrap();
        let filters = Filters {
            hdr: HdrRule::Never,
            ..Filters::default()
        };
        r.set_filters(&filters).unwrap();

        let second = r.duplicate_profile(first, "Second").unwrap();
        assert_eq!(active(&r).id, second);
        assert_eq!(listed(&r), ["a", "b"]);
        assert_eq!(r.pinned_meta().unwrap().as_ref(), Some(&a));
        assert_eq!(r.filters().unwrap(), filters);
        r.reorder(&[b.clone(), a.clone()]).unwrap();
        let patch = AddonPatch {
            enabled: Some(false),
            tier: Some(Tier::Backup),
            ..AddonPatch::default()
        };
        r.update(&a, patch).unwrap();
        r.pin_meta(None).unwrap();
        r.set_filters(&Filters::default()).unwrap();

        r.switch_profile(first).unwrap();
        assert_eq!(listed(&r), ["a", "b"]);
        let addon = &r.list().unwrap()[0];
        assert_eq!((addon.enabled, addon.tier), (true, Tier::Primary));
        assert_eq!(r.pinned_meta().unwrap(), Some(a));
        assert_eq!(r.filters().unwrap(), filters);

        r.switch_profile(second).unwrap();
        assert_eq!(listed(&r), ["b", "a"]);
        let addon = &r.list().unwrap()[1];
        assert_eq!((addon.enabled, addon.tier), (false, Tier::Backup));
        assert_eq!(r.pinned_meta().unwrap(), None);
        assert_eq!(r.filters().unwrap(), Filters::default());

        r.create_profile("Third").unwrap();
        assert!(listed(&r).is_empty());
        assert!(matches!(
            r.switch_profile(99),
            Err(RegistryError::NoSuchProfile)
        ));
        assert_eq!(active(&open(&dir)).name, "Third");
    }

    #[test]
    fn an_addon_can_be_in_two_profiles() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        let id = install(&r, "a");
        r.create_profile("Second").unwrap();
        assert_eq!(r.find(&url("a")).unwrap(), None);
        assert!(matches!(
            r.pin_meta(Some(&id)),
            Err(RegistryError::NotFound)
        ));
        let mut newer = manifest("a");
        newer.name = "Newer".into();
        let again = r.install(url("a"), newer).unwrap();
        assert_eq!(again.install_id, id);
        assert_eq!(r.find(&url("a")).unwrap(), Some(id.clone()));
        r.pin_meta(Some(&id)).unwrap();
        assert!(matches!(
            r.install(url("a"), manifest("a")),
            Err(RegistryError::AlreadyInstalled(existing)) if existing == id
        ));
        assert_eq!((count(&r, "addons"), count(&r, "profile_addons")), (1, 2));
        r.switch_profile(first).unwrap();
        assert_eq!(r.list().unwrap()[0].manifest.name, "Newer");
    }

    #[test]
    fn removing_from_one_profile_keeps_the_other() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        let id = install(&r, "a");
        r.pin_meta(Some(&id)).unwrap();
        r.duplicate_profile(first, "Second").unwrap();
        r.remove(&id).unwrap();
        assert!(listed(&r).is_empty());
        assert_eq!(r.pinned_meta().unwrap(), None);
        assert!(matches!(r.remove(&id), Err(RegistryError::NotFound)));
        r.switch_profile(first).unwrap();
        assert_eq!(listed(&r), ["a"]);
        assert_eq!(r.pinned_meta().unwrap(), Some(id));
    }

    #[test]
    fn the_last_use_deletes_the_link() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        let (a, _) = (install(&r, "a"), install(&r, "b"));
        let start = |id: &str| {
            let sql = "INSERT INTO start_timings VALUES (NULL, ?, 'h', 1, 1, 1, NULL, NULL, 1)";
            r.db().execute(sql, [id]).unwrap();
        };
        start(&a);
        let second = r.duplicate_profile(first, "Second").unwrap();
        r.remove(&a).unwrap();
        assert_eq!((count(&r, "addons"), count(&r, "start_timings")), (2, 1));
        let by_id = |id| r.profiles().unwrap().into_iter().find(|p| p.id == id);
        assert_eq!(by_id(first).unwrap().only_here, ["Addon a"]);
        assert!(by_id(second).unwrap().only_here.is_empty());
        assert_eq!(by_id(first).unwrap().addon_count, 2);
        r.delete_profile(first).unwrap();
        assert_eq!((count(&r, "addons"), count(&r, "start_timings")), (1, 0));
        r.remove(&r.list().unwrap()[0].install_id).unwrap();
        assert_eq!(count(&r, "addons"), 0);
    }

    #[test]
    fn the_last_profile_stays() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        let stays = r.delete_profile(first);
        assert!(matches!(stays, Err(RegistryError::LastProfile)));
        // The active one goes, so the first of the others takes its place.
        r.create_profile("b").unwrap();
        r.create_profile("A").unwrap();
        r.switch_profile(first).unwrap();
        r.delete_profile(first).unwrap();
        assert_eq!(active(&r).name, "A");
        let gone = r.delete_profile(first);
        assert!(matches!(gone, Err(RegistryError::NoSuchProfile)));
        assert_eq!(names(&r), ["A", "b"]);
    }

    #[test]
    fn names_are_trimmed_and_unique_ignoring_case() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        let id = r.create_profile(" Ærø ").unwrap();
        assert_eq!(names(&r), ["Default", "Ærø"]);
        for taken in [r.create_profile("ærø"), r.duplicate_profile(id, "ÆRØ")] {
            assert!(matches!(taken, Err(RegistryError::NameTaken)));
        }
        let taken = r.rename_profile(first, "ærø ");
        assert!(matches!(taken, Err(RegistryError::NameTaken)));
        r.rename_profile(id, "ÆRØ").unwrap();
        let long = "ø".repeat(51);
        for bad in ["", "  ", &long, "a\nb"] {
            assert!(matches!(r.create_profile(bad), Err(RegistryError::BadName)));
            assert!(matches!(
                r.rename_profile(id, bad),
                Err(RegistryError::BadName)
            ));
        }
        r.create_profile(&long[..100]).unwrap();
        for n in names(&r).len()..50 {
            r.create_profile(&n.to_string()).unwrap();
        }
        for refused in [r.create_profile("x"), r.duplicate_profile(id, "x")] {
            assert!(matches!(refused, Err(RegistryError::TooManyProfiles)));
        }
        assert_eq!(names(&r).len(), 50);
    }

    #[test]
    fn adding_a_missing_addon_restores_its_choices() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let id = r
            .add_profile(NewProfile {
                missing: vec![missing("a"), missing("b"), missing("c")],
                ..new("Imported")
            })
            .unwrap();
        assert_eq!(active(&r).id, id);
        let addon = r.install(url("a"), manifest("a")).unwrap();
        assert_eq!(
            (addon.enabled, addon.tier, addon.allow_probe),
            (false, Tier::Backup, false)
        );
        assert_eq!(addon.timeout.as_millis(), 4000);
        assert!(!addon.share_playback && !addon.share_library);
        assert_eq!(r.list().unwrap(), std::slice::from_ref(&addon));
        assert_eq!(r.pinned_meta().unwrap(), Some(addon.install_id));
        assert_eq!(active(&r).missing, [missing("b"), missing("c")]);
        r.forget_missing("b").unwrap();
        assert_eq!(active(&r).missing, [missing("c")]);
        let gone = r.forget_missing("b");
        assert!(matches!(gone, Err(RegistryError::NotFound)));
    }

    #[test]
    fn a_new_profile_brings_its_addons() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let shared = install(&r, "a");
        let choices = |pinned| AddonChoices {
            pinned,
            ..missing("").choices
        };
        let brought = NewProfile {
            addons: vec![
                (url("b"), manifest("b"), choices(false)),
                (url("a"), manifest("a"), choices(true)),
            ],
            ..new("Imported")
        };
        r.add_profile(brought).unwrap();
        assert_eq!(listed(&r), ["b", "a"]);
        assert_eq!(r.pinned_meta().unwrap(), Some(shared));
        assert!(!r.list().unwrap()[1].enabled);
    }

    #[test]
    fn there_is_always_one_active_profile() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let first = active(&r).id;
        install(&r, "a");
        let second = r.create_profile("Second").unwrap();
        r.switch_profile(first).unwrap();
        // Each change goes wrong at its last step.
        r.db()
            .execute_batch(
                "CREATE TEMP TRIGGER fails BEFORE UPDATE OF active ON main.profiles
                 WHEN NEW.active = 1 AND OLD.active = 0
                 BEGIN SELECT RAISE(ABORT, 'no'); END;",
            )
            .unwrap();
        let before = r.profiles().unwrap();
        assert!(r.create_profile("x").is_err());
        assert!(r.duplicate_profile(first, "x").is_err());
        let brought = NewProfile {
            addons: vec![(url("b"), manifest("b"), missing("").choices)],
            ..new("x")
        };
        assert!(r.add_profile(brought).is_err());
        assert!(r.switch_profile(second).is_err());
        assert!(r.delete_profile(first).is_err());
        assert_eq!(r.profiles().unwrap(), before);
        assert_eq!((active(&r).id, count(&r, "addons")), (first, 1));
    }

    #[test]
    fn an_import_leaves_a_shared_addon_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let r = open(&dir);
        let shared = install(&r, "a");
        let default = active(&r).id;
        let old = Manifest::from_value(&json!({"id": "a", "name": "Broken", "version": "0.1.0",
            "types": [], "resources": [], "catalogs": []}));
        let mut import = new("Imported");
        import.addons = vec![(url("a"), old.unwrap(), AddonChoices::default())];
        r.add_profile(import).unwrap();
        r.switch_profile(default).unwrap();
        assert_ne!(r.list().unwrap()[0].manifest.name, "Broken");
        // What the addon itself says now does count, for every profile.
        let empty = r.create_profile("Empty").unwrap();
        let mut newer = manifest("a");
        newer.name = "Newer".to_owned();
        assert_eq!(r.install(url("a"), newer).unwrap().install_id, shared);
        r.delete_profile(empty).unwrap();
        r.switch_profile(default).unwrap();
        assert_eq!(r.list().unwrap()[0].manifest.name, "Newer");
    }
}
