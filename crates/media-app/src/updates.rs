//! New versions of the app: asking once a day, downloading, and installing when told to.

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};

use async_trait::async_trait;
use media_core::database::Database;
use tokio::{select, sync::watch};

use crate::{
    App, Emit,
    api::{AppError, AppEvent, Reply, UpdateState, UpdateStatus},
    journal::Journal,
    lock,
    recorder::now_ms,
    text::clean,
};

/// When the app last heard that it is the newest, in seconds. Not one of the settings, so that
/// saving them keeps it.
const LAST_ASKED: &str = "update_checked";
/// When it last got any answer, in milliseconds.
const LAST_ANSWER: &str = "update_answered";
const DAY: i64 = 24 * 60 * 60;
const LONGEST_NOTES: usize = 5000;

/// Where new versions come from.
#[async_trait]
pub trait Updates: Send + Sync {
    /// Whether this copy can verify an update. Otherwise nothing else is called.
    fn is_supported(&self) -> bool;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateError {
    Unreachable,
    /// There is none yet, or the server had no time to say.
    NoRelease,
    /// It cannot be trusted or understood.
    Refused,
    Disk,
}

impl UpdateError {
    fn while_looking(self) -> &'static str {
        match self {
            UpdateError::Unreachable => {
                "The app could not ask for new versions. Check your internet connection."
            }
            UpdateError::NoRelease => {
                "No release was found. Either there is none yet, or GitHub is busy. Try again later."
            }
            UpdateError::Refused => {
                "The answer about new versions was not usable. Try again later."
            }
            UpdateError::Disk => "The app could not save its data. Check the free disk space.",
        }
    }

    fn while_downloading(self) -> &'static str {
        match self {
            UpdateError::Unreachable => {
                "The update could not be downloaded. Check your internet connection."
            }
            UpdateError::NoRelease => "The update is not there any more. Check for updates again.",
            UpdateError::Refused => "The update could not be verified, so it was not installed.",
            UpdateError::Disk => "The update could not be saved. Check the free disk space.",
        }
    }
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
        version: String,
        database: Database,
        journal: Arc<Journal>,
        emit: Emit,
    ) -> Updater {
        let last_answer = database.setting(LAST_ANSWER).ok().flatten();
        Updater {
            state: Mutex::new(UpdateState {
                status: match source.is_supported() {
                    true => UpdateStatus::Idle,
                    false => UpdateStatus::Unsupported,
                },
                current_version: version,
                latest_version: None,
                download_percent: None,
                last_checked_ms: last_answer.and_then(|text| text.parse().ok()),
                notes: None,
                message: None,
                hidden: false,
            }),
            source,
            ready: AtomicBool::new(false),
            closing: watch::Sender::new(false),
            database,
            journal,
            emit,
        }
    }

    /// Asks if the last time was a day ago. Nobody is told when that fails.
    pub fn start(self: &Arc<Self>) {
        if !self.source.is_supported() {
            return;
        }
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

    /// Tells the interface while the state is locked, so that news arrives in order.
    fn change(&self, change: impl FnOnce(&mut UpdateState)) {
        self.change_if(|_| true, change);
    }

    /// Says whether it was as `wanted`, and so was changed.
    fn change_if(
        &self,
        wanted: impl FnOnce(&UpdateState) -> bool,
        change: impl FnOnce(&mut UpdateState),
    ) -> bool {
        let mut state = lock(&self.state);
        if !wanted(&state) {
            return false;
        }
        let before = state.clone();
        change(&mut state);
        if *state != before {
            (self.emit)(AppEvent::UpdateChanged {
                state: state.clone(),
            });
        }
        true
    }

    fn fail(&self, message: &str, hidden: bool) {
        self.change(|now| {
            now.hidden = hidden;
            now.status = UpdateStatus::Error;
            now.message = Some(message.to_owned());
            now.download_percent = None;
        });
    }

    /// Does nothing while something is under way or ready.
    pub async fn check(&self) {
        use UpdateStatus::{Available, Checking, Error, Idle, UpToDate};
        let mut before = Idle;
        let started = self.change_if(
            |now| matches!(now.status, Idle | UpToDate | Available | Error),
            |now| {
                before = now.status;
                now.status = Checking;
                now.message = None;
            },
        );
        if !started {
            return;
        }
        let Some(found) = self.unless_closing(self.source.find()).await else {
            return self.change(|now| now.status = before);
        };
        let new = match found {
            Ok(new) => new,
            Err(e) => {
                self.journal
                    .note(format!("Looking for a new version: {e:?}"));
                return self.fail(e.while_looking(), true);
            }
        };
        let answered = now_ms();
        let _ = self
            .database
            .set_setting(LAST_ANSWER, &answered.to_string());
        if new.is_none() {
            // Otherwise it asks again at the next start. That is what "Later" means, and an
            // update that could not be installed must not be forgotten for a day.
            let _ = self.database.set_setting(LAST_ASKED, &now().to_string());
        }
        self.change(|now| {
            now.last_checked_ms = Some(answered);
            now.hidden = false;
            now.status = if new.is_some() { Available } else { UpToDate };
            now.notes = new
                .as_ref()
                .map(|new| clean(&new.notes, LONGEST_NOTES))
                .filter(|notes| !notes.trim().is_empty());
            now.latest_version = Some(match new {
                Some(new) => clean(&new.version, 50),
                None => now.current_version.clone(),
            });
        });
    }

    /// Nothing else is forgotten: the version is still there.
    pub fn dismiss(&self) {
        self.change(|now| now.hidden = true);
    }

    /// To be called after the database was emptied. A new version stays known.
    pub fn forget(&self) {
        self.change(|now| {
            now.last_checked_ms = None;
            if now.status == UpdateStatus::UpToDate {
                now.status = UpdateStatus::Idle;
                now.latest_version = None;
            }
        });
    }

    /// Does nothing unless a new version is known.
    pub async fn download(&self) {
        use UpdateStatus::{Available, Downloading, Error, Ready};
        let started = self.change_if(
            |now| {
                let is_newer = now.latest_version.as_ref() != Some(&now.current_version);
                let is_known = now.latest_version.is_some() && is_newer;
                is_known && matches!(now.status, Available | Error)
            },
            |now| {
                now.status = Downloading;
                now.message = None;
                now.hidden = false;
            },
        );
        if !started {
            return;
        }
        let progress = |percent| self.change(|now| now.download_percent = percent);
        let result = self.unless_closing(self.source.download(&progress)).await;
        match result {
            Some(Ok(())) => self.change(|now| {
                now.status = Ready;
                now.download_percent = None;
            }),
            Some(Err(e)) => {
                self.journal.note(format!("Downloading the update: {e:?}"));
                self.fail(e.while_downloading(), false);
            }
            None => {}
        }
    }

    /// Where the newest version is described, if its name can be part of an address.
    pub fn release_page(&self) -> Option<String> {
        let version = self.state().latest_version?;
        let is_plain = version.split('.').count() == 3
            && version
                .split('.')
                .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()));
        let repository = env!("CARGO_PKG_REPOSITORY");
        is_plain.then(|| format!("{repository}/releases/tag/v{version}"))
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

/// Seconds since 1970.
fn now() -> i64 {
    now_ms() / 1000
}

impl App {
    /// Stops what plays and saves its place. The window closes when the state says so, and then
    /// starts the installer.
    pub(crate) async fn install_update(&self) -> Result<Reply, AppError> {
        let is_ready = |now: &UpdateState| now.status == UpdateStatus::Ready;
        if !is_ready(&self.updater.state()) {
            return Ok(Reply::Done);
        }
        self.sessions.stop();
        self.sessions.wait_until_idle().await;
        self.updater.ready.store(true, Ordering::SeqCst);
        self.updater.change_if(is_ready, |now| {
            now.status = UpdateStatus::Installing;
            now.hidden = false;
        });
        Ok(Reply::Done)
    }

    /// Whether the window should close now, and then install. Said by
    /// [`AppEvent::UpdateChanged`] too.
    pub fn update_ready(&self) -> bool {
        self.updater.ready.load(Ordering::SeqCst)
    }
}
