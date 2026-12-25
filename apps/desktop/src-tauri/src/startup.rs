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

/// The only site whose pages may ask to be opened: its player is part of the interface.
pub fn is_youtube(url: &Url) -> bool {
    let host = url.host_str();
    url.scheme() == "https"
        && host.is_some_and(|h| ["youtube.com", "www.youtube.com", "youtu.be"].contains(&h))
}

/// The link that Windows passed on, among everything the app was started with.
pub fn link_in(arguments: &[String]) -> Option<&str> {
    let mut arguments = arguments.iter().map(String::as_str);
    arguments.find(|argument| argument.starts_with("stremio://"))
}

/// Whether the uninstaller started the app, only to undo what it set in Windows.
pub fn asks_to_give_links_back(arguments: &[String]) -> bool {
    matches!(arguments, [_, only] if only == "--give-links-back")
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
    fn only_youtube_itself_is_youtube() {
        for (address, is) in [
            ("https://www.youtube.com/watch?v=aaaaaaaaaaa", true),
            ("https://youtube.com/", true),
            ("https://youtu.be/aaaaaaaaaaa", true),
            ("http://www.youtube.com/", false),
            ("https://youtube.com.evil.example/", false),
            ("https://evil.example/youtube.com", false),
            ("https://notyoutube.com/", false),
        ] {
            let url = Url::parse(address).unwrap();
            assert_eq!(is_youtube(&url), is, "{address}");
            assert!(!is_own_page(&url), "{address}");
        }
    }

    #[test]
    fn finds_the_link_it_was_started_with() {
        let link_in = |arguments: &[&str]| {
            let all: Vec<_> = arguments.iter().map(|a| (*a).to_owned()).collect();
            link_in(&all).map(str::to_owned)
        };
        let link = "stremio://addon.example/manifest.json";
        let found = link_in(&["app.exe", "--x", link, "stremio://b"]);
        assert_eq!(found.as_deref(), Some(link));
        assert_eq!(link_in(&["app.exe", "https://addon.example/"]), None);
    }

    #[test]
    fn only_the_uninstaller_gives_links_back() {
        for (arguments, wanted) in [
            (&["app.exe", "--give-links-back"][..], true),
            (&["app.exe"], false),
            (&["--give-links-back"], false),
            (
                &["app.exe", "stremio://a.example/", "--give-links-back"],
                false,
            ),
            (
                &["app.exe", "--give-links-back", "stremio://a.example/"],
                false,
            ),
        ] {
            let all: Vec<_> = arguments.iter().map(|a| (*a).to_owned()).collect();
            assert_eq!(asks_to_give_links_back(&all), wanted, "{arguments:?}");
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
