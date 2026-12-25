//! Switching between addon setups, and moving them to another computer.

use media_core::{profile_file, registry::RegistryError};

use crate::{
    App,
    api::{AppError, AppEvent, Command, Filters, ImportedAddon, Reply},
    downloads, lock,
    text::clean,
};

impl App {
    /// Handles the commands about profiles.
    pub(crate) fn change_profiles(&self, command: Command) -> Result<Reply, AppError> {
        let registry = &self.addons.registry;
        // Held to the end, so that two changes apply in the order they were saved.
        let _changing = lock(&self.changing_profile);
        match command {
            Command::CreateProfile { name } => {
                registry.create_profile(&name)?;
            }
            Command::DuplicateProfile { profile_id, name } => {
                registry.duplicate_profile(number(&profile_id)?, &name)?;
            }
            Command::SwitchProfile { profile_id } => {
                registry.switch_profile(number(&profile_id)?)?;
            }
            Command::DeleteProfile { profile_id } => {
                registry.delete_profile(number(&profile_id)?)?;
            }
            Command::ImportProfile { text, name } => {
                let mut profile = profile_file::read(&text)?;
                profile.name = name;
                // Nobody could have saved these here.
                profile.filters = Filters::from(profile.filters).check().unwrap_or_default();
                registry.add_profile(profile)?;
            }
            Command::RenameProfile { profile_id, name } => {
                registry.rename_profile(number(&profile_id)?, &name)?;
                self.addons.profiles_changed()?;
                return Ok(Reply::Done);
            }
            Command::ForgetMissing { addon_id } => {
                registry.forget_missing(&addon_id)?;
                self.addons.profiles_changed()?;
                return Ok(Reply::Done);
            }
            Command::ExportProfile {
                profile_id,
                with_links,
            } => return self.export_profile(number(&profile_id)?, with_links),
            _ => unreachable!("dispatch sends only the commands above"),
        }
        self.addons.changed()?;
        let filters = self.addons.filters()?;
        self.sessions.set_filters(&filters);
        let filters = filters.into();
        (self.emit)(AppEvent::FiltersChanged { filters });
        Ok(Reply::Done)
    }

    fn export_profile(&self, id: i64, with_links: bool) -> Result<Reply, AppError> {
        let (name, text) = self.addons.registry.export_profile(id, with_links)?;
        let folder = self.downloads.as_deref();
        let name = downloads::save(folder, &name, "profile.json", &text)?;
        Ok(Reply::SavedFile { name })
    }
}

/// What a file holds, without saving anything.
pub fn inspect(text: &str) -> Result<Reply, AppError> {
    let profile = profile_file::read(text)?;
    let item = |name: &str, included| ImportedAddon {
        name: clean(name, 200),
        included,
    };
    let included = profile.addons.iter().map(|(_, m, _)| item(&m.name, true));
    let missing = profile.missing.iter().map(|m| item(&m.name, false));
    Ok(Reply::ImportPreview {
        addons: included.chain(missing).collect(),
        name: profile.name,
    })
}

fn number(profile_id: &str) -> Result<i64, RegistryError> {
    let number = profile_id.parse();
    number.map_err(|_| RegistryError::NoSuchProfile)
}
