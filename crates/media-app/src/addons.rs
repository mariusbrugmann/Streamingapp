//! Installing, changing and removing addons.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use media_core::{
    input::{AddonInput, parse_input},
    manifest::Manifest,
    ranking::Filters,
    registry::{AddonPatch, InstalledAddon, Registry, RegistryError},
    transport::{HttpTransport, SnippetTransport, Transport, TransportError},
};
use url::Url;

use crate::{
    Emit,
    api::{
        AddonChange, AddonItem, AppError, AppEvent, CatalogInfo, ConfigTarget, ErrorCode, Health,
        Inspection, ProfileItem, Reply, Warning,
    },
    era::Era,
    lock,
    text::{clean, image, is_clean},
};

pub struct Addons {
    pub registry: Registry,
    client: reqwest::Client,
    open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
    emit: Emit,
    era: Arc<Era>,
    /// What the last refresh found. Addons that are not listed are fine.
    health: Mutex<HashMap<String, Health>>,
    /// Held while reading and sending the list, so that an older one never comes last.
    sending: Mutex<()>,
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
            health: Mutex::default(),
            sending: Mutex::default(),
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

    pub async fn inspect(&self, text: &str) -> Result<Reply, AppError> {
        let input = parse_input(text)?;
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

    pub async fn install(&self, text: &str) -> Result<Reply, AppError> {
        let input = parse_input(text)?;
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
    }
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
