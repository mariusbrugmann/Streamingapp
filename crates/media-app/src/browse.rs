//! Catalog rows, paging, search and title details.

use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    sync::{Arc, Mutex},
    time::Duration,
};

use media_core::{
    manifest::Catalog,
    model::{self, parse_catalog, parse_meta},
    registry::InstalledAddon,
    transport::{Request, TransportError},
};
use serde_json::Value;
use tokio::{
    sync::Semaphore,
    task::JoinSet,
    time::{Instant, timeout},
};

use crate::{
    Emit,
    addons::Addons,
    api::{
        AppError, AppEvent, CatalogRow, ErrorCode, LoadStatus, Meta, MetaLink, MetaPreview, Reply,
        Trailer, Video,
    },
    links,
    lists::{self, Lists},
    lock,
    text::{clean, image, is_clean},
};

const LIMIT: Duration = Duration::from_secs(10);
const ROWS_AT_ONCE: usize = 8;
const REUSE_FOR: Duration = Duration::from_secs(300);
const MAX_KEPT: usize = 200;

pub struct Browser {
    fetcher: Arc<Fetcher>,
    home: Arc<Mutex<Rows>>,
    search: Arc<Mutex<Rows>>,
    paging: Mutex<Paging>,
    /// The latest details, so that opening a title never asks for them twice. Missing ones
    /// could not be found.
    details: Mutex<VecDeque<(Asked, Option<Details>)>>,
}

/// What an addon says about a title.
#[derive(Clone)]
pub struct Details {
    pub meta: Arc<model::Meta>,
    pub install_id: String,
    /// Only a list has this title.
    pub from_list: bool,
    /// Another addon may have more about it, but could not be asked now.
    pub incomplete: bool,
}

/// One page of a catalog.
#[derive(Clone)]
pub struct Page {
    pub kind: String,
    pub id: String,
    pub genre: Option<String>,
    pub skip: u32,
}

/// The rows of the latest request of one kind. Replacing it cancels what still runs.
struct Rows {
    request_id: String,
    rows: HashMap<String, Source>,
    tasks: JoinSet<()>,
    event: fn(String, CatalogRow) -> AppEvent,
}

/// Where a row comes from.
#[derive(Clone)]
struct Source {
    row_id: String,
    addon: Arc<InstalledAddon>,
    catalog: Catalog,
    request: Request,
}

/// A profile, and the kind and ID of a title.
type Asked = (i64, String, String);

/// Which titles each page of the catalog being read has shown.
#[derive(Default)]
struct Paging {
    catalog: Option<(String, Request)>,
    pages: BTreeMap<u32, Vec<String>>,
}

impl Browser {
    pub fn new(addons: Arc<Addons>, lists: Arc<Lists>, emit: Emit) -> Browser {
        let rows = |event| {
            Arc::new(Mutex::new(Rows {
                request_id: String::new(),
                rows: HashMap::new(),
                tasks: JoinSet::new(),
                event,
            }))
        };
        Browser {
            fetcher: Arc::new(Fetcher {
                addons,
                lists,
                emit,
                running: Mutex::default(),
                kept: Mutex::default(),
            }),
            home: rows(|request_id, row| AppEvent::CatalogRowChanged { request_id, row }),
            search: rows(|request_id, group| AppEvent::SearchGroupChanged { request_id, group }),
            paging: Mutex::default(),
            details: Mutex::default(),
        }
    }

    /// Drops everything addons have said.
    pub fn forget(&self) {
        for slot in [&self.home, &self.search] {
            let mut rows = lock(slot);
            rows.request_id.clear();
            rows.rows.clear();
            rows.tasks.abort_all();
        }
        *lock(&self.paging) = Paging::default();
        lock(&self.details).clear();
        lock(&self.fetcher.kept).clear();
    }

    pub fn home(&self, request_id: String) -> Result<Reply, AppError> {
        let sources = self.sources(Catalog::needs_nothing, None)?;
        let rows = self.start(&self.home, request_id, sources);
        Ok(Reply::Home { rows })
    }

    pub fn search(&self, request_id: String, text: &str) -> Result<Reply, AppError> {
        let text = text.trim();
        let sources = if text.is_empty() {
            Vec::new()
        } else {
            self.sources(Catalog::can_search, Some(("search", text)))?
        };
        let groups = self.start(&self.search, request_id, sources);
        Ok(Reply::Search { groups })
    }

    pub fn retry(&self, request_id: &str, row_id: &str) -> Result<Reply, AppError> {
        for slot in [&self.home, &self.search] {
            let mut rows = lock(slot);
            if rows.request_id != request_id {
                continue;
            }
            if let Some(source) = rows.rows.get(row_id).cloned() {
                if !self.fetcher.addons.find(&source.addon.install_id)?.enabled {
                    break;
                }
                let event = rows.event;
                (self.fetcher.emit)(event(request_id.to_owned(), source.row(None)));
                self.load(slot, &mut rows, source);
                return Ok(Reply::Done);
            }
        }
        Err(AppError::new(
            ErrorCode::NotFound,
            "That row is no longer shown.",
        ))
    }

    pub async fn catalog(&self, install_id: &str, page: Page) -> Result<Reply, AppError> {
        let addon = self.fetcher.addons.find(install_id)?;
        let listed = &addon.manifest.catalogs;
        let catalog = listed
            .iter()
            .find(|catalog| catalog.kind == page.kind && catalog.id == page.id)
            .ok_or_else(|| {
                AppError::new(ErrorCode::NotFound, "The addon no longer has this list.")
            })?;
        let mut request = Request::new("catalog", &page.kind, &page.id);
        let first = || catalog.genres().first().filter(|_| catalog.needs_genre());
        if let Some(genre) = page.genre.or_else(|| first().cloned()) {
            request.extra.push(("genre".to_owned(), genre));
        }
        let whole = request.clone();
        if page.skip > 0 {
            request
                .extra
                .push(("skip".to_owned(), page.skip.to_string()));
        }
        let since = self.fetcher.lists.now();
        let body = self.fetcher.get(&addon, &request).await?;
        let all = parse_catalog(&body)?;
        let key = lists::key(install_id, catalog);
        self.fetcher.lists.keep(key, all.clone(), since);
        let next_skip = page
            .skip
            .saturating_add(u32::try_from(all.len()).unwrap_or(u32::MAX));

        let mut paging = lock(&self.paging);
        let key = Some((install_id.to_owned(), whole));
        if paging.catalog != key {
            *paging = Paging {
                catalog: key,
                pages: BTreeMap::new(),
            };
        }
        let shown: HashSet<&String> = paging.pages.range(..page.skip).flat_map(|p| p.1).collect();
        let mut items = previews(&all);
        items.retain(|item| !shown.contains(&item.id));
        let ids = items.iter().map(|item| item.id.clone()).collect();
        paging.pages.insert(page.skip, ids);
        Ok(Reply::Catalog {
            has_more: catalog.can_skip() && !items.is_empty(),
            items,
            next_skip,
        })
    }

    pub async fn meta(&self, kind: &str, id: &str) -> Result<Reply, AppError> {
        let title = self.asked(kind, id)?;
        let found = self.look_up(kind, id).await;
        let mut details = lock(&self.details);
        details.retain(|(other, _)| *other != title);
        details.push_front((title, found.as_ref().ok().cloned()));
        details.truncate(4);
        let found = found?;
        let meta = Box::new(describe(&found));
        Ok(Reply::Meta { meta })
    }

    /// What the last request for this title found, or else what is found now. A failed one is
    /// not repeated, because its sources would have to wait for it again.
    pub async fn details(&self, kind: &str, id: &str) -> Option<Details> {
        let title = self.asked(kind, id).ok()?;
        let shown = lock(&self.details)
            .iter()
            .find(|(other, _)| *other == title)
            .map(|(_, found)| found.clone());
        match shown {
            Some(found) => found,
            None => self.look_up(kind, id).await.ok(),
        }
    }

    /// Finds the picture that a list has for a title.
    pub fn list_pictures(&self) -> impl Fn(&str, &str) -> Option<Picture> {
        let find = self.fetcher.lists.finder();
        move |kind, id| picture(find(kind, id)?.1)
    }

    /// Another profile may have other addons to ask about it.
    fn asked(&self, kind: &str, id: &str) -> Result<Asked, AppError> {
        let profile = self.fetcher.addons.registry.active_profile()?;
        Ok((profile, kind.to_owned(), id.to_owned()))
    }

    async fn look_up(&self, kind: &str, id: &str) -> Result<Details, AppError> {
        let candidates = self.fetcher.addons.for_details(kind, id)?;
        let mut message = match candidates.is_empty() {
            true => "No installed addon has details about this title.",
            false => "Details about this title were not found.",
        };
        let mut failed = false;
        let request = Request::new("meta", kind, id);
        for addon in candidates {
            let found = self.fetcher.get(&addon, &request).await;
            match found.and_then(|body| parse_meta(&body)) {
                Ok(Some(mut meta)) => {
                    let shown = &mut meta.preview;
                    if shown.poster.as_deref().and_then(image).is_none()
                        && let Some((poster, shape)) = self.fetcher.picture(kind, id)
                    {
                        shown.poster = Some(poster);
                        shown.poster_shape = shape;
                    }
                    return Ok(Details {
                        meta: Arc::new(meta),
                        install_id: addon.install_id,
                        from_list: false,
                        incomplete: false,
                    });
                }
                Ok(None) | Err(TransportError::Status(404)) => {}
                Err(_) => failed = true,
            }
        }
        if let Some((install_id, preview)) = self.fetcher.lists.find(kind, id) {
            // Its ID is enough to ask for sources. Other kinds need those of their episodes.
            if matches!(kind, "movie" | "tv") {
                return Ok(Details {
                    meta: Arc::new(preview.into()),
                    install_id,
                    from_list: true,
                    incomplete: failed,
                });
            }
            if kind == "series" && !failed {
                message = "None of your addons knows the episodes of this series.";
            }
        }
        Err(AppError {
            retryable: failed,
            ..AppError::new(ErrorCode::NotFound, message)
        })
    }

    /// One source for each wanted catalog, in the user's order.
    fn sources(
        &self,
        wanted: fn(&Catalog) -> bool,
        extra: Option<(&str, &str)>,
    ) -> Result<Vec<Source>, AppError> {
        let mut sources = Vec::new();
        for addon in self.fetcher.addons.enabled()? {
            let addon = Arc::new(addon);
            for (index, catalog) in addon.manifest.catalogs.iter().enumerate() {
                if !wanted(catalog) || !is_clean(&catalog.kind) {
                    continue;
                }
                let mut request = Request::new("catalog", &catalog.kind, &catalog.id);
                request.extra = extra
                    .iter()
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                    .collect();
                sources.push(Source {
                    row_id: format!("{}:{index}", addon.install_id),
                    addon: addon.clone(),
                    catalog: catalog.clone(),
                    request,
                });
            }
        }
        Ok(sources)
    }

    /// Shows what is already known and asks for the rest.
    fn start(
        &self,
        slot: &Arc<Mutex<Rows>>,
        request_id: String,
        sources: Vec<Source>,
    ) -> Vec<CatalogRow> {
        let mut rows = lock(slot);
        rows.request_id = request_id;
        rows.rows.clear();
        rows.tasks = JoinSet::new();
        let mut out = Vec::new();
        for source in sources {
            let kept = self.fetcher.kept(&source.addon, &source.request);
            let row = source.row(kept.as_ref().map(|body| Ok(body.clone())));
            out.push(self.fetcher.without_shown(&source, row));
            rows.rows.insert(source.row_id.clone(), source.clone());
            if kept.is_none() {
                self.load(slot, &mut rows, source);
            }
        }
        out
    }

    fn load(&self, slot: &Arc<Mutex<Rows>>, rows: &mut Rows, source: Source) {
        let (fetcher, slot) = (self.fetcher.clone(), slot.clone());
        let request_id = rows.request_id.clone();
        rows.tasks.spawn(async move {
            let since = fetcher.lists.now();
            let result = fetcher.get_in_turn(&source.addon, &source.request).await;
            // What a search found belongs to no list.
            if let (Ok(body), None) = (&result, source.searched())
                && let Ok(all) = parse_catalog(body)
            {
                let key = lists::key(&source.addon.install_id, &source.catalog);
                fetcher.lists.keep(key, all, since);
            }
            let row = fetcher.without_shown(&source, source.row(Some(result)));
            // Checked under the lock, so nothing about a replaced request gets out.
            let rows = lock(&slot);
            if rows.request_id == request_id {
                (fetcher.emit)((rows.event)(request_id, row));
            }
        });
    }
}

impl Source {
    fn searched(&self) -> Option<&str> {
        let extra = self.request.extra.iter();
        let mut texts = extra.filter(|(name, _)| name == "search");
        texts.next().map(|(_, text)| text.as_str())
    }

    /// Still loading without a result.
    fn row(&self, result: Option<Result<Arc<Value>, TransportError>>) -> CatalogRow {
        let result = result.map(|body| parse_catalog(&*body?));
        let (status, items, message) = match result {
            None => (LoadStatus::Loading, Vec::new(), None),
            Some(Ok(all)) => {
                let items = previews(&all);
                let status = if items.is_empty() {
                    LoadStatus::Empty
                } else {
                    LoadStatus::Ready
                };
                (status, items, None)
            }
            Some(Err(error)) => (LoadStatus::Error, Vec::new(), Some(error.to_string())),
        };
        CatalogRow {
            row_id: self.row_id.clone(),
            install_id: self.addon.install_id.clone(),
            addon_name: clean(&self.addon.manifest.name, 200),
            catalog_name: clean(&self.catalog.name, 200),
            kind: self.catalog.kind.clone(),
            catalog_id: self.catalog.id.clone(),
            status,
            items,
            message,
        }
    }
}

type Key = (String, Request);
/// Its address and shape.
pub type Picture = (String, model::PosterShape);

/// Asks addons for catalogs and details and remembers the answers.
struct Fetcher {
    addons: Arc<Addons>,
    lists: Arc<Lists>,
    emit: Emit,
    /// Room for the row requests of each addon, so that one that hangs only holds up itself.
    running: Mutex<HashMap<String, Arc<Semaphore>>>,
    kept: Mutex<HashMap<Key, (Instant, Arc<Value>)>>,
}

impl Fetcher {
    /// Leaves out of a search what the lists already have.
    fn without_shown(&self, source: &Source, mut row: CatalogRow) -> CatalogRow {
        if let Some(text) = source.searched().filter(|_| !row.items.is_empty()) {
            let shown = self.lists.shown(text);
            row.items
                .retain(|item| !shown.contains(&(item.kind.clone(), item.id.clone())));
        }
        row
    }

    /// For rows, of which there can be many: only a few requests at a time.
    async fn get_in_turn(
        &self,
        addon: &InstalledAddon,
        request: &Request,
    ) -> Result<Arc<Value>, TransportError> {
        let room = lock(&self.running)
            .entry(addon.install_id.clone())
            .or_insert_with(|| Arc::new(Semaphore::new(ROWS_AT_ONCE)))
            .clone();
        // Never closed, so this cannot fail.
        let _running = room.acquire().await;
        self.get(addon, request).await
    }

    async fn get(
        &self,
        addon: &InstalledAddon,
        request: &Request,
    ) -> Result<Arc<Value>, TransportError> {
        if let Some(body) = self.kept(addon, request) {
            return Ok(body);
        }
        let transport = self.addons.transport(&addon.input);
        let reply = timeout(LIMIT, transport.get(request))
            .await
            .map_err(|_| TransportError::Timeout)??;
        let body = Arc::new(reply.body);
        let lifetime = reply.max_age.unwrap_or(REUSE_FOR);
        let now = Instant::now();
        if let Some(until) = now.checked_add(lifetime).filter(|until| *until > now) {
            let mut kept = lock(&self.kept);
            kept.retain(|_, (until, _)| *until > now);
            if kept.len() >= MAX_KEPT {
                kept.clear();
            }
            let key = (addon.install_id.clone(), request.clone());
            kept.insert(key, (until, body.clone()));
        }
        Ok(body)
    }

    /// The picture under which an open title was shown before.
    fn picture(&self, kind: &str, id: &str) -> Option<Picture> {
        let listed = self.lists.find(kind, id);
        listed.and_then(|(_, item)| picture(item)).or_else(|| {
            let kept = lock(&self.kept);
            let shown = kept.iter().filter(|((_, r), _)| r.resource == "catalog");
            shown
                .flat_map(|(_, (_, body))| parse_catalog(body).unwrap_or_default())
                .filter(|item| item.kind == kind && item.id == id)
                .find_map(picture)
        })
    }

    fn kept(&self, addon: &InstalledAddon, request: &Request) -> Option<Arc<Value>> {
        let key = (addon.install_id.clone(), request.clone());
        let kept = lock(&self.kept);
        let (until, body) = kept.get(&key)?;
        (Instant::now() < *until).then(|| body.clone())
    }
}

fn picture(item: model::MetaPreview) -> Option<Picture> {
    let address = item.poster.as_deref().and_then(image)?;
    Some((address, item.poster_shape))
}

/// Each title once, however often the addon lists it. One whose type cannot be shown is
/// left out, because the type must go back to the addon unchanged.
fn previews(all: &[model::MetaPreview]) -> Vec<MetaPreview> {
    let mut seen = HashSet::new();
    all.iter()
        .filter(|item| is_clean(&item.kind) && seen.insert(&item.id))
        .map(preview)
        .collect()
}

pub fn preview(item: &model::MetaPreview) -> MetaPreview {
    MetaPreview {
        id: item.id.clone(),
        kind: item.kind.clone(),
        name: clean(&item.name, 300),
        poster: item.poster.as_deref().and_then(image),
        other_poster: None,
        poster_shape: item.poster_shape.into(),
        release_info: short(&item.release_info),
        imdb_rating: short(&item.imdb_rating),
        genres: list(&item.genres),
        description: long(&item.description),
    }
}

fn describe(details: &Details) -> Meta {
    let meta = &details.meta;
    Meta {
        preview: preview(&meta.preview),
        background: meta.background.as_deref().and_then(image),
        logo: meta.logo.as_deref().and_then(image),
        runtime: short(&meta.runtime),
        cast: list(&meta.cast),
        directors: list(&meta.directors),
        country: short(&meta.country),
        language: short(&meta.language),
        awards: long(&meta.awards),
        links: meta
            .links
            .iter()
            .map(|link| MetaLink {
                name: clean(&link.name, 200),
                category: clean(&link.category, 50),
                destination: links::web(&link.url).and_then(|url| links::site(&url)),
            })
            .collect(),
        trailers: meta
            .trailers
            .iter()
            .map(|id| Trailer {
                youtube_id: id.clone(),
            })
            .collect(),
        videos: meta.videos.iter().map(video).collect(),
        default_video_id: meta.default_video_id.clone(),
        source_addon_id: details.install_id.clone(),
        from_list: details.from_list,
        incomplete: details.incomplete,
    }
}

fn video(video: &model::Video) -> Video {
    Video {
        id: video.id.clone(),
        title: clean(&video.title, 300),
        season: video.season,
        episode: video.episode,
        released: short(&video.released),
        thumbnail: video.thumbnail.as_deref().and_then(image),
        overview: long(&video.overview),
    }
}

fn short(text: &Option<String>) -> Option<String> {
    text.as_deref().map(|text| clean(text, 100))
}

fn long(text: &Option<String>) -> Option<String> {
    text.as_deref().map(|text| clean(text, 5000))
}

fn list(texts: &[String]) -> Vec<String> {
    texts.iter().map(|text| clean(text, 200)).collect()
}
