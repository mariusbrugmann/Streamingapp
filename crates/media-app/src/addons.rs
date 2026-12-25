//! Installing, changing and removing addons.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use media_core::{
    addon_list::{self, ListedAddon},
    input::{AddonInput, parse_input},
    manifest::Manifest,
    ranking::Filters,
    registry::{AddonPatch, InstalledAddon, Registry, RegistryError},
    transport::{HttpTransport, Request, SnippetTransport, Transport, TransportError},
};
use tokio::sync::Notify;
use url::Url;

use crate::{
    Emit,
    api::{
        AddonChange, AddonItem, AddonListInfo, AddonTarget, AppError, AppEvent, CatalogInfo,
        ConfigTarget, ErrorCode, Health, Inspection, ListedItem, ProfileItem, Reply, Warning,
    },
    era::Era,
    lock,
    text::{clean, image, is_clean},
};

const LIST_TIMEOUT: Duration = Duration::from_secs(10);
/// How many lists stay known, so that something in them can still be installed.
const LISTS: usize = 4;

/// A list that an addon supplied. Its addresses can hold private keys, so they stay here.
struct List {
    id: String,
    from: String,
    addons: Vec<ListedAddon>,
}

pub struct Addons {
    pub registry: Registry,
    client: reqwest::Client,
    open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
    emit: Emit,
    era: Arc<Era>,
    /// Wakes whoever reads their lists.
    pub changes: Arc<Notify>,
    /// What the last refresh found. Addons that are not listed are fine.
    health: Mutex<HashMap<String, Health>>,
    /// Held while reading and sending the list, so that an older one never comes last.
    sending: Mutex<()>,
    /// The newest last.
    lists: Mutex<VecDeque<List>>,
    lists_so_far: AtomicU64,
}

impl Addons {
    pub fn new(
        registry: Registry,
        client: reqwest::Client,
        open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
        emit: Emit,
        era: Arc<Era>,
    ) -> Addons {
        Addons {
            registry,
            client,
            open_in_browser,
            emit,
            era,
            changes: Arc::default(),
            health: Mutex::default(),
            sending: Mutex::default(),
            lists: Mutex::default(),
            lists_so_far: AtomicU64::default(),
        }
    }

    pub fn items(&self) -> Result<Vec<AddonItem>, AppError> {
        let pinned = self.registry.pinned_meta()?;
        let health = lock(&self.health);
        let addons = self.registry.list()?;
        Ok(addons
            .iter()
            .map(|addon| {
                let id = &addon.install_id;
                let health = health.get(id).copied().unwrap_or(Health::Ok);
                item(addon, health, pinned.as_ref() == Some(id))
            })
            .collect())
    }

    /// Enabled addons, in the order the user gave them.
    pub fn enabled(&self) -> Result<Vec<InstalledAddon>, AppError> {
        let mut addons = self.registry.list()?;
        addons.retain(|addon| addon.enabled);
        Ok(addons)
    }

    pub fn profiles(&self) -> Result<Vec<ProfileItem>, AppError> {
        let profiles = self.registry.profiles()?;
        Ok(profiles.into_iter().map(Into::into).collect())
    }

    pub fn filters(&self) -> Result<Filters, AppError> {
        Ok(self.registry.filters()?)
    }

    pub fn set_filters(&self, filters: &Filters) -> Result<(), AppError> {
        Ok(self.registry.set_filters(filters)?)
    }

    /// Everything that can be browsed.
    pub fn catalogs(&self) -> Result<Vec<CatalogInfo>, AppError> {
        let addons = self.enabled()?;
        let all = addons.iter().flat_map(|addon| {
            let browsable = addon
                .manifest
                .catalogs
                .iter()
                .filter(|c| c.can_browse() && is_clean(&c.kind));
            browsable.map(|catalog| CatalogInfo {
                install_id: addon.install_id.clone(),
                addon_name: clean(&addon.manifest.name, 200),
                name: clean(&catalog.name, 200),
                kind: catalog.kind.clone(),
                id: catalog.id.clone(),
                genres: catalog
                    .genres()
                    .iter()
                    .filter(|g| is_clean(g))
                    .cloned()
                    .collect(),
                needs_genre: catalog.needs_genre(),
                can_skip: catalog.can_skip(),
            })
        });
        Ok(all.collect())
    }

    /// The addons able to describe a title, in the order to ask them.
    pub fn for_details(&self, kind: &str, id: &str) -> Result<Vec<InstalledAddon>, AppError> {
        Ok(self.registry.meta_candidates(kind, id)?)
    }

    /// One of the lists of addons that an addon supplies.
    pub async fn list(&self, install_id: &str, kind: &str, id: &str) -> Result<Reply, AppError> {
        let addon = self.find(install_id)?;
        let offered = &addon.manifest.addon_catalogs;
        if !offered.iter().any(|c| c.kind == kind && c.id == id) {
            let message = "This addon no longer has that list.";
            return Err(AppError::new(ErrorCode::NotFound, message));
        }
        let since = self.era.now();
        let transport = self.transport(&addon.input);
        let request = Request::new("addon_catalog", kind, id);
        let answer = tokio::time::timeout(LIST_TIMEOUT, transport.get(&request)).await;
        let addons = addon_list::parse(&answer.map_err(|_| TransportError::Timeout)??.body);

        let mut items = Vec::with_capacity(addons.len());
        for ListedAddon { address, manifest } in &addons {
            let input = AddonInput::Url(address.clone());
            items.push(ListedItem {
                name: clean(&manifest.name, 200),
                version: clean(&manifest.version, 50),
                description: clean(&manifest.description, 5000),
                display_url: address.redacted(),
                resources: resources(manifest),
                types: types(manifest),
                warnings: warnings(&input, manifest),
                installed_as: self.registry.find(&input)?,
            });
        }
        let list_id = self
            .lists_so_far
            .fetch_add(1, Ordering::Relaxed)
            .to_string();
        let _held = self.era.hold(since)?;
        let mut lists = lock(&self.lists);
        lists.push_back(List {
            id: list_id.clone(),
            from: install_id.to_owned(),
            addons,
        });
        if lists.len() > LISTS {
            lists.pop_front();
        }
        Ok(Reply::AddonList { list_id, items })
    }

    pub fn forget_lists(&self) {
        lock(&self.lists).clear();
    }

    fn listed(&self, list_id: &str, index: u32) -> Result<AddonInput, AppError> {
        let lists = lock(&self.lists);
        let addon = lists
            .iter()
            .find(|list| list.id == list_id)
            .and_then(|list| list.addons.get(usize::try_from(index).ok()?))
            .ok_or_else(|| AppError::new(ErrorCode::NotFound, "Open the list again."))?;
        Ok(AddonInput::Url(addon.address.clone()))
    }

    fn input(&self, target: &AddonTarget) -> Result<AddonInput, AppError> {
        match target {
            AddonTarget::Text { text } => Ok(parse_input(text)?),
            AddonTarget::Listed { list_id, index } => self.listed(list_id, *index),
        }
    }

    pub async fn inspect(&self, target: AddonTarget) -> Result<Reply, AppError> {
        let input = self.input(&target)?;
        let manifest = self.transport(&input).manifest().await?;
        Ok(Reply::Inspection {
            inspection: Inspection {
                name: clean(&manifest.name, 200),
                version: clean(&manifest.version, 50),
                description: clean(&manifest.description, 5000),
                logo: manifest.logo.as_deref().and_then(image),
                display_url: display_url(&input),
                resources: resources(&manifest),
                types: types(&manifest),
                warnings: warnings(&input, &manifest),
                needs_configuration: manifest.behavior_hints.configuration_required,
                installed_as: self.registry.find(&input)?,
            },
        })
    }

    pub async fn install(&self, target: AddonTarget) -> Result<Reply, AppError> {
        let input = self.input(&target)?;
        if self.registry.find(&input)?.is_some() {
            // Said even when the addon cannot be reached right now.
            return Err(RegistryError::AlreadyInstalled(String::new()).into());
        }
        // Both can change while the addon answers.
        let (since, profile) = (self.era.now(), self.registry.active_profile()?);
        let manifest = self.transport(&input).manifest().await?;
        let addon = {
            let _held = self.era.hold(since)?;
            self.registry.install_in(profile, input, manifest)?
        };
        self.changed()?;
        // It is not in the list if another profile is in use by now.
        self.reply(&addon.install_id).or_else(|_| {
            let addon = item(&addon, Health::Ok, false);
            Ok(Reply::Addon { addon })
        })
    }

    pub fn update(&self, install_id: &str, patch: AddonChange) -> Result<Reply, AppError> {
        self.registry.update(
            install_id,
            AddonPatch {
                enabled: patch.enabled,
                tier: patch.tier.map(Into::into),
                timeout: patch.timeout_ms.map(|ms| Duration::from_millis(ms.into())),
                allow_probe: patch.allow_probe,
                share_playback: patch.share_playback,
                share_library: patch.share_library,
            },
        )?;
        // Whoever changes an addon has seen what it now offers.
        let mut health = lock(&self.health);
        if health.get(install_id) == Some(&Health::Changed) {
            health.remove(install_id);
        }
        drop(health);
        self.changed()?;
        self.reply(install_id)
    }

    pub fn reorder(&self, install_ids: &[String]) -> Result<Reply, AppError> {
        self.registry.reorder(install_ids)?;
        self.changed()?;
        Ok(Reply::Done)
    }

    pub fn pin_meta(&self, install_id: Option<&str>) -> Result<Reply, AppError> {
        self.registry.pin_meta(install_id)?;
        self.changed()?;
        Ok(Reply::Done)
    }

    pub fn open_configuration(&self, target: ConfigTarget) -> Result<Reply, AppError> {
        let input = match target {
            ConfigTarget::Installed { install_id } => self.find(&install_id)?.input,
            ConfigTarget::Text { text } => parse_input(&text)?,
            ConfigTarget::Listed { list_id, index } => self.listed(&list_id, index)?,
        };
        let AddonInput::Url(address) = input else {
            return Err(AppError::new(
                ErrorCode::InvalidValue,
                "A pasted addon has no settings page.",
            ));
        };
        (self.open_in_browser)(&address.configure_url());
        Ok(Reply::Done)
    }

    /// Asks the addon again what it offers. When it does not answer, everything is kept.
    pub async fn refresh(&self, install_id: &str) -> Result<Reply, AppError> {
        let addon = self.find(install_id)?;
        let old = &addon.manifest;
        let health = match self.transport(&addon.input).manifest().await {
            Ok(new) if new.behavior_hints.configuration_required => Health::NeedsConfiguration,
            Ok(new) => {
                self.registry.set_manifest(install_id, &new)?;
                let unseen = lock(&self.health).get(install_id) == Some(&Health::Changed);
                let same = new.resources == old.resources
                    && new.types == old.types
                    && new.behavior_hints == old.behavior_hints;
                if unseen || !same {
                    Health::Changed
                } else {
                    Health::Ok
                }
            }
            Err(_) => Health::Unreachable,
        };
        lock(&self.health).insert(install_id.to_owned(), health);
        self.changed()?;
        self.reply(install_id)
    }

    pub fn remove(&self, install_id: &str) -> Result<Reply, AppError> {
        self.registry.remove(install_id)?;
        lock(&self.health).remove(install_id);
        lock(&self.lists).retain(|list| list.from != install_id);
        self.changed()?;
        Ok(Reply::Done)
    }

    pub fn find(&self, install_id: &str) -> Result<InstalledAddon, AppError> {
        let addons = self.registry.list()?;
        let found = addons.into_iter().find(|a| a.install_id == install_id);
        Ok(found.ok_or(RegistryError::NotFound)?)
    }

    fn reply(&self, install_id: &str) -> Result<Reply, AppError> {
        let items = self.items()?;
        let addon = items.into_iter().find(|a| a.install_id == install_id);
        let addon = addon.ok_or(RegistryError::NotFound)?;
        Ok(Reply::Addon { addon })
    }

    /// Profiles say how many addons they have, so they change with them.
    pub fn changed(&self) -> Result<(), AppError> {
        let _sending = lock(&self.sending);
        self.send_profiles()?;
        (self.emit)(AppEvent::AddonsChanged {
            addons: self.items()?,
            catalogs: self.catalogs()?,
        });
        self.changes.notify_one();
        Ok(())
    }

    pub fn profiles_changed(&self) -> Result<(), AppError> {
        let _sending = lock(&self.sending);
        self.send_profiles()
    }

    fn send_profiles(&self) -> Result<(), AppError> {
        let profiles = self.profiles()?;
        (self.emit)(AppEvent::ProfilesChanged { profiles });
        Ok(())
    }

    pub fn transport(&self, input: &AddonInput) -> Arc<dyn Transport> {
        match input {
            AddonInput::Url(url) => Arc::new(HttpTransport::new(self.client.clone(), url.clone())),
            AddonInput::Snippet(snippet) => Arc::new(SnippetTransport::new(snippet.clone())),
        }
    }
}

fn item(addon: &InstalledAddon, health: Health, pinned_for_meta: bool) -> AddonItem {
    let manifest = &addon.manifest;
    AddonItem {
        install_id: addon.install_id.clone(),
        name: clean(&manifest.name, 200),
        version: clean(&manifest.version, 50),
        description: clean(&manifest.description, 5000),
        logo: manifest.logo.as_deref().and_then(image),
        display_url: display_url(&addon.input),
        resources: resources(manifest),
        types: types(manifest),
        enabled: addon.enabled,
        tier: addon.tier.into(),
        order: addon.order,
        pinned_for_meta,
        configurable: manifest.behavior_hints.configurable
            && matches!(addon.input, AddonInput::Url(_)),
        warnings: warnings(&addon.input, manifest),
        health,
        timeout_ms: u32::try_from(addon.timeout.as_millis()).unwrap_or(u32::MAX),
        allow_probe: addon.allow_probe,
        share_playback: addon.share_playback,
        share_library: addon.share_library,
        lists: lists(manifest),
    }
}

/// Those that can be asked for, each once.
fn lists(manifest: &Manifest) -> Vec<AddonListInfo> {
    let mut seen = HashSet::new();
    let found = manifest
        .addon_catalogs
        .iter()
        .filter(|list| is_clean(&list.kind) && seen.insert((&list.kind, &list.id)));
    let info = found.map(|list| AddonListInfo {
        kind: list.kind.clone(),
        id: list.id.clone(),
        name: clean(&list.name, 200),
    });
    info.collect()
}

fn display_url(input: &AddonInput) -> Option<String> {
    match input {
        AddonInput::Url(url) => Some(url.redacted()),
        AddonInput::Snippet(_) => None,
    }
}

fn resources(manifest: &Manifest) -> Vec<String> {
    manifest
        .resources
        .iter()
        .map(|resource| clean(&resource.name, 50))
        .collect()
}

fn types(manifest: &Manifest) -> Vec<String> {
    manifest.types.iter().map(|kind| clean(kind, 50)).collect()
}

fn warnings(input: &AddonInput, manifest: &Manifest) -> Vec<Warning> {
    let insecure = matches!(input, AddonInput::Url(url) if url.is_insecure());
    [
        (manifest.behavior_hints.adult, Warning::Adult),
        (manifest.behavior_hints.p2p, Warning::P2p),
        (insecure, Warning::Insecure),
    ]
    .into_iter()
    .filter_map(|(applies, warning)| applies.then_some(warning))
    .collect()
}

impl From<TransportError> for AppError {
    fn from(error: TransportError) -> AppError {
        let code = match error {
            TransportError::Timeout | TransportError::Status(_) | TransportError::Connection => {
                ErrorCode::Unreachable
            }
            TransportError::TooLarge
            | TransportError::BadResponse
            | TransportError::NotAManifest(_) => ErrorCode::NotAManifest,
        };
        AppError::new(code, error.to_string())
    }
}
