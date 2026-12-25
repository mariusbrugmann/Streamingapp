//! What the user set for the whole app.

use media_core::{database::Database, language::code};

use crate::{
    TorrentControl,
    api::{AppError, ErrorCode, Settings},
};

const NAME: &str = "settings";
const MOST_LANGUAGES: usize = 10;

/// Anything unreadable counts as never set, so that nobody shares torrents by accident.
pub fn load(database: &Database) -> Result<Settings, AppError> {
    let saved = database.setting(NAME)?;
    let saved = saved.and_then(|text| serde_json::from_str(&text).ok());
    Ok(saved
        .and_then(|settings| check(settings).ok())
        .unwrap_or_default())
}

/// They must have been checked.
pub fn save(database: &Database, settings: &Settings) -> Result<(), AppError> {
    let text = serde_json::to_string(settings)
        .map_err(|_| AppError::new(ErrorCode::Internal, "The settings could not be saved."))?;
    Ok(database.set_setting(NAME, &text)?)
}

/// Writes languages in one way, and refuses what cannot be.
pub fn check(mut settings: Settings) -> Result<Settings, AppError> {
    let torrents = &settings.torrents;
    let upload = torrents.upload_limit_kb;
    if upload.is_some_and(|kb| !(64..=100_000).contains(&kb)) {
        return Err(invalid("The upload limit must be from 64 to 100000 kB/s."));
    }
    if !(1..=500).contains(&torrents.disk_limit_gb) {
        return Err(invalid("The disk space must be from 1 to 500 GB."));
    }
    let languages = &mut settings.languages;
    for list in [&mut languages.audio, &mut languages.subtitles] {
        *list = check_languages(list)?;
    }
    Ok(settings)
}

fn check_languages(list: &[String]) -> Result<Vec<String>, AppError> {
    let mut known: Vec<String> = Vec::new();
    for text in list {
        let language = code(text).ok_or_else(|| invalid("One of the languages is not known."))?;
        if !known.contains(&language) {
            known.push(language);
        }
    }
    if known.len() > MOST_LANGUAGES {
        return Err(invalid("Choose at most 10 languages."));
    }
    Ok(known)
}

fn invalid(message: &str) -> AppError {
    AppError::new(ErrorCode::InvalidValue, message)
}

pub fn limit(torrents: &dyn TorrentControl, settings: &Settings) {
    let limits = &settings.torrents;
    torrents.set_limits(limits.upload_limit_kb, limits.disk_limit_gb);
}
