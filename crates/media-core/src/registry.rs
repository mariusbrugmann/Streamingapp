//! Installed addons, stored in SQLite with their addresses encrypted.

mod lost;
mod profiles;

pub(crate) use profiles::LONGEST_NAME;
pub use profiles::{AddonChoices, MissingAddon, NewProfile, Profile};

use std::{
    sync::{Arc, MutexGuard},
    time::Duration,
};

use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, Row, TransactionBehavior, params};
use serde::{Deserialize, Serialize};
use sha2::Sha256;

use crate::{
    database::Database,
    input::{AddonInput, AddonUrl, Snippet},
    manifest::Manifest,
    ranking::Filters,
};

const SHORTEST_TIMEOUT: Duration = Duration::from_secs(3);
const LONGEST_TIMEOUT: Duration = Duration::from_secs(5);

const ACTIVE: &str = "(SELECT id FROM profiles WHERE active = 1)";

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("The system could not protect or read the saved addon links.")]
pub struct SecretError;

/// Encrypts data for storage on this computer.
pub trait SecretBox: Send + Sync {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError>;
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError>;
}

#[derive(Debug, thiserror::Error)]
pub enum RegistryError {
    #[error("This addon is already installed.")]
    AlreadyInstalled(String),
    #[error("This addon must be configured on its own page before it can be installed.")]
    NeedsConfiguration,
    #[error("That addon is not installed.")]
    NotFound,
    #[error("Give the profile a name of 1 to 50 characters.")]
    BadName,
    #[error("Another profile already has this name.")]
    NameTaken,
    #[error("There can be at most 50 profiles.")]
    TooManyProfiles,
    #[error("The last profile cannot be deleted.")]
    LastProfile,
    #[error("That profile no longer exists.")]
    NoSuchProfile,
    #[error("The time limit must be between 3 and 5 seconds.")]
    BadTimeout,
    #[error(transparent)]
    Secret(#[from] SecretError),
    #[error("The saved addons could not be read or changed: {0}")]
    Database(#[from] rusqlite::Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Tier {
    Primary,
    Backup,
}

impl Tier {
    pub fn default_timeout(self) -> Duration {
        match self {
            Tier::Primary => Duration::from_secs(3),
            Tier::Backup => Duration::from_secs(5),
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Tier::Primary => "primary",
            Tier::Backup => "backup",
        }
    }

    fn read(text: &str) -> Tier {
        match text == Tier::Backup.as_str() {
            true => Tier::Backup,
            false => Tier::Primary,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct InstalledAddon {
    /// Identifies this installation. One addon can be installed twice with different settings.
    pub install_id: String,
    pub input: AddonInput,
    pub manifest: Manifest,
    pub enabled: bool,
    pub tier: Tier,
    pub order: i64,
    pub timeout: Duration,
    pub allow_probe: bool,
    pub share_playback: bool,
    pub share_library: bool,
}

#[derive(Debug, Clone, Default)]
pub struct AddonPatch {
    pub enabled: Option<bool>,
    pub tier: Option<Tier>,
    pub timeout: Option<Duration>,
    pub allow_probe: Option<bool>,
    pub share_playback: Option<bool>,
    pub share_library: Option<bool>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum StoredInput {
    Url(String),
    Snippet(Snippet),
}

impl From<&AddonInput> for StoredInput {
    fn from(input: &AddonInput) -> StoredInput {
        match input {
            AddonInput::Url(url) => StoredInput::Url(url.expose().to_owned()),
            AddonInput::Snippet(snippet) => StoredInput::Snippet(snippet.clone()),
        }
    }
}

pub struct Registry {
    db: Database,
    secrets: Arc<dyn SecretBox>,
    hash_key: Vec<u8>,
    lost: usize,
}

impl Registry {
    pub fn new(db: Database, secrets: Arc<dyn SecretBox>) -> Result<Registry, RegistryError> {
        let (hash_key, lost) = {
            let mut db = db.lock();
            // Immediate, so two copies of the app starting together end up with one key.
            let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
            let lost = lost::recover(&tx, secrets.as_ref())?;
            let hash_key = lost::hash_key(&tx, secrets.as_ref())?;
            tx.commit()?;
            (hash_key, lost)
        };
        Ok(Registry {
            db,
            secrets,
            hash_key,
            lost,
        })
    }

    /// How many addons could not be read at the start. Their profiles now wait for them.
    pub fn lost(&self) -> usize {
        self.lost
    }

    /// Adds it to the active profile. If the profile was waiting for this addon, it gets the
    /// choices that were kept for it.
    pub fn install(
        &self,
        input: AddonInput,
        manifest: Manifest,
    ) -> Result<InstalledAddon, RegistryError> {
        self.install_in(self.active_profile()?, input, manifest)
    }

    /// Like [`Registry::install`], for a profile that need not be the active one.
    pub fn install_in(
        &self,
        profile: i64,
        input: AddonInput,
        manifest: Manifest,
    ) -> Result<InstalledAddon, RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        profiles::exists(&tx, profile)?;
        let choices = profiles::take_missing(&tx, profile, &manifest.id)?;
        // It comes from the addon itself, so it counts for every profile that has the addon.
        tx.execute(
            "UPDATE addons SET manifest_json = ? WHERE address_hash = ?",
            params![
                to_json(&manifest)?,
                self.hash(&to_json(&StoredInput::from(&input))?)
            ],
        )?;
        let addon = self.put(&tx, profile, input, manifest, choices.unwrap_or_default())?;
        tx.commit()?;
        Ok(addon)
    }

    /// Adds an addon after the others of this profile. One that another profile has too stays as
    /// it is, because a manifest from a file may be old or made up.
    fn put(
        &self,
        tx: &Connection,
        profile: i64,
        input: AddonInput,
        manifest: Manifest,
        choices: AddonChoices,
    ) -> Result<InstalledAddon, RegistryError> {
        if manifest.behavior_hints.configuration_required {
            return Err(RegistryError::NeedsConfiguration);
        }
        let timeout = Duration::from_millis(choices.timeout_ms.into());
        check_timeout(timeout)?;
        let stored = to_json(&StoredInput::from(&input))?;
        // Another profile may already have the link. It is then kept only once.
        let install_id: String = tx.query_row(
            "INSERT INTO addons (install_id, sealed_input, address_hash, manifest_json)
             VALUES (?, ?, ?, ?)
             ON CONFLICT (address_hash) DO UPDATE SET manifest_json = manifest_json
             RETURNING install_id",
            params![
                uuid::Uuid::new_v4().to_string(),
                self.secrets.seal(stored.as_bytes())?,
                self.hash(&stored),
                to_json(&manifest)?
            ],
            |row| row.get(0),
        )?;
        let order = tx
            .query_row(
                "INSERT INTO profile_addons
                 SELECT ?1, ?2, ?3, ?4, COALESCE(MAX(sort), 0) + 1, ?5, ?6, 0, 0
                 FROM profile_addons WHERE profile_id = ?1
                 ON CONFLICT DO NOTHING
                 RETURNING sort",
                params![
                    profile,
                    install_id,
                    choices.enabled,
                    choices.tier.as_str(),
                    choices.timeout_ms,
                    choices.allow_probe
                ],
                |row| row.get(0),
            )
            .optional()?;
        let Some(order) = order else {
            return Err(RegistryError::AlreadyInstalled(install_id));
        };
        if choices.pinned {
            tx.execute(
                "UPDATE profiles SET pinned_meta = ? WHERE id = ?",
                params![install_id, profile],
            )?;
        }
        Ok(InstalledAddon {
            install_id,
            input,
            manifest,
            enabled: choices.enabled,
            tier: choices.tier,
            order,
            timeout,
            allow_probe: choices.allow_probe,
            share_playback: false,
            share_library: false,
        })
    }

    /// Every addon in the active profile, in the user's order.
    pub fn list(&self) -> Result<Vec<InstalledAddon>, RegistryError> {
        let db = self.db();
        self.list_in(&db, active_profile(&db)?)
    }

    /// The profile in use now, for [`Registry::list_of`].
    pub fn active_profile(&self) -> Result<i64, RegistryError> {
        Ok(active_profile(&self.db())?)
    }

    /// Like [`Registry::list`], for any profile. A deleted one has no addons.
    pub fn list_of(&self, profile: i64) -> Result<Vec<InstalledAddon>, RegistryError> {
        self.list_in(&self.db(), profile)
    }

    fn list_in(&self, db: &Connection, profile: i64) -> Result<Vec<InstalledAddon>, RegistryError> {
        let mut query = db.prepare(
            "SELECT install_id, sealed_input, manifest_json, enabled, tier, sort, timeout_ms,
                    allow_probe, share_playback, share_library
             FROM profile_addons JOIN addons USING (install_id)
             WHERE profile_id = ? ORDER BY sort",
        )?;
        let rows = query.query_map([profile], |row| Ok(self.read_addon(row)))?;
        rows.map(|row| row?).collect()
    }

    pub fn update(&self, install_id: &str, patch: AddonPatch) -> Result<(), RegistryError> {
        patch.timeout.map_or(Ok(()), check_timeout)?;
        // One statement, so that edits made at the same time cannot undo each other.
        let changed = self.db().execute(
            &format!(
                "UPDATE profile_addons SET
                     enabled = COALESCE(?1, enabled),
                     timeout_ms = COALESCE(?2, IIF(?3 <> tier, ?4, timeout_ms)),
                     tier = COALESCE(?3, tier),
                     allow_probe = COALESCE(?5, allow_probe),
                     share_playback = COALESCE(?6, share_playback),
                     share_library = COALESCE(?7, share_library)
                 WHERE install_id = ?8 AND profile_id = {ACTIVE}"
            ),
            params![
                patch.enabled,
                patch.timeout.map(millis),
                patch.tier.map(Tier::as_str),
                patch.tier.map(|tier| millis(tier.default_timeout())),
                patch.allow_probe,
                patch.share_playback,
                patch.share_library,
                install_id
            ],
        )?;
        if changed == 0 {
            return Err(RegistryError::NotFound);
        }
        Ok(())
    }

    /// Puts the given addons first, in this order. Any left out keep their place after them.
    pub fn reorder(&self, install_ids: &[String]) -> Result<(), RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let count = i64::try_from(install_ids.len()).unwrap_or(i64::MAX);
        tx.execute(
            &format!("UPDATE profile_addons SET sort = sort + ? WHERE profile_id = {ACTIVE}"),
            [count],
        )?;
        for (sort, install_id) in (1i64..).zip(install_ids) {
            let changed = tx.execute(
                &format!(
                    "UPDATE profile_addons SET sort = ?
                     WHERE install_id = ? AND profile_id = {ACTIVE}"
                ),
                params![sort, install_id],
            )?;
            found(changed)?;
        }
        Ok(tx.commit()?)
    }

    /// Replaces what the addon says about itself.
    pub fn set_manifest(&self, install_id: &str, manifest: &Manifest) -> Result<(), RegistryError> {
        let changed = self.db().execute(
            "UPDATE addons SET manifest_json = ? WHERE install_id = ?",
            [&to_json(manifest)?, install_id],
        )?;
        found(changed)
    }

    /// The installation with this address in the active profile, if there is one.
    pub fn find(&self, input: &AddonInput) -> Result<Option<String>, RegistryError> {
        let hash = self.hash(&to_json(&StoredInput::from(input))?);
        let db = self.db();
        let id = db.query_row(
            &format!(
                "SELECT install_id FROM addons JOIN profile_addons USING (install_id)
                 WHERE address_hash = ? AND profile_id = {ACTIVE}"
            ),
            [hash],
            |row| row.get(0),
        );
        Ok(id.optional()?)
    }

    /// Takes it out of the active profile. Its link is deleted with its last use.
    pub fn remove(&self, install_id: &str) -> Result<(), RegistryError> {
        let mut db = self.db();
        let tx = db.transaction()?;
        let changed = tx.execute(
            &format!("DELETE FROM profile_addons WHERE install_id = ? AND profile_id = {ACTIVE}"),
            [install_id],
        )?;
        found(changed)?;
        tx.execute(
            "UPDATE profiles SET pinned_meta = NULL WHERE active = 1 AND pinned_meta = ?",
            [install_id],
        )?;
        delete_unused(&tx)?;
        Ok(tx.commit()?)
    }

    /// Chooses the addon asked first for title details, or none.
    pub fn pin_meta(&self, install_id: Option<&str>) -> Result<(), RegistryError> {
        let db = self.db();
        if let Some(install_id) = install_id {
            db.query_row(
                &format!(
                    "SELECT 1 FROM profile_addons WHERE install_id = ? AND profile_id = {ACTIVE}"
                ),
                [install_id],
                |_| Ok(()),
            )
            .optional()?
            .ok_or(RegistryError::NotFound)?;
        }
        db.execute(
            "UPDATE profiles SET pinned_meta = ? WHERE active = 1",
            [install_id],
        )?;
        Ok(())
    }

    pub fn pinned_meta(&self) -> Result<Option<String>, RegistryError> {
        Ok(self.db().query_row(
            "SELECT pinned_meta FROM profiles WHERE active = 1",
            [],
            |row| row.get(0),
        )?)
    }

    pub fn filters(&self) -> Result<Filters, RegistryError> {
        let text: String = self.db().query_row(
            "SELECT filters_json FROM profiles WHERE active = 1",
            [],
            |row| row.get(0),
        )?;
        // Showing every source is better than not starting.
        Ok(serde_json::from_str(&text).unwrap_or_default())
    }

    pub fn set_filters(&self, filters: &Filters) -> Result<(), RegistryError> {
        self.db().execute(
            "UPDATE profiles SET filters_json = ? WHERE active = 1",
            [to_json(filters)?],
        )?;
        Ok(())
    }

    /// Enabled addons able to describe the title, in the order to ask them.
    pub fn meta_candidates(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Vec<InstalledAddon>, RegistryError> {
        let pinned = self.pinned_meta()?;
        let mut addons = self.list()?;
        addons.retain(|addon| addon.enabled && addon.manifest.handles("meta", kind, id));
        addons.sort_by_key(|addon| {
            let is_pinned = Some(&addon.install_id) == pinned.as_ref();
            (!is_pinned, addon.tier, addon.order)
        });
        Ok(addons)
    }

    fn db(&self) -> MutexGuard<'_, Connection> {
        self.db.lock()
    }

    /// Recognises a repeated address without storing it in readable form.
    fn hash(&self, text: &str) -> Vec<u8> {
        hash(&self.hash_key, text)
    }

    fn read_addon(&self, row: &Row<'_>) -> Result<InstalledAddon, RegistryError> {
        let input = read_input(self.secrets.as_ref(), &row.get::<_, Vec<u8>>(1)?)?;
        Ok(InstalledAddon {
            install_id: row.get(0)?,
            input,
            manifest: from_json(&row.get::<_, String>(2)?)?,
            enabled: row.get(3)?,
            tier: Tier::read(&row.get::<_, String>(4)?),
            order: row.get(5)?,
            timeout: Duration::from_millis(row.get::<_, u32>(6)?.into()),
            allow_probe: row.get(7)?,
            share_playback: row.get(8)?,
            share_library: row.get(9)?,
        })
    }
}

fn hash(key: &[u8], text: &str) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(text.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

fn read_input(secrets: &dyn SecretBox, sealed: &[u8]) -> Result<AddonInput, SecretError> {
    let plain = secrets.open(sealed)?;
    Ok(
        match serde_json::from_slice(&plain).map_err(|_| SecretError)? {
            StoredInput::Url(url) => {
                AddonInput::Url(AddonUrl::parse(&url).map_err(|_| SecretError)?)
            }
            StoredInput::Snippet(snippet) => AddonInput::Snippet(snippet),
        },
    )
}

pub(crate) fn check_timeout(timeout: Duration) -> Result<(), RegistryError> {
    if (SHORTEST_TIMEOUT..=LONGEST_TIMEOUT).contains(&timeout) {
        return Ok(());
    }
    Err(RegistryError::BadTimeout)
}

fn active_profile(db: &Connection) -> rusqlite::Result<i64> {
    db.query_row(&format!("SELECT {ACTIVE}"), [], |row| row.get(0))
}

fn delete_unused(db: &Connection) -> rusqlite::Result<usize> {
    db.execute(
        "DELETE FROM addons WHERE install_id NOT IN (SELECT install_id FROM profile_addons)",
        [],
    )
}

fn found(changed: usize) -> Result<(), RegistryError> {
    if changed == 0 {
        return Err(RegistryError::NotFound);
    }
    Ok(())
}

fn millis(time: Duration) -> i64 {
    i64::try_from(time.as_millis()).unwrap_or(i64::MAX)
}

fn to_json<T: Serialize>(value: &T) -> Result<String, RegistryError> {
    serde_json::to_string(value)
        .map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)).into())
}

fn from_json<T: for<'a> Deserialize<'a>>(text: &str) -> Result<T, RegistryError> {
    serde_json::from_str(text).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, Box::new(e))
            .into()
    })
}

#[cfg(test)]
mod tests {
    use std::fs;

    use serde_json::json;
    use tempfile::TempDir;

    use super::*;
    use crate::{input::parse_input, ranking::HdrRule};

    #[test]
    fn damaged_filters_count_as_none() {
        let dir = TempDir::new().unwrap();
        let registry = open(&dir);
        let filters = Filters {
            max_resolution: Some(1080),
            hdr: HdrRule::Only,
            ..Filters::default()
        };
        registry.set_filters(&filters).unwrap();
        assert_eq!(registry.filters().unwrap(), filters);
        for damaged in ["{", "[]", "{\"hdr\": \"sometimes\"}"] {
            registry
                .db()
                .execute("UPDATE profiles SET filters_json = ?", [damaged])
                .unwrap();
            assert_eq!(registry.filters().unwrap(), Filters::default());
        }
    }

    /// Reversible and obviously not plain text.
    struct FakeBox;
    impl SecretBox for FakeBox {
        fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError> {
            Ok(plain.iter().map(|b| b ^ 0xA5).collect())
        }
        fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError> {
            self.seal(sealed)
        }
    }

    fn open(dir: &TempDir) -> Registry {
        let db = Database::open(&dir.path().join("app.db")).unwrap();
        Registry::new(db, Arc::new(FakeBox)).unwrap()
    }

    fn manifest(prefix: &str) -> Manifest {
        Manifest::from_value(&json!({
            "id": "org.test", "name": "Test", "types": ["movie"],
            "resources": ["meta", "stream"], "idPrefixes": [prefix]
        }))
        .unwrap()
    }

    fn url(path: &str) -> AddonInput {
        parse_input(&format!("https://a.example/{path}/manifest.json")).unwrap()
    }

    fn ids(addons: &[InstalledAddon]) -> Vec<&str> {
        addons.iter().map(|a| a.install_id.as_str()).collect()
    }

    #[test]
    fn new_registry_is_empty() {
        let dir = TempDir::new().unwrap();
        assert!(open(&dir).list().unwrap().is_empty());
    }

    #[test]
    fn simultaneous_edits_keep_both_changes() {
        let dir = TempDir::new().unwrap();
        let registry = open(&dir);
        let id = registry
            .install(url("a"), manifest("tt"))
            .unwrap()
            .install_id;
        for round in 0..50 {
            let on = round % 2 == 0;
            std::thread::scope(|scope| {
                scope.spawn(|| {
                    let patch = AddonPatch {
                        enabled: Some(on),
                        ..AddonPatch::default()
                    };
                    registry.update(&id, patch).unwrap();
                });
                scope.spawn(|| {
                    let patch = AddonPatch {
                        allow_probe: Some(on),
                        ..AddonPatch::default()
                    };
                    registry.update(&id, patch).unwrap();
                });
            });
            let addon = &registry.list().unwrap()[0];
            assert_eq!(
                (addon.enabled, addon.allow_probe),
                (on, on),
                "round {round}"
            );
        }
    }

    #[test]
    fn install_survives_reopen() {
        let dir = TempDir::new().unwrap();
        let installed = open(&dir).install(url("SECRET"), manifest("tt")).unwrap();
        let snippet = parse_input(r#"{"manifest":{"id":"s"},"responses":{"/a.json":1}}"#).unwrap();
        let second = open(&dir).install(snippet, manifest("tt")).unwrap();
        let listed = open(&dir).list().unwrap();
        assert_eq!(listed, [installed.clone(), second]);
        assert!(installed.enabled && installed.allow_probe);
        assert_eq!(installed.tier, Tier::Primary);
        assert_eq!(installed.timeout, Duration::from_secs(3));
        assert!(!installed.share_playback && !installed.share_library);
    }

    #[test]
    fn changing_tier_sets_default_timeout() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let id = r.install(url("a"), manifest("tt")).unwrap().install_id;
        let timeout = || r.list().unwrap()[0].timeout.as_millis();
        let tier = |tier, timeout| AddonPatch {
            tier: Some(tier),
            timeout,
            ..AddonPatch::default()
        };
        r.update(&id, tier(Tier::Backup, None)).unwrap();
        assert_eq!(timeout(), 5000);
        r.update(&id, tier(Tier::Primary, Some(Duration::from_millis(4000))))
            .unwrap();
        assert_eq!(timeout(), 4000);
        r.update(&id, tier(Tier::Primary, None)).unwrap();
        assert_eq!(timeout(), 4000, "an unchanged tier keeps a custom timeout");
        for bad in [2900, 5100] {
            let patch = AddonPatch {
                timeout: Some(Duration::from_millis(bad)),
                ..AddonPatch::default()
            };
            assert!(matches!(
                r.update(&id, patch),
                Err(RegistryError::BadTimeout)
            ));
        }
    }

    #[test]
    fn update_changes_only_given_fields() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let before = r.install(url("a"), manifest("tt")).unwrap();
        let patch = AddonPatch {
            enabled: Some(false),
            share_playback: Some(true),
            ..AddonPatch::default()
        };
        r.update(&before.install_id, patch).unwrap();
        let want = InstalledAddon {
            enabled: false,
            share_playback: true,
            ..before
        };
        assert_eq!(r.list().unwrap(), [want]);
        assert!(matches!(
            r.update("nope", AddonPatch::default()),
            Err(RegistryError::NotFound)
        ));
    }

    #[test]
    fn same_address_twice_is_rejected() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let id = r.install(url("a"), manifest("tt")).unwrap().install_id;
        match open(&dir).install(url("a"), manifest("tt")) {
            Err(RegistryError::AlreadyInstalled(existing)) => assert_eq!(existing, id),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn same_addon_different_settings_are_separate() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let a = r.install(url("a"), manifest("tt")).unwrap();
        let b = r.install(url("b"), manifest("tt")).unwrap();
        r.remove(&a.install_id).unwrap();
        assert_eq!(r.list().unwrap(), [b]);
        assert!(matches!(
            r.remove(&a.install_id),
            Err(RegistryError::NotFound)
        ));
        r.install(url("a"), manifest("tt")).unwrap();
    }

    #[test]
    fn configuration_required_is_rejected() {
        let dir = TempDir::new().unwrap();
        let mut m = manifest("tt");
        m.behavior_hints.configuration_required = true;
        assert!(matches!(
            open(&dir).install(url("a"), m),
            Err(RegistryError::NeedsConfiguration)
        ));
    }

    #[test]
    fn database_file_has_no_address() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        r.install(url("SECRET"), manifest("tt")).unwrap();
        for file in fs::read_dir(dir.path()).unwrap() {
            let bytes = fs::read(file.unwrap().path()).unwrap();
            let text = String::from_utf8_lossy(&bytes);
            assert!(!text.contains("SECRET") && !text.contains("a.example"));
        }
    }

    #[test]
    fn reorder_changes_listing() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let a = r.install(url("a"), manifest("tt")).unwrap().install_id;
        let b = r.install(url("b"), manifest("tt")).unwrap().install_id;
        r.reorder(&[b.clone(), a.clone()]).unwrap();
        assert_eq!(ids(&r.list().unwrap()), [b.as_str(), a.as_str()]);
        assert!(matches!(
            r.reorder(&[a.clone(), "nope".into()]),
            Err(RegistryError::NotFound)
        ));
        assert_eq!(
            ids(&r.list().unwrap()),
            [b.as_str(), a.as_str()],
            "all or nothing"
        );
    }

    #[test]
    fn pinned_meta_comes_first_when_it_matches() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let other = r.install(url("a"), manifest("")).unwrap().install_id;
        let pinned = r.install(url("b"), manifest("tt")).unwrap().install_id;
        let off = r.install(url("c"), manifest("tt")).unwrap().install_id;
        let patch = AddonPatch {
            enabled: Some(false),
            ..AddonPatch::default()
        };
        r.update(&off, patch).unwrap();
        r.pin_meta(Some(&pinned)).unwrap();
        let found = r.meta_candidates("movie", "tt1").unwrap();
        assert_eq!(ids(&found), [pinned.as_str(), other.as_str()]);
        let found = r.meta_candidates("movie", "kitsu:1").unwrap();
        assert_eq!(ids(&found), [other.as_str()]);
        assert!(matches!(
            r.pin_meta(Some("nope")),
            Err(RegistryError::NotFound)
        ));
    }

    #[test]
    fn removing_pinned_addon_clears_pin() {
        let dir = TempDir::new().unwrap();
        let r = open(&dir);
        let id = r.install(url("a"), manifest("tt")).unwrap().install_id;
        r.pin_meta(Some(&id)).unwrap();
        assert_eq!(r.pinned_meta().unwrap(), Some(id.clone()));
        r.remove(&id).unwrap();
        assert_eq!(r.pinned_meta().unwrap(), None);
    }
}
