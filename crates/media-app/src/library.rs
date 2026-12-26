//! The user's titles: the library, watched marks and what to continue.

use std::{collections::BTreeMap, sync::Arc};

use media_core::{
    database::{Database, DatabaseError},
    library::{self, Library, SavedTitle, TitleInfo},
    model::{Meta, MetaPreview, PosterShape},
    playback::choose::video_label,
    watching::{progress, up_next, video_to_open},
};

use crate::{
    Emit,
    activity::{Activity, LibraryAction},
    api::{AppError, AppEvent, LibraryItem, Reply, TitleState, WatchItem, WatchState},
    browse::{Browser, preview},
    era::Era,
    recorder::now_ms,
    text::clean,
};

const MOST_TO_CONTINUE: usize = 50;

pub struct Shelf {
    library: Library,
    browser: Arc<Browser>,
    database: Database,
    activity: Arc<Activity>,
    emit: Emit,
    era: Arc<Era>,
}

/// What to save about a title. Without details, only its name is known.
pub fn title_info(kind: &str, id: &str, name: &str, meta: Option<&Meta>) -> TitleInfo {
    let preview = meta.map(|meta| &meta.preview);
    TitleInfo {
        kind: kind.to_owned(),
        id: id.to_owned(),
        name: clean(preview.map_or(name, |p| &p.name), 300),
        release_info: preview.and_then(|p| p.release_info.clone()),
        poster: preview.and_then(|p| p.poster.clone()),
        poster_shape: preview.map_or(PosterShape::Poster, |p| p.poster_shape),
        videos: meta.map_or(Vec::new(), |meta| meta.videos.clone()),
    }
}

impl Shelf {
    pub fn new(
        library: Library,
        browser: Arc<Browser>,
        database: Database,
        activity: Arc<Activity>,
        emit: Emit,
        era: Arc<Era>,
    ) -> Shelf {
        Shelf {
            library,
            browser,
            database,
            activity,
            emit,
            era,
        }
    }

    /// The library, and what to continue.
    pub fn items(&self) -> Result<(Vec<LibraryItem>, Vec<WatchItem>), DatabaseError> {
        let today = self.database.today()?;
        let titles = self.library.titles()?;
        let mut next: Vec<_> = titles
            .iter()
            .filter_map(|title| Some((title, up_next(title, &today)?)))
            .collect();
        next.sort_by_key(|(_, next)| std::cmp::Reverse(next.at));
        next.truncate(MOST_TO_CONTINUE);
        let next = next.into_iter().map(|(title, next)| WatchItem {
            meta: self.describe(title),
            video_id: next.video_id,
            label: next.label.map(|label| clean(&label, 300)),
            watch: next.watch.as_ref().map(state),
        });
        let continue_watching = next.collect();
        let library = titles
            .into_iter()
            .filter_map(|title| self.item(title, &today));
        Ok((library.collect(), continue_watching))
    }

    pub fn title_state(&self, kind: &str, id: &str) -> Result<TitleState, DatabaseError> {
        let saved = self.library.title(kind, id)?;
        let watch = saved.as_ref().map_or(&[][..], |title| &title.watch);
        let videos = watch.iter().map(|w| (w.video_id.clone(), state(w)));
        Ok(TitleState {
            meta_kind: kind.to_owned(),
            meta_id: id.to_owned(),
            in_library: saved.as_ref().is_some_and(|title| title.added_at.is_some()),
            videos: BTreeMap::from_iter(videos),
        })
    }

    pub async fn set_in_library(
        &self,
        kind: &str,
        id: &str,
        name: &str,
        added: bool,
    ) -> Result<Reply, AppError> {
        let since = self.era.now();
        let info = if added {
            self.unknown(kind, id, name).await?
        } else {
            None
        };
        {
            let _held = self.era.hold(since)?;
            if let Some(info) = info {
                self.library.remember(&info)?;
            }
            self.library.set_added(kind, id, added, now_ms())?;
        }
        let action = if added {
            LibraryAction::Add
        } else {
            LibraryAction::Remove
        };
        self.activity.library(action, kind, id);
        self.changed(kind, id)?;
        Ok(Reply::Done)
    }

    pub async fn set_watched(
        &self,
        kind: &str,
        id: &str,
        name: &str,
        video_ids: &[String],
        watched: bool,
    ) -> Result<Reply, AppError> {
        let since = self.era.now();
        let info = if watched {
            self.unknown(kind, id, name).await?
        } else {
            None
        };
        {
            let _held = self.era.hold(since)?;
            if let Some(info) = info {
                self.library.remember(&info)?;
            }
            self.library
                .set_watched(kind, id, video_ids, watched, now_ms())?;
        }
        // A film is its own only video, which goes without saying.
        let episodes = if video_ids == [id] { &[] } else { video_ids };
        let action = if watched {
            LibraryAction::Watched(episodes)
        } else {
            LibraryAction::Unwatched(episodes)
        };
        self.activity.library(action, kind, id);
        self.changed(kind, id)?;
        Ok(Reply::Done)
    }

    pub fn remove_from_continue(&self, kind: &str, id: &str) -> Result<Reply, AppError> {
        self.library.hide(kind, id, now_ms())?;
        self.changed(kind, id)?;
        Ok(Reply::Done)
    }

    /// The library stays.
    pub fn clear_history(&self) -> Result<(), DatabaseError> {
        let mut titles = self.library.titles()?;
        titles.retain(|title| !title.watch.is_empty());
        self.library.clear_history()?;
        for SavedTitle { info, .. } in titles {
            let state = self.title_state(&info.kind, &info.id)?;
            (self.emit)(AppEvent::TitleStateChanged { state });
        }
        self.lists_changed()
    }

    /// Keeps a saved title up to date once an addon has described it.
    pub async fn described(&self, kind: &str, id: &str) -> Result<(), AppError> {
        let Some(old) = self.library.title(kind, id)? else {
            return Ok(());
        };
        let details = self.browser.details(kind, id).await;
        // It may have been forgotten in the meantime.
        if self.library.title(kind, id)?.is_none() {
            return Ok(());
        }
        if let Some(details) = details {
            let info = title_info(kind, id, "", Some(&details.meta));
            self.library.remember(&info)?;
            if self
                .library
                .title(kind, id)?
                .is_some_and(|new| new.info != old.info)
            {
                self.changed(kind, id)?;
            }
        }
        Ok(())
    }

    /// Tells the interface about a title and about the lists it may be in.
    pub fn changed(&self, kind: &str, id: &str) -> Result<(), DatabaseError> {
        let state = self.title_state(kind, id)?;
        (self.emit)(AppEvent::TitleStateChanged { state });
        self.lists_changed()
    }

    fn lists_changed(&self) -> Result<(), DatabaseError> {
        let (library, continue_watching) = self.items()?;
        (self.emit)(AppEvent::LibraryChanged {
            library,
            continue_watching,
        });
        Ok(())
    }

    /// `None` for titles that are only watched, not in the library.
    fn item(&self, mut title: SavedTitle, today: &str) -> Option<LibraryItem> {
        let added_at = title.added_at?;
        // Only matters for what to continue.
        title.hidden_at = None;
        let progress = progress(&title, today);
        let videos = &title.info.videos;
        let (next_video_id, next_label, watch) = match up_next(&title, today) {
            Some(next) => (Some(next.video_id), next.label, next.watch),
            None if title.watch.is_empty() => {
                let first = video_to_open(videos, &[], today);
                let label = first.filter(|_| videos.len() > 1).map(video_label);
                let id = first.map_or(&title.info.id, |video| &video.id);
                (Some(id.clone()), label, None)
            }
            None => (None, None, None),
        };
        Some(LibraryItem {
            meta: self.describe(&title),
            added_at,
            watched_at: title.watch.iter().map(|w| w.updated_at).max(),
            progress: progress.into(),
            next_video_id,
            next_label: next_label.map(|label| clean(&label, 300)),
            watch: watch.as_ref().map(state),
        })
    }

    /// With the picture from a list, in case it has none or that one is gone.
    fn describe(&self, title: &SavedTitle) -> crate::api::MetaPreview {
        let info = &title.info;
        let mut shown = preview(&MetaPreview {
            id: info.id.clone(),
            kind: info.kind.clone(),
            name: info.name.clone(),
            poster: info.poster.clone(),
            poster_shape: info.poster_shape,
            release_info: info.release_info.clone(),
            imdb_rating: None,
            genres: Vec::new(),
            description: None,
        });
        if let Some((poster, shape)) = self.browser.list_picture(&info.kind, &info.id) {
            if shown.poster.is_none() {
                shown.poster = Some(poster);
                shown.poster_shape = shape.into();
            } else if shown.poster.as_ref() != Some(&poster) {
                shown.other_poster = Some(poster);
            }
        }
        shown
    }

    /// What to save about a title that is not saved yet.
    async fn unknown(
        &self,
        kind: &str,
        id: &str,
        name: &str,
    ) -> Result<Option<TitleInfo>, AppError> {
        if self.library.title(kind, id)?.is_some() {
            return Ok(None);
        }
        let details = self.browser.details(kind, id).await;
        let meta = details.as_ref().map(|details| &*details.meta);
        Ok(Some(title_info(kind, id, name, meta)))
    }
}

fn state(state: &library::WatchState) -> WatchState {
    WatchState {
        position_ms: state.position_ms,
        duration_ms: state.duration_ms,
        watched: state.watched,
        updated_at: state.updated_at,
    }
}
