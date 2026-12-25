//! Forgetting what was saved, and writing the log.

use media_core::history::StartHistory;

use crate::{
    App,
    api::{AppError, AppEvent, RecentStart, Reply},
    downloads, lock, settings,
    text::clean,
};

const STARTS_SHOWN: u32 = 20;

impl App {
    pub(crate) async fn clear_history(&self) -> Result<Reply, AppError> {
        self.sessions.stop();
        self.sessions.wait_until_idle().await;
        self.shelf.clear_history()?;
        Ok(Reply::Done)
    }

    pub(crate) fn clear_timings(&self) -> Result<Reply, AppError> {
        self.starts().clear()?;
        self.sessions.forget_starts();
        Ok(Reply::Done)
    }

    pub(crate) fn recent_starts(&self) -> Result<Reply, AppError> {
        let names = self.addons.registry.names()?;
        let starts = self.starts().recent(STARTS_SHOWN)?;
        let starts = starts.into_iter().map(|start| RecentStart {
            addon_name: names
                .get(&start.install_id)
                .map_or_else(String::new, |name| clean(name, 200)),
            host: start.host,
            at_ms: start.recorded_at * 1000,
            first_frame_ms: start.timing.first_frame_ms,
            attempts: start.timing.attempts,
        });
        Ok(Reply::RecentStarts {
            starts: starts.collect(),
        })
    }

    fn starts(&self) -> StartHistory {
        StartHistory::new(self.database.clone())
    }

    /// Leaves the app as it was at its first start. Files the user exported stay.
    pub(crate) async fn delete_all_data(&self) -> Result<Reply, AppError> {
        self.sessions.close_all();
        self.sessions.wait_until_idle().await;
        {
            // In the order in which other commands take them.
            let _changing = lock(&self.changing_profile);
            let mut now = lock(&self.settings);
            let _ended = self.era.end();
            self.database.reset()?;
            if now.open_stremio_links {
                // Windows may refuse, but the data is gone.
                let _ = self.links.set(false);
            }
            *lock(&self.received_link) = None;
            let settings = settings::load(&self.database)?;
            settings::limit(&*self.torrents, &settings);
            self.network.forget();
            self.sessions.reset(&settings);
            self.sessions.set_filters(&self.addons.filters()?);
            *now = settings;
        }
        self.browser.forget();
        self.lists.forget();
        self.updater.forget();
        self.addons.forget_lists();
        self.torrents.forget().await;
        self.journal.clear();
        let snapshot = self.snapshot()?;
        (self.emit)(AppEvent::Reset { snapshot });
        Ok(Reply::Done)
    }

    pub(crate) fn export_log(&self) -> Result<Reply, AppError> {
        let about = &self.about;
        let text = format!(
            "App {}, {}, {} {}\n{}",
            about.version,
            about.player_version,
            std::env::consts::OS,
            std::env::consts::ARCH,
            self.journal.text()
        );
        let name = downloads::save(self.downloads.as_deref(), "Player log", "txt", &text)?;
        Ok(Reply::SavedFile { name })
    }
}
