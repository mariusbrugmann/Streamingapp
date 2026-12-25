//! New versions of the app: asking once a day, and getting one ready to install.

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use media_core::database::Database;
use tokio::{select, sync::watch};

use crate::{
    App, Emit,
    api::{AppError, AppEvent, ErrorCode, Reply, UpdateState},
    journal::Journal,
    lock,
    text::clean,
};

/// When it last asked, in seconds. Not one of the settings, so that saving them keeps it.
const LAST_ASKED: &str = "update_checked";
const DAY: i64 = 24 * 60 * 60;
const LONGEST_NOTES: usize = 5000;

/// Where new versions come from.
#[async_trait]
pub trait Updates: Send + Sync {
    /// `None` when this version is the newest.
    async fn find(&self) -> Result<Option<NewVersion>, UpdateError>;
    /// Gets what was found last, and checks its signature. Reports percent, or `None` while the
    /// size is unknown.
    async fn download(
        &self,
        progress: &(dyn Fn(Option<u8>) + Send + Sync),
    ) -> Result<(), UpdateError>;
    /// Ends the app and starts the installer. To be called after [`App::finish`].
    fn install(&self) -> Result<(), UpdateError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVersion {
    pub version: String,
    pub notes: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error("The update could not be downloaded. Check your internet connection.")]
    Unreachable,
    #[error("The update could not be verified, so it was not installed.")]
    Refused,
    #[error("The update could not be saved. Check the free disk space.")]
    Disk,
}

pub(crate) struct Updater {
    source: Arc<dyn Updates>,
    state: Mutex<UpdateState>,
    ready: AtomicBool,
    closing: watch::Sender<bool>,
    database: Database,
    journal: Arc<Journal>,
    emit: Emit,
}

impl Updater {
    pub fn new(
        source: Arc<dyn Updates>,
        database: Database,
        journal: Arc<Journal>,
        emit: Emit,
    ) -> Updater {
        Updater {
            source,
            state: Mutex::default(),
            ready: AtomicBool::new(false),
            closing: watch::Sender::new(false),
            database,
            journal,
            emit,
        }
    }

    /// Asks if the last time was a day ago. Nobody is told when that fails.
    pub fn start(self: &Arc<Self>) {
        let updater = self.clone();
        let last = self.database.setting(LAST_ASKED).ok().flatten();
        let last: Option<i64> = last.and_then(|text| text.parse().ok());
        // A clock that was set back must not keep it from asking for longer than that.
        if last.is_none_or(|last| !(last..last.saturating_add(DAY)).contains(&now())) {
            tokio::spawn(async move { updater.check().await });
        }
    }

    pub fn state(&self) -> UpdateState {
        lock(&self.state).clone()
    }

    /// Changes the state unless `change` returns nothing. Told while it is locked, so that news
    /// arrives in order.
    fn change(&self, change: impl FnOnce(&UpdateState) -> Option<UpdateState>) -> bool {
        let mut state = lock(&self.state);
        let Some(next) = change(&state).filter(|next| *next != *state) else {
            return false;
        };
        *state = next.clone();
        (self.emit)(AppEvent::UpdateChanged { state: next });
        true
    }

    /// Does nothing while something is under way.
    pub async fn check(&self) -> Result<(), UpdateError> {
        let mut before = UpdateState::None;
        let started = self.change(|now| match now {
            UpdateState::None | UpdateState::Available { .. } | UpdateState::Failed { .. } => {
                before = now.clone();
                Some(UpdateState::Checking)
            }
            _ => None,
        });
        if !started {
            return Ok(());
        }
        let found = self.unless_closing(self.source.find()).await;
        if let Some(Ok(None)) = found {
            // Otherwise it asks again at the next start. That is what "Later" means, and an
            // update that could not be installed must not be forgotten for a day.
            let _ = self.database.set_setting(LAST_ASKED, &now().to_string());
        }
        let next = match &found {
            Some(Ok(Some(new))) => UpdateState::Available {
                version: clean(&new.version, 50),
                notes: clean(&new.notes, LONGEST_NOTES),
            },
            Some(Ok(None)) => UpdateState::None,
            Some(Err(_)) | None => before,
        };
        self.change(|_| Some(next));
        found.unwrap_or(Ok(None)).map(drop).inspect_err(|e| {
            self.journal
                .note(format!("Looking for a new version: {e:?}"));
        })
    }

    pub fn dismiss(&self) {
        self.change(|now| match now {
            UpdateState::Available { .. } | UpdateState::Failed { .. } => Some(UpdateState::None),
            _ => None,
        });
    }

    /// Returns the version, once it can be installed.
    async fn download(&self) -> Option<String> {
        let mut found = None;
        self.change(|now| match now {
            UpdateState::Available { version, .. } | UpdateState::Failed { version, .. } => {
                found = Some(version.clone());
                Some(UpdateState::Downloading {
                    version: version.clone(),
                    percent: None,
                })
            }
            _ => None,
        });
        let version = found?;
        let progress = |percent| {
            self.change(|_| {
                Some(UpdateState::Downloading {
                    version: version.clone(),
                    percent,
                })
            });
        };
        let result = self.unless_closing(self.source.download(&progress)).await?;
        if let Err(e) = result {
            self.journal.note(format!("Downloading the update: {e:?}"));
            self.change(|_| {
                Some(UpdateState::Failed {
                    version: version.clone(),
                    message: e.to_string(),
                })
            });
            return None;
        }
        Some(version)
    }

    async fn unless_closing<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        let mut closing = self.closing.subscribe();
        select! {
            result = work => Some(result),
            _ = closing.wait_for(|closing| *closing) => None,
        }
    }

    /// Ends what is under way, which would otherwise hold on to the app.
    pub fn close(&self) {
        self.closing.send_replace(true);
    }
}

fn now() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.map_or(0, |now| now.as_secs().cast_signed())
}

impl App {
    pub(crate) async fn check_for_update(&self) -> Result<Reply, AppError> {
        self.updater.check().await.map_err(|e| match e {
            UpdateError::Refused => AppError::new(
                ErrorCode::Internal,
                "This copy of the app cannot look for new versions.",
            ),
            _ => AppError::new(
                ErrorCode::Unreachable,
                "The app could not ask for new versions. Check your internet connection.",
            ),
        })?;
        Ok(Reply::Done)
    }

    /// What plays goes on until the user leaves it. A film that closes by itself looks like a
    /// crash.
    pub(crate) async fn install_update(&self) -> Result<Reply, AppError> {
        let Some(version) = self.updater.download().await else {
            return Ok(Reply::Done);
        };
        let left = self.sessions.wait_until_left();
        if self.updater.unless_closing(left).await.is_none() {
            return Ok(Reply::Done);
        }
        // Anything that was started in this very moment.
        self.sessions.stop();
        self.sessions.wait_until_idle().await;
        self.updater.ready.store(true, Ordering::SeqCst);
        self.updater
            .change(|_| Some(UpdateState::Ready { version }));
        Ok(Reply::Done)
    }

    /// Whether the window should close now, and then install. Said by
    /// [`AppEvent::UpdateChanged`] too.
    pub fn update_ready(&self) -> bool {
        self.updater.ready.load(Ordering::SeqCst)
    }
}
