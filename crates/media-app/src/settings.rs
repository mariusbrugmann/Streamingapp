//! What the user set for the whole app.

use media_core::database::Database;

use crate::{
    TorrentControl,
    api::{AppError, ErrorCode, Settings},
};

const NAME: &str = "settings";

/// Anything unreadable counts as never set, so that nobody shares torrents by accident.
pub fn load(database: &Database) -> Result<Settings, AppError> {
    let saved = database.setting(NAME)?;
    let saved = saved.and_then(|text| serde_json::from_str(&text).ok());
    Ok(saved
        .filter(|settings| check(settings).is_ok())
        .unwrap_or_default())
}

pub fn save(database: &Database, settings: &Settings) -> Result<(), AppError> {
    check(settings)?;
    let text = serde_json::to_string(settings)
        .map_err(|_| AppError::new(ErrorCode::Internal, "The settings could not be saved."))?;
    Ok(database.set_setting(NAME, &text)?)
}

fn check(settings: &Settings) -> Result<(), AppError> {
    let invalid = |message: &str| Err(AppError::new(ErrorCode::InvalidValue, message));
    let torrents = &settings.torrents;
    let upload = torrents.upload_limit_kb;
    if upload.is_some_and(|kb| !(64..=100_000).contains(&kb)) {
        return invalid("The upload limit must be from 64 to 100000 kB/s.");
    }
    if !(1..=500).contains(&torrents.disk_limit_gb) {
        return invalid("The disk space must be from 1 to 500 GB.");
    }
    Ok(())
}

pub fn limit(torrents: &dyn TorrentControl, settings: &Settings) {
    let limits = &settings.torrents;
    torrents.set_limits(limits.upload_limit_kb, limits.disk_limit_gb);
}
