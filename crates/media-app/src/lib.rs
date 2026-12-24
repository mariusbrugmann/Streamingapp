//! Everything the interface can ask for. Knows nothing about windows or web views.
//!
//! The interface sends a [`Command`] and gets a [`Reply`]; anything that happens later
//! arrives as an [`AppEvent`]. Addresses, headers and keys stay on this side.

mod addons;
pub mod api;
mod player;
pub mod text;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use media_core::{
    database::Database,
    history::StartHistory,
    playback::Engine,
    player::{Player, PlayerEvent},
    probe::Prober,
    registry::{Registry, SecretBox},
    transport::http_client,
};
use tokio::sync::mpsc;
use url::Url;

use crate::{
    addons::Addons,
    api::{AppError, AppEvent, AppSnapshot, Command, Reply},
};

/// What the app needs from the computer it runs on.
pub struct Services {
    pub database: Database,
    pub secrets: Arc<dyn SecretBox>,
    pub player: Arc<dyn Player>,
    /// Must deliver everything `player` reports.
    pub player_events: mpsc::UnboundedReceiver<PlayerEvent>,
    pub prober: Arc<dyn Prober>,
    pub open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
    pub display_height: u16,
}

type Emit = Arc<dyn Fn(AppEvent) + Send + Sync>;

/// Dropping it stops the player.
pub struct App {
    addons: Addons,
    engine: Engine,
}

impl App {
    /// Must be called inside a Tokio runtime.
    pub fn new(
        services: Services,
        emit: impl Fn(AppEvent) + Send + Sync + 'static,
    ) -> Result<App, AppError> {
        let emit: Emit = Arc::new(emit);
        let registry = Registry::new(services.database.clone(), services.secrets)?;
        let engine = Engine::new(
            services.player,
            services.player_events,
            None,
            StartHistory::new(services.database),
        );
        player::report(&engine, emit.clone());
        Ok(App {
            addons: Addons::new(registry, http_client()?, services.open_in_browser, emit),
            engine,
        })
    }

    pub async fn dispatch(&self, command: Command) -> Result<Reply, AppError> {
        match command {
            Command::GetSnapshot => Ok(Reply::Snapshot {
                snapshot: AppSnapshot {
                    addons: self.addons.items()?,
                    player: player::snapshot(&self.engine.updates().borrow()),
                },
            }),
            Command::InspectAddon { text } => self.addons.inspect(&text).await,
            Command::InstallAddon { text } => self.addons.install(&text).await,
            Command::UpdateAddon { install_id, patch } => self.addons.update(&install_id, patch),
            Command::ReorderAddons { install_ids } => self.addons.reorder(&install_ids),
            Command::PinMetaAddon { install_id } => self.addons.pin_meta(install_id.as_deref()),
            Command::OpenConfiguration { target } => self.addons.open_configuration(target),
            Command::RefreshAddon { install_id } => self.addons.refresh(&install_id).await,
            Command::RemoveAddon { install_id } => self.addons.remove(&install_id),
        }
    }
}

/// A panic while holding a lock leaves nothing half-changed here.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
