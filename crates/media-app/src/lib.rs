//! Everything the interface can ask for. Knows nothing about windows or web views.
//!
//! The interface sends a [`Command`] and gets a [`Reply`]; anything that happens later
//! arrives as an [`AppEvent`]. Addresses, headers and keys stay on this side.

mod activity;
mod addons;
pub mod api;
mod browse;
mod downloads;
mod era;
mod journal;
mod library;
mod links;
mod lists;
mod notices;
mod player;
mod privacy;
mod profiles;
mod recorder;
mod sessions;
mod settings;
mod subtitles;
pub mod text;
mod torrents;
mod updates;

use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use async_trait::async_trait;
use media_core::{
    database::Database,
    history::StartHistory,
    library::Library,
    playback::Engine,
    player::{FailReason, Player, PlayerEvent, Proxy, TorrentRoute, TorrentSource, TorrentStatus},
    probe::Prober,
    registry::{Registry, SecretBox},
    router::StreamRouter,
    transport::http_client,
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinSet,
    time::timeout,
};
use url::Url;

pub use crate::lists::ReadingPace;
pub use crate::updates::{NewVersion, UpdateError, Updates};
use crate::{
    activity::Activity,
    addons::Addons,
    api::{About, AppError, AppEvent, AppSnapshot, Command, Reply, Settings, TorrentUse},
    browse::{Browser, Page},
    era::Era,
    journal::Journal,
    library::Shelf,
    lists::Lists,
    player::Reporter,
    recorder::Recorder,
    sessions::{Sessions, Titles},
    subtitles::Subtitles,
    torrents::Network,
    updates::Updater,
};

/// What the app needs from the computer it runs on.
pub struct Services {
    pub database: Database,
    pub secrets: Arc<dyn SecretBox>,
    pub player: Arc<dyn Player>,
    /// Must deliver everything `player` reports.
    pub player_events: mpsc::UnboundedReceiver<PlayerEvent>,
    pub torrents: Arc<dyn TorrentControl>,
    pub prober: Arc<dyn Prober>,
    pub open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
    pub display_height: u16,
    /// For files that are only needed while the app runs.
    pub cache_dir: PathBuf,
    /// Where files for the user go.
    pub downloads: Option<PathBuf>,
    pub about: About,
    /// Made by `scripts/notices.mjs`.
    pub notices: PathBuf,
    pub links: Arc<dyn LinkRegistration>,
    pub updates: Arc<dyn Updates>,
    pub reading: ReadingPace,
}

/// Decides whether `stremio://` links in the browser open this app.
pub trait LinkRegistration: Send + Sync {
    /// Turning it on again must do no harm.
    fn set(&self, on: bool) -> Result<(), LinkError>;
}

#[derive(Debug, thiserror::Error)]
#[error("Windows did not let the app open these links.")]
pub struct LinkError;

/// Plays torrents. Must do nothing on the network before the first `open`.
#[async_trait]
pub trait TorrentControl: TorrentSource {
    /// Applies at once. Without `upload_kb` (per second) there is no limit.
    fn set_limits(&self, upload_kb: Option<u32>, disk_gb: u32);
    /// Called before the first `open`. Ends everything that goes another way.
    fn set_route(&self, route: TorrentRoute);
    /// Asks the proxy for nothing but whether it would do its work.
    async fn check_proxy(&self, proxy: &Proxy) -> Result<(), FailReason>;
    fn status(&self) -> watch::Receiver<TorrentStatus>;
    /// Leaves the network as soon as no torrent is open, instead of staying for the next one.
    fn leave_when_unused(&self);
    /// Leaves the network, and deletes everything that was kept about it.
    async fn forget(&self);
    /// Ends all traffic for good, without waiting for anything.
    fn shut_down(&self);
    /// Deletes what was downloaded. To be called after `shut_down`.
    async fn delete_all(&self);
}

/// Closing must not take long. The next start deletes the rest.
const DELETE_FOR: Duration = Duration::from_secs(1);

type Emit = Arc<dyn Fn(AppEvent) + Send + Sync>;

/// Dropping it stops the player.
pub struct App {
    addons: Arc<Addons>,
    browser: Arc<Browser>,
    lists: Arc<Lists>,
    /// Ends with the app.
    _reading: JoinSet<()>,
    shelf: Arc<Shelf>,
    sessions: Sessions,
    activity: Arc<Activity>,
    settings: Mutex<Settings>,
    /// Held while the profile or its filters change.
    changing_profile: Mutex<()>,
    era: Arc<Era>,
    downloads: Option<PathBuf>,
    about: About,
    links: Arc<dyn LinkRegistration>,
    notices: PathBuf,
    received_link: Mutex<Option<String>>,
    updater: Arc<Updater>,
    journal: Arc<Journal>,
    database: Database,
    torrents: Arc<dyn TorrentControl>,
    network: Network,
    open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
    emit: Emit,
}

impl App {
    /// Must be called inside a Tokio runtime.
    pub fn new(
        services: Services,
        emit: impl Fn(AppEvent) + Send + Sync + 'static,
    ) -> Result<App, AppError> {
        let emit: Emit = Arc::new(emit);
        let settings = settings::load(&services.database)?;
        settings::limit(&*services.torrents, &settings);
        let network = Network::new(
            services.torrents.clone(),
            services.database.clone(),
            services.secrets.clone(),
            emit.clone(),
        )?;
        if settings.open_stremio_links {
            // The app may have moved. If this fails, the links still open the old one.
            let _ = services.links.set(true);
        }
        let registry = Registry::new(services.database.clone(), services.secrets.clone())?;
        let lost = registry.lost();
        let library = Library::new(services.database.clone(), services.secrets.clone());
        let client = http_client()?;
        let era = Arc::new(Era::default());
        let addons = Arc::new(Addons::new(
            registry,
            client.clone(),
            services.open_in_browser.clone(),
            emit.clone(),
            era.clone(),
        ));
        let lists = Arc::new(Lists::new(
            services.database.clone(),
            services.secrets,
            addons.clone(),
            era.clone(),
            emit.clone(),
        ));
        let browser = Arc::new(Browser::new(addons.clone(), lists.clone(), emit.clone()));
        let history = StartHistory::new(services.database.clone());
        let engine = Arc::new(Engine::new(
            services.player,
            services.player_events,
            Some(services.torrents.clone()),
            history.clone(),
        ));
        let mut reading = JoinSet::new();
        reading.spawn(lists.clone().read_on(
            services.reading,
            addons.changes.clone(),
            engine.updates(),
        ));
        let journal = Arc::new(Journal::new());
        if lost > 0 {
            journal.note(format!("The links of {lost} addons could not be read"));
        }
        let titles = Arc::new(Titles::new(
            addons.clone(),
            StreamRouter::with_history(history),
            (services.prober, services.torrents.clone()),
            services.display_height,
            library.clone(),
            journal.clone(),
            emit.clone(),
        )?);
        let activity = Arc::new(Activity::new(addons.clone()));
        let shelf = Arc::new(Shelf::new(
            library.clone(),
            browser.clone(),
            services.database.clone(),
            activity.clone(),
            emit.clone(),
            era.clone(),
        ));
        let recorder = Arc::new(Recorder::new(
            library.clone(),
            shelf.clone(),
            activity.clone(),
        ));
        let subtitles = Arc::new(Subtitles::new(
            addons.clone(),
            titles.clone(),
            client,
            &services.cache_dir,
            &engine,
        ));
        let reporter = Reporter::start(
            &engine,
            titles.clone(),
            recorder.clone(),
            subtitles.clone(),
            journal.clone(),
            emit.clone(),
        );
        let sessions = Sessions::new(
            titles,
            browser.clone(),
            engine,
            recorder,
            subtitles,
            reporter,
            services.database.clone(),
        )?;
        sessions.apply_settings(&settings, None);
        let updater = Arc::new(Updater::new(
            services.updates,
            services.about.version.clone(),
            services.database.clone(),
            journal.clone(),
            emit.clone(),
        ));
        if settings.look_for_updates {
            updater.start();
        }
        Ok(App {
            updater,
            sessions,
            addons,
            browser,
            lists,
            _reading: reading,
            shelf,
            activity,
            settings: Mutex::new(settings),
            changing_profile: Mutex::default(),
            era,
            downloads: services.downloads,
            about: services.about,
            links: services.links,
            notices: services.notices,
            received_link: Mutex::default(),
            journal,
            database: services.database.clone(),
            torrents: services.torrents,
            network,
            open_in_browser: services.open_in_browser,
            emit,
        })
    }

    /// Ends torrent traffic, saves the position and lets the last events out. To be called
    /// before closing.
    pub async fn finish(&self, limit: Duration) {
        self.updater.close();
        self.torrents.shut_down();
        self.sessions.save();
        // The next start deletes what is left.
        let deleting = timeout(DELETE_FOR, self.torrents.delete_all());
        let _ = tokio::join!(deleting, self.activity.finish(limit));
    }

    /// Saved first, so that nothing starts on an answer that would be asked for again.
    fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<Reply, AppError> {
        // Held to the end, so that two changes apply in the order they were saved.
        let mut now = lock(&self.settings);
        let mut settings = now.clone();
        change(&mut settings);
        let settings = settings::check(settings)?;
        if now.open_stremio_links != settings.open_stremio_links {
            self.links.set(settings.open_stremio_links)?;
        }
        settings::save(&self.database, &settings)?;
        let before = std::mem::replace(&mut *now, settings.clone());
        settings::limit(&*self.torrents, &settings);
        self.sessions.apply_settings(&settings, Some(&before));
        if settings.torrents.use_torrents == TorrentUse::Off {
            self.torrents.leave_when_unused();
        }
        (self.emit)(AppEvent::SettingsChanged { settings });
        Ok(Reply::Done)
    }

    fn snapshot(&self) -> Result<AppSnapshot, AppError> {
        let (library, continue_watching) = self.shelf.items()?;
        Ok(AppSnapshot {
            addons: self.addons.items()?,
            catalogs: self.addons.catalogs()?,
            player: self.sessions.player(),
            library,
            continue_watching,
            filters: self.addons.filters()?.into(),
            settings: lock(&self.settings).clone(),
            profiles: self.addons.profiles()?,
            about: self.about.clone(),
            received_link: lock(&self.received_link).clone(),
            update: self.updater.state(),
            torrents: self.network.state(),
        })
    }

    pub async fn dispatch(&self, command: Command) -> Result<Reply, AppError> {
        let reply = self.handle(command).await;
        if let Err(error) = &reply {
            // Its message can name what the user typed.
            self.journal.note(format!("Refused: {:?}", error.code));
        }
        reply
    }

    async fn handle(&self, command: Command) -> Result<Reply, AppError> {
        match command {
            Command::GetSnapshot => Ok(Reply::Snapshot {
                snapshot: self.snapshot()?,
            }),
            Command::ClearHistory => self.clear_history().await,
            Command::SetTorrentProxy {
                host,
                port,
                user,
                password,
            } => {
                self.network.set(&host, port, user, password)?;
                self.sessions.torrent_route_changed();
                Ok(Reply::Done)
            }
            Command::RemoveTorrentProxy => {
                self.network.remove()?;
                self.sessions.torrent_route_changed();
                Ok(Reply::Done)
            }
            Command::TestTorrentProxy => self.network.test().await,
            Command::ClearTimings => self.clear_timings(),
            Command::GetRecentStarts => self.recent_starts(),
            Command::DeleteAllData => self.delete_all_data().await,
            Command::ExportLog => self.export_log(),
            Command::DismissLink => {
                *lock(&self.received_link) = None;
                Ok(Reply::Done)
            }
            Command::CheckForUpdate => {
                self.updater.check().await;
                Ok(Reply::Done)
            }
            Command::DownloadUpdate => {
                self.updater.download().await;
                Ok(Reply::Done)
            }
            Command::InstallUpdate => self.install_update().await,
            Command::DismissUpdate => {
                self.updater.dismiss();
                Ok(Reply::Done)
            }
            Command::GetNotices => notices::read(&self.notices),
            Command::InspectAddon { target } => self.addons.inspect(target).await,
            Command::InstallAddon { target } => self.addons.install(target).await,
            Command::GetAddonList {
                install_id,
                kind,
                id,
            } => self.addons.list(&install_id, &kind, &id).await,
            Command::UpdateAddon { install_id, patch } => self.addons.update(&install_id, patch),
            Command::ReorderAddons { install_ids } => self.addons.reorder(&install_ids),
            Command::PinMetaAddon { install_id } => self.addons.pin_meta(install_id.as_deref()),
            Command::OpenConfiguration { target } => self.addons.open_configuration(target),
            Command::OpenLink { target } => self.open_link(target).await,
            Command::RefreshAddon { install_id } => self.addons.refresh(&install_id).await,
            Command::RemoveAddon { install_id } => self.addons.remove(&install_id),
            Command::GetHome { request_id } => self.browser.home(request_id),
            Command::GetCatalog {
                install_id,
                kind,
                id,
                genre,
                skip,
            } => {
                let page = Page {
                    kind,
                    id,
                    genre,
                    skip,
                };
                self.browser.catalog(&install_id, page).await
            }
            Command::Search { request_id, text } => self.browser.search(request_id, &text),
            Command::SearchLists { text } => self.lists.search(&text),
            Command::RetryRow { request_id, row_id } => self.browser.retry(&request_id, &row_id),
            Command::GetMeta { kind, id } => {
                let reply = self.browser.meta(&kind, &id).await?;
                self.shelf.described(&kind, &id).await?;
                Ok(reply)
            }
            Command::GetTitleState { meta_kind, meta_id } => Ok(Reply::TitleState {
                state: self.shelf.title_state(&meta_kind, &meta_id)?,
            }),
            Command::SetInLibrary {
                meta_kind,
                meta_id,
                name,
                in_library,
            } => {
                let shelf = &self.shelf;
                shelf
                    .set_in_library(&meta_kind, &meta_id, &name, in_library)
                    .await
            }
            Command::SetWatched {
                meta_kind,
                meta_id,
                name,
                video_ids,
                watched,
            } => {
                let shelf = &self.shelf;
                shelf
                    .set_watched(&meta_kind, &meta_id, &name, &video_ids, watched)
                    .await
            }
            Command::RemoveFromContinue { meta_kind, meta_id } => {
                self.shelf.remove_from_continue(&meta_kind, &meta_id)
            }
            Command::SetFilters { filters } => {
                let filters = filters.check()?;
                let _changing = lock(&self.changing_profile);
                self.addons.set_filters(&filters)?;
                self.sessions.set_filters(&filters);
                let filters = filters.into();
                (self.emit)(AppEvent::FiltersChanged { filters });
                Ok(Reply::Done)
            }
            Command::UpdateSettings { settings } => self.change_settings(|now| *now = settings),
            Command::AnswerTorrentNotice { accept } => self.change_settings(|now| {
                now.torrents.use_torrents = match accept {
                    true => TorrentUse::On,
                    false => TorrentUse::Off,
                };
            }),
            Command::InspectImport { text } => profiles::inspect(&text),
            command @ (Command::CreateProfile { .. }
            | Command::DuplicateProfile { .. }
            | Command::RenameProfile { .. }
            | Command::SwitchProfile { .. }
            | Command::DeleteProfile { .. }
            | Command::ExportProfile { .. }
            | Command::ImportProfile { .. }
            | Command::ForgetMissing { .. }) => self.change_profiles(command),
            command => self.sessions.dispatch(command).await,
        }
    }
}

/// A panic while holding a lock leaves nothing half-changed here.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
