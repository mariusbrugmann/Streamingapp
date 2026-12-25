//! Gets new versions from the project's releases on GitHub, and starts their installer.

use serde::Deserialize;
use serde_json::Value;

/// More than any installer of this app will ever have.
const LARGEST: usize = 300 << 20;

/// The part of `tauri.conf.json` that decides which files are trusted.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Trust {
    pubkey: String,
    /// Only set for the build's own test, which has no certificate.
    dangerous_insecure_transport_protocol: bool,
}

impl Trust {
    fn read(plugin: Option<&Value>) -> Trust {
        let read = plugin.and_then(|value| Trust::deserialize(value).ok());
        read.unwrap_or_default()
    }

    /// The owner makes the key before the first release. Until then there is a placeholder,
    /// with which nothing may be asked for or installed.
    fn has_key(&self) -> bool {
        // A Minisign key file in Base64 starts with "untrusted comment: ".
        self.pubkey.starts_with("dW50cnVzdGVkIGNvbW1lbnQ6")
    }
}

/// Adds up a download, and says when it is too large and how far it is.
#[derive(Default)]
struct Progress(usize);

impl Progress {
    /// The percentage, or nothing while the size is unknown. Fails beyond [`LARGEST`].
    fn add(&mut self, bytes: usize, all: Option<u64>) -> Result<Option<u8>, TooLarge> {
        self.0 = self.0.saturating_add(bytes);
        if self.0 > LARGEST {
            return Err(TooLarge);
        }
        let all = all.filter(|all| *all > 0);
        let percent = all.map(|all| (self.0 as u64 * 100 / all).min(100));
        Ok(percent.and_then(|percent| u8::try_from(percent).ok()))
    }
}

#[derive(Debug, PartialEq)]
struct TooLarge;

#[cfg(windows)]
pub mod windows {
    use std::{
        sync::{Arc, Mutex, PoisonError},
        time::Duration,
    };

    use async_trait::async_trait;
    use media_app::{NewVersion, UpdateError, Updates};
    use tauri::AppHandle;
    use tauri_plugin_updater::{Error, Update, UpdaterExt};
    use tokio::{select, sync::Notify, time::timeout};

    use super::{Progress, Trust};

    const ANSWER: Duration = Duration::from_secs(20);
    /// Without a single byte.
    const SILENCE: Duration = Duration::from_secs(30);

    pub struct Updater {
        app: AppHandle,
        found: Mutex<Option<Found>>,
    }

    #[derive(Clone)]
    struct Found {
        update: Update,
        /// The installer, once it is here and was verified.
        file: Option<Arc<Vec<u8>>>,
    }

    impl Updater {
        pub fn new(app: AppHandle) -> Updater {
            Updater {
                app,
                found: Mutex::default(),
            }
        }

        fn trust(&self) -> Trust {
            Trust::read(self.app.config().plugins.0.get("updater"))
        }

        fn set(&self, found: Option<Found>) {
            *self.found.lock().unwrap_or_else(PoisonError::into_inner) = found;
        }

        fn found(&self) -> Option<Found> {
            let found = self.found.lock();
            found.unwrap_or_else(PoisonError::into_inner).clone()
        }
    }

    fn reason(error: &Error) -> UpdateError {
        match error {
            Error::Reqwest(_) | Error::Network(_) => UpdateError::Unreachable,
            Error::ReleaseNotFound => UpdateError::NoRelease,
            Error::Io(_) => UpdateError::Disk,
            _ => UpdateError::Refused,
        }
    }

    #[async_trait]
    impl Updates for Updater {
        fn is_supported(&self) -> bool {
            self.trust().has_key()
        }

        async fn find(&self) -> Result<Option<NewVersion>, UpdateError> {
            let trust = self.trust();
            if !trust.has_key() {
                return Err(UpdateError::Refused);
            }
            let https_only = !trust.dangerous_insecure_transport_protocol;
            let updater = self
                .app
                .updater_builder()
                // Redirects as well: GitHub sends downloads to another of its hosts.
                .configure_client(move |client| client.https_only(https_only).read_timeout(SILENCE))
                .build()
                .map_err(|e| reason(&e))?;
            let answer = timeout(ANSWER, updater.check()).await;
            let update = answer
                .map_err(|_| UpdateError::Unreachable)?
                .map_err(|e| reason(&e))?;
            let new = update.as_ref().map(|update| NewVersion {
                version: update.version.clone(),
                notes: update.body.clone().unwrap_or_default(),
            });
            self.set(update.map(|update| Found { update, file: None }));
            Ok(new)
        }

        async fn download(
            &self,
            progress: &(dyn Fn(Option<u8>) + Send + Sync),
        ) -> Result<(), UpdateError> {
            let found = self.found().ok_or(UpdateError::Refused)?;
            let too_large = Notify::new();
            let mut so_far = Progress::default();
            let download = found.update.download(
                |bytes, all| match so_far.add(bytes, all) {
                    Ok(percent) => progress(percent),
                    Err(_) => too_large.notify_one(),
                },
                || {},
            );
            let file = select! {
                biased;
                () = too_large.notified() => return Err(UpdateError::Refused),
                file = download => file.map_err(|e| reason(&e))?,
            };
            self.set(Some(Found {
                file: Some(Arc::new(file)),
                ..found
            }));
            Ok(())
        }

        fn install(&self) -> Result<(), UpdateError> {
            let found = self.found().ok_or(UpdateError::Refused)?;
            let file = found.file.ok_or(UpdateError::Refused)?;
            // Verifies once more, and ends this process when it works.
            found.update.install(&*file).map_err(|e| reason(&e))
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn without_the_owners_key_nothing_is_trusted() {
        assert!(!Trust::read(None).has_key());
        assert!(!Trust::read(Some(&json!({"pubkey": "REPLACE-WITH-THE-PUBLIC-KEY"}))).has_key());
        let key = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IDEyMwo=";
        let trust = Trust::read(Some(&json!({"pubkey": key, "endpoints": []})));
        assert!(trust.has_key() && !trust.dangerous_insecure_transport_protocol);
    }

    #[test]
    fn the_real_configuration_is_strict() {
        let config: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let updater = &config["plugins"]["updater"];
        assert!(!Trust::read(Some(updater)).dangerous_insecure_transport_protocol);
        assert_eq!(updater["requireSignedVersion"], true);
        let endpoints = updater["endpoints"].as_array().unwrap();
        assert_eq!(endpoints.len(), 1);
        let endpoint = endpoints[0].as_str().unwrap();
        assert!(endpoint.starts_with("https://github.com/mariusbrugmann/Streamingapp/releases/"));
        assert!(config.get("version").is_none(), "Cargo.toml has it");
    }

    #[test]
    fn stops_at_a_file_that_is_too_large() {
        let mut progress = Progress::default();
        assert_eq!(progress.add(10, None), Ok(None));
        assert_eq!(progress.add(40, Some(200)), Ok(Some(25)));
        assert_eq!(progress.add(1000, Some(200)), Ok(Some(100)));
        assert_eq!(progress.add(10, Some(0)), Ok(None));
        assert_eq!(progress.add(LARGEST, Some(200)), Err(TooLarge));
        assert_eq!(progress.add(usize::MAX, None), Err(TooLarge));
    }
}
