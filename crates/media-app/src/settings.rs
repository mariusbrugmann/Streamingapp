//! What the user set for the whole app.

use media_core::{database::Database, language::code};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{
    TorrentControl,
    api::{AppError, ErrorCode, LanguageSettings, Settings, TorrentSettings, TorrentUse},
};

const NAME: &str = "settings";
const MOST_LANGUAGES: usize = 10;
/// Counts up when torrents do something that the user was not told before. An answer to an
/// earlier notice is asked for again.
const NOTICE: u64 = 2;

/// A part that is unreadable counts as never set, so that nobody shares torrents by
/// accident. The other parts are kept.
pub fn load(database: &Database) -> Result<Settings, AppError> {
    let saved = database.setting(NAME)?;
    let saved: Value = saved
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default();
    let languages = match saved.get("languages") {
        Some(_) => part(&saved, "languages").and_then(|l| check_languages(l).ok()),
        None => Some(remembered_languages(database)?),
    };
    Ok(Settings {
        playback: part(&saved, "playback").unwrap_or_default(),
        languages: languages.unwrap_or_default(),
        subtitle_style: part(&saved, "subtitleStyle").unwrap_or_default(),
        torrents: part(&saved, "torrents")
            .filter(|torrents| check_torrents(torrents).is_ok())
            .map(|torrents| match torrents.use_torrents {
                TorrentUse::On if saved["torrents"]["acceptedNotice"].as_u64() != Some(NOTICE) => {
                    TorrentSettings {
                        use_torrents: TorrentUse::Ask,
                        ..torrents
                    }
                }
                _ => torrents,
            })
            .unwrap_or_default(),
        open_stremio_links: part(&saved, "openStremioLinks").unwrap_or_default(),
        look_for_updates: part(&saved, "lookForUpdates").unwrap_or(true),
    })
}

fn part<T: DeserializeOwned>(saved: &Value, name: &str) -> Option<T> {
    T::deserialize(saved.get(name)?).ok()
}

/// Earlier versions remembered the last choices made in the player.
fn remembered_languages(database: &Database) -> Result<LanguageSettings, AppError> {
    let read = |name| -> Result<Vec<String>, AppError> {
        let language = database.setting(name)?.and_then(|text| code(&text));
        Ok(language.into_iter().collect())
    };
    let subtitles = database.setting("subtitle_language")?;
    Ok(LanguageSettings {
        audio: read("audio_language")?,
        show_subtitles: subtitles.as_deref() != Some("off"),
        subtitles: read("subtitle_language")?,
    })
}

/// They must have been checked.
pub fn save(database: &Database, settings: &Settings) -> Result<(), AppError> {
    let mut saved = serde_json::to_value(settings)
        .map_err(|_| AppError::new(ErrorCode::Internal, "The settings could not be saved."))?;
    if settings.torrents.use_torrents == TorrentUse::On {
        saved["torrents"]["acceptedNotice"] = NOTICE.into();
    }
    Ok(database.set_setting(NAME, &saved.to_string())?)
}

/// Writes languages in one way, and refuses what cannot be.
pub fn check(mut settings: Settings) -> Result<Settings, AppError> {
    check_torrents(&settings.torrents)?;
    settings.languages = check_languages(settings.languages)?;
    Ok(settings)
}

fn check_torrents(torrents: &TorrentSettings) -> Result<(), AppError> {
    let upload = torrents.upload_limit_kb;
    if upload.is_some_and(|kb| !(64..=100_000).contains(&kb)) {
        return Err(invalid("The upload limit must be from 64 to 100000 kB/s."));
    }
    if !(1..=500).contains(&torrents.disk_limit_gb) {
        return Err(invalid("The disk space must be from 1 to 500 GB."));
    }
    Ok(())
}

fn check_languages(languages: LanguageSettings) -> Result<LanguageSettings, AppError> {
    Ok(LanguageSettings {
        audio: known(&languages.audio)?,
        subtitles: known(&languages.subtitles)?,
        ..languages
    })
}

fn known(list: &[String]) -> Result<Vec<String>, AppError> {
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
