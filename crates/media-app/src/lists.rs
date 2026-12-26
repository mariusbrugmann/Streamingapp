//! Reads the lists of the user's addons, so that they can be searched.

use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::Duration,
};

use media_core::{
    database::Database,
    manifest::Catalog,
    model::{self, parse_catalog},
    playback::PlaybackSnapshot,
    registry::{InstalledAddon, SecretBox},
    titles::{ListKey, TitleIndex},
    transport::{Request, TransportError},
};
use tokio::{
    sync::{Notify, watch},
    time::{Instant, sleep, sleep_until, timeout},
};

use crate::{
    Emit,
    addons::Addons,
    api::{AppError, AppEvent, ListResults, ListsState, MetaPreview, Reply},
    browse::preview,
    era::Era,
    lock,
    recorder::now_ms,
    text::is_clean,
};

const LIMIT: Duration = Duration::from_secs(10);
const PAGES: usize = 10;
/// Seconds until a list is read again.
const AGAIN_AFTER: i64 = 24 * 60 * 60;
/// How often the app looks whether that time has come.
const LOOK_EVERY: Duration = Duration::from_secs(60 * 60);
const TELL_EVERY: Duration = Duration::from_secs(1);
const SHOWN: usize = 60;
const SHORTEST: usize = 2;

/// How gently lists are read.
#[derive(Debug, Clone, Copy)]
pub struct ReadingPace {
    /// From the start of the app until the first page.
    pub first: Duration,
    pub between: Duration,
}

impl Default for ReadingPace {
    fn default() -> ReadingPace {
        ReadingPace {
            first: Duration::from_secs(5),
            between: Duration::from_secs(1),
        }
    }
}

pub struct Lists {
    index: TitleIndex,
    addons: Arc<Addons>,
    era: Arc<Era>,
    emit: Emit,
    /// Lists that failed. They wait for the next start.
    failed: Mutex<HashSet<ListKey>>,
    /// When the interface was last told of new titles, and whether it will be again.
    told: Mutex<(Option<Instant>, bool)>,
}

/// A list to read.
struct Due {
    key: ListKey,
    can_skip: bool,
}

impl Lists {
    pub fn new(
        database: Database,
        secrets: Arc<dyn SecretBox>,
        addons: Arc<Addons>,
        era: Arc<Era>,
        emit: Emit,
    ) -> Lists {
        Lists {
            index: TitleIndex::new(database, secrets),
            addons,
            era,
            emit,
            failed: Mutex::default(),
            told: Mutex::default(),
        }
    }

    pub fn forget(&self) {
        lock(&self.failed).clear();
    }

    pub fn search(&self, text: &str) -> Result<Reply, AppError> {
        let enabled = self.addons.enabled()?;
        let items = self.find_all(&enabled, text)?;
        Ok(Reply::SearchLists {
            result: ListResults {
                state: self.state(&enabled)?,
                items,
            },
        })
    }

    fn state(&self, enabled: &[InstalledAddon]) -> Result<ListsState, AppError> {
        let mut catalogs = enabled.iter().flat_map(|addon| &addon.manifest.catalogs);
        if !catalogs.any(|c| c.can_browse() || c.can_search()) {
            return Ok(ListsState::Empty);
        }
        for due in self.readable(enabled) {
            if self.index.last_read(&due.key)?.is_none() {
                return Ok(ListsState::Reading);
            }
        }
        Ok(ListsState::Ready)
    }

    fn find_all(
        &self,
        enabled: &[InstalledAddon],
        text: &str,
    ) -> Result<Vec<MetaPreview>, AppError> {
        if text.trim().chars().count() < SHORTEST {
            return Ok(Vec::new());
        }
        let found = self.index.search(text, &ids(enabled), SHOWN)?;
        Ok(found.iter().map(preview).collect())
    }

    /// The kinds and IDs of what a search in the lists shows.
    pub fn shown(&self, text: &str) -> HashSet<(String, String)> {
        let enabled = self.addons.enabled().unwrap_or_default();
        // Without them, a title only appears twice.
        let found = self.find_all(&enabled, text).unwrap_or_default();
        found.into_iter().map(|item| (item.kind, item.id)).collect()
    }

    /// What a list says about a title, and the addon it is from.
    pub fn find(&self, kind: &str, id: &str) -> Option<(String, model::MetaPreview)> {
        self.finder()(kind, id)
    }

    /// The same for many titles, asking only once which addons there are.
    pub fn finder(&self) -> impl Fn(&str, &str) -> Option<(String, model::MetaPreview)> {
        let enabled = self.addons.enabled().unwrap_or_default();
        let ids = ids(&enabled);
        move |kind, id| self.index.find(kind, id, &ids).ok()?
    }

    pub fn now(&self) -> u64 {
        self.era.now()
    }

    /// Saves what a list was seen to have, without holding up whoever shows it. `since` is
    /// from before it was asked for.
    pub fn keep(self: &Arc<Self>, key: ListKey, items: Vec<model::MetaPreview>, since: u64) {
        let lists = self.clone();
        tokio::task::spawn_blocking(move || lists.save(&key, items, since));
    }

    fn save(
        self: &Arc<Self>,
        key: &ListKey,
        mut items: Vec<model::MetaPreview>,
        since: u64,
    ) -> Result<(), AppError> {
        items.retain(|item| is_clean(&item.kind));
        {
            let _held = self.era.hold(since)?;
            self.index.save(key, &items, now())?;
        }
        self.tell();
        Ok(())
    }

    /// Tells the interface that searching again can find more, but not all the time.
    fn tell(self: &Arc<Self>) {
        let mut told = lock(&self.told);
        let (last, will) = &mut *told;
        if *will {
            return;
        }
        let next = last.map(|last| last + TELL_EVERY);
        match next.filter(|next| *next > Instant::now()) {
            None => {
                *last = Some(Instant::now());
                (self.emit)(AppEvent::ListsChanged);
            }
            Some(next) => {
                *will = true;
                let lists = self.clone();
                tokio::spawn(async move {
                    sleep_until(next).await;
                    *lock(&lists.told) = (Some(Instant::now()), false);
                    (lists.emit)(AppEvent::ListsChanged);
                });
            }
        }
    }

    /// The lists that can be read and did not fail.
    fn readable(&self, enabled: &[InstalledAddon]) -> Vec<Due> {
        let failed = lock(&self.failed);
        let all = enabled.iter().flat_map(|addon| {
            let catalogs = addon.manifest.catalogs.iter();
            catalogs
                .filter(|catalog| catalog.needs_nothing() && is_clean(&catalog.kind))
                .map(|catalog| Due {
                    key: key(&addon.install_id, catalog),
                    can_skip: catalog.can_skip(),
                })
        });
        all.filter(|due| !failed.contains(&due.key)).collect()
    }

    /// The list to read now. Those never read come first.
    fn next(&self) -> Result<Option<Due>, AppError> {
        let mut oldest: Option<(i64, Due)> = None;
        for due in self.readable(&self.addons.enabled()?) {
            let Some(read) = self.index.last_read(&due.key)? else {
                return Ok(Some(due));
            };
            // A clock that was set back must not keep a list from being read.
            let is_due = !(0..AGAIN_AFTER).contains(&(now() - read));
            if is_due && oldest.as_ref().is_none_or(|(other, _)| read < *other) {
                oldest = Some((read, due));
            }
        }
        Ok(oldest.map(|(_, due)| due))
    }

    /// Reads whatever is due, for as long as the app runs.
    pub async fn read_on(
        self: Arc<Self>,
        pace: ReadingPace,
        changed: Arc<Notify>,
        mut playing: watch::Receiver<PlaybackSnapshot>,
    ) {
        sleep(pace.first).await;
        loop {
            // The addons cannot be read while the database is busy, so the next look decides.
            while let Ok(Some(due)) = self.next() {
                let since = self.era.now();
                if self.read(&due, since, pace, &mut playing).await.is_err() {
                    lock(&self.failed).insert(due.key);
                }
                self.tell();
            }
            let _ = timeout(LOOK_EVERY, changed.notified()).await;
        }
    }

    /// Reads one list. Stops quietly when its addon is not in use any more.
    async fn read(
        self: &Arc<Self>,
        due: &Due,
        since: u64,
        pace: ReadingPace,
        playing: &mut watch::Receiver<PlaybackSnapshot>,
    ) -> Result<(), AppError> {
        let key = &due.key;
        let mut seen = HashSet::new();
        let mut received = 0;
        for _ in 0..PAGES {
            let items = loop {
                // It fails when the player is gone, and then nothing plays either.
                let _ = playing.wait_for(|now| now.session_id.is_none()).await;
                let Some(addon) = self.in_use(key)? else {
                    return Ok(());
                };
                let page = self.page(&addon, key, received);
                let starts = async {
                    if playing
                        .wait_for(|now| now.session_id.is_some())
                        .await
                        .is_err()
                    {
                        std::future::pending::<()>().await;
                    }
                };
                tokio::select! {
                    page = page => break page?,
                    () = starts => {}
                }
            };
            received += items.len();
            let before = seen.len();
            seen.extend(
                items
                    .iter()
                    .map(|item| (item.kind.clone(), item.id.clone())),
            );
            let has_new = seen.len() > before;
            let (lists, saved_as) = (self.clone(), key.clone());
            let saving =
                tokio::task::spawn_blocking(move || lists.save(&saved_as, items, since)).await;
            if let Ok(result) = saving {
                result?;
            }
            sleep(pace.between).await;
            if !has_new || !due.can_skip {
                break;
            }
        }
        let _held = self.era.hold(since)?;
        self.index.finish_reading(key, now())?;
        self.index.tidy(now())?;
        Ok(())
    }

    fn in_use(&self, key: &ListKey) -> Result<Option<InstalledAddon>, AppError> {
        let mut enabled = self.addons.enabled()?.into_iter();
        Ok(enabled.find(|addon| addon.install_id == key.install_id))
    }

    async fn page(
        &self,
        addon: &InstalledAddon,
        key: &ListKey,
        skip: usize,
    ) -> Result<Vec<model::MetaPreview>, AppError> {
        let mut request = Request::new("catalog", &key.kind, &key.catalog_id);
        if skip > 0 {
            request.extra.push(("skip".to_owned(), skip.to_string()));
        }
        let transport = self.addons.transport(&addon.input);
        let reply = timeout(LIMIT, transport.get(&request)).await;
        let reply = reply.map_err(|_| TransportError::Timeout)??;
        Ok(parse_catalog(&reply.body)?)
    }
}

pub fn key(install_id: &str, catalog: &Catalog) -> ListKey {
    ListKey {
        install_id: install_id.to_owned(),
        kind: catalog.kind.clone(),
        catalog_id: catalog.id.clone(),
    }
}

fn ids(addons: &[InstalledAddon]) -> Vec<String> {
    let ids = addons.iter().map(|addon| addon.install_id.clone());
    ids.collect()
}

/// Seconds since 1970.
fn now() -> i64 {
    now_ms() / 1000
}
