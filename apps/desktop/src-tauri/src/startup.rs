//! Decisions that need no window.

use media_app::api::{AppError, ErrorCode};
use media_core::database::DatabaseError;
use url::Url;

/// Whether the browser may be asked to open this. Other addresses could start programs.
pub fn is_web_address(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
}

/// Whether the interface may go to this address: only its own pages.
pub fn is_own_page(url: &Url) -> bool {
    is_web_address(url) && url.host_str() == Some("tauri.localhost")
}

#[derive(Debug, thiserror::Error)]
pub enum StartupError {
    #[error("The folder for the app's data could not be created.")]
    Folder,
    #[error("The video player could not start. Install the app again.")]
    Player,
    #[error(transparent)]
    Data(#[from] DatabaseError),
}

impl From<StartupError> for AppError {
    fn from(error: StartupError) -> AppError {
        match error {
            StartupError::Data(error) => error.into(),
            StartupError::Folder => AppError::new(ErrorCode::Storage, error.to_string()),
            StartupError::Player => AppError::new(ErrorCode::Internal, error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use media_core::database::Database;

    use super::*;

    #[test]
    fn web_addresses_only() {
        for (address, allowed) in [
            ("https://addon.example/configure", true),
            ("http://192.168.1.20:7000/configure", true),
            ("file:///C:/Windows/System32/calc.exe", false),
            ("ms-settings:privacy", false),
            ("javascript:alert(1)", false),
            ("stremio://addon.example/manifest.json", false),
        ] {
            let url = Url::parse(address).unwrap();
            assert_eq!(is_web_address(&url), allowed, "{address}");
        }
    }

    #[test]
    fn the_window_stays_on_the_interface() {
        for (address, allowed) in [
            ("http://tauri.localhost/", true),
            ("http://tauri.localhost/#/player", true),
            ("https://tauri.localhost.example/", false),
            ("https://addon.example/", false),
            ("file:///C:/film.mkv", false),
            ("data:text/html,x", false),
        ] {
            let url = Url::parse(address).unwrap();
            assert_eq!(is_own_page(&url), allowed, "{address}");
        }
    }

    #[test]
    fn startup_errors_are_sentences() {
        let nowhere = Path::new("/nowhere/at all/app.db");
        let broken = Database::open(nowhere).err().unwrap();
        for error in [
            StartupError::Folder,
            StartupError::Player,
            StartupError::Data(DatabaseError::Newer),
            StartupError::Data(broken),
        ] {
            let AppError { code, message, .. } = error.into();
            assert!(matches!(code, ErrorCode::Storage | ErrorCode::Internal));
            assert!(message.starts_with(char::is_uppercase) && message.ends_with('.'));
            assert!(!message.contains(['\n', ':', '\\', '/']), "{message}");
        }
    }
}
