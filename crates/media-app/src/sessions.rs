//! Titles whose sources are being collected or played.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use media_core::{
    database::Database,
    library::Library,
    model::{Meta, StreamSource, Video},
    playback::{
        Engine, OpenTitle, PlaybackPhase, PlaybackSnapshot, TitleOpener, TorrentUse,
        TrackPreference,
        choose::{first_video, previous_video, video_label},
    },
    player::{FailReason, TorrentSource},
    prepare::{Preparer, Tester},
    probe::Prober,
    ranking::{self, Filters, Health, Plays, Probe, RankContext, Ranked, health},
    registry::InstalledAddon,
    router::{Phase, RouterAddon, SessionSnapshot, StreamRouter, StreamSession},
    watching::{resume_ms, video_to_open},
};
use tokio::time::timeout;
use url::Url;

use crate::{
    Emit,
    addons::Addons,
    api::{
        AddonProgress, AppError, AppEvent, Command, ErrorCode, NextEpisode, PlaybackSettings,
        PlayerSnapshot, PlayingTitle, Reply, Settings, SourceStatus, StreamItem, StreamKind,
        StreamSessionView,
    },
    browse::Browser,
    journal::{Journal, describe_source},
    library::title_info,
    links, lock,
    player::Reporter,
    recorder::{Recorder, Watching},
    subtitles::{SourceInfo, Subtitles},
    text::{clean, clean_without_links, image, runtime},
};

pub struct Sessions {
    titles: Arc<Titles>,
    browser: Arc<Browser>,
    engine: Arc<Engine>,
    recorder: Arc<Recorder>,
    subtitles: Arc<Subtitles>,
    reporter: Arc<Reporter>,
    database: Database,
}

/// Every open title. Shared with the playback engine, which opens next episodes itself.
pub struct Titles {
    addons: Arc<Addons>,
    router: StreamRouter,
    prober: Arc<dyn Prober>,
    torrents: Arc<dyn TorrentSource>,
    display_height: u16,
    library: Library,
    /// For every title. Always changed while `open` is locked.
    filters: Mutex<Filters>,
    plays: Mutex<Plays>,
    playback: Mutex<PlaybackSettings>,
    journal: Arc<Journal>,
    emit: Emit,
    open: Mutex<Open>,
}

#[derive(Default)]
struct Open {
    entries: HashMap<String, Entry>,
    /// The session last sent to the engine, until it is stopped.
    playing: Option<String>,
}

struct Entry {
    show: Arc<Show>,
    video_id: String,
    session: Arc<StreamSession>,
    /// Given to the engine with the title, so a second start needs a new one.
    preparer: Option<Preparer>,
    /// Of the newest preparer.
    tester: Tester,
    context: RankContext,
    page_open: bool,
    /// Set for a next episode: the session that was playing when it was opened.
    after: Option<String>,
}

/// The film or series a video belongs to.
struct Show {
    kind: String,
    id: String,
    name: String,
    /// Missing when no addon knows the title. Its sources may still be found.
    meta: Option<Arc<Meta>>,
    /// The addon the details came from.
    install_id: Option<String>,
}

struct Opener {
    titles: Arc<Titles>,
    show: Arc<Show>,
}

impl TitleOpener for Opener {
    fn open(&self, video_id: &str, context: RankContext) -> OpenTitle {
        let after = lock(&self.titles.open).playing.clone();
        self.titles
            .open_quietly(&self.show, video_id, context, after)
    }
}

impl Show {
    fn videos(&self) -> &[Video] {
        self.meta.as_ref().map_or(&[], |meta| &meta.videos)
    }

    fn runtime(&self) -> Option<Duration> {
        runtime(self.meta.as_ref()?.runtime.as_deref()?)
    }

    fn describe(&self, video_id: &str) -> PlayingTitle {
        let episodes = self.videos();
        let label = episodes
            .iter()
            .find(|video| episodes.len() > 1 && video.id == video_id)
            .map(|video| clean(&video_label(video), 300));
        let artwork = self.meta.as_ref().and_then(|meta| {
            let background = meta.background.as_deref().and_then(image);
            background.or_else(|| meta.preview.poster.as_deref().and_then(image))
        });
        PlayingTitle {
            meta_id: self.id.clone(),
            meta_kind: self.kind.clone(),
            video_id: video_id.to_owned(),
            name: self.name.clone(),
            label,
            artwork,
        }
    }
}

impl Open {
    /// Drops every title that is neither on a page, nor playing, nor about to follow.
    fn tidy(&mut self) {
        let playing = self.playing.clone();
        self.entries.retain(|id, entry| {
            let is_next = playing.is_some() && entry.after == playing;
            entry.page_open || playing.as_ref() == Some(id) || is_next
        });
    }
}

impl Titles {
    pub fn new(
        addons: Arc<Addons>,
        router: StreamRouter,
        (prober, torrents): (Arc<dyn Prober>, Arc<dyn TorrentSource>),
        display_height: u16,
        library: Library,
        journal: Arc<Journal>,
        emit: Emit,
    ) -> Result<Titles, AppError> {
        let filters = addons.filters()?;
        Ok(Titles {
            addons,
            router,
            prober,
            torrents,
            display_height,
            library,
            filters: Mutex::new(filters),
            plays: Mutex::default(),
            playback: Mutex::default(),
            journal,
            emit,
            open: Mutex::default(),
        })
    }

    /// Notes when the engine has moved on to the next episode.
    pub fn follow(&self, session_id: Option<&str>) {
        let mut open = lock(&self.open);
        let Some(id) = session_id else { return };
        let is_next = open
            .entries
            .get(id)
            .is_some_and(|entry| entry.after.is_some() && entry.after == open.playing);
        if is_next {
            open.playing = Some(id.to_owned());
            open.tidy();
        }
    }

    /// What is playing, and the episode before it.
    pub fn playing(&self, session_id: Option<&str>) -> (Option<PlayingTitle>, Option<NextEpisode>) {
        let open = lock(&self.open);
        let Some(entry) = session_id.and_then(|id| open.entries.get(id)) else {
            return (None, None);
        };
        let previous = previous_video(entry.show.videos(), &entry.video_id);
        let previous = previous.map(|video| NextEpisode {
            video_id: video.id.clone(),
            label: clean(&video_label(video), 300),
            starts_in_ms: None,
        });
        (Some(entry.show.describe(&entry.video_id)), previous)
    }

    /// What to save about the video behind a session.
    pub fn watching(&self, session_id: &str) -> Option<Watching> {
        let open = lock(&self.open);
        let entry = open.entries.get(session_id)?;
        Some(Watching {
            info: title_info(
                &entry.show.kind,
                &entry.show.id,
                &entry.show.name,
                entry.show.meta.as_deref(),
            ),
            has_details: entry.show.meta.is_some(),
            video_id: entry.video_id.clone(),
        })
    }

    /// What a source says that helps to find subtitles for it.
    pub fn source(&self, session_id: &str, stream_id: &str) -> Option<SourceInfo> {
        let open = lock(&self.open);
        let entry = open.entries.get(session_id)?;
        let updates = entry.session.updates();
        let session = updates.borrow();
        let mut streams = session.streams.iter().map(|ranked| &ranked.candidate);
        let candidate = streams.find(|candidate| candidate.stream_id == stream_id)?;
        let stream = &candidate.stream;
        let known = [
            ("videoHash", stream.video_hash.clone()),
            ("videoSize", stream.video_size.map(|size| size.to_string())),
            ("filename", stream.filename.clone()),
        ];
        let known = known.into_iter();
        Some(SourceInfo {
            kind: entry.show.kind.clone(),
            video_id: entry.video_id.clone(),
            addon_name: clean(candidate.addon_names.first().map_or("", |n| n), 200),
            extra: known
                .filter_map(|(name, value)| Some((name.to_owned(), value?)))
                .collect(),
            subtitles: stream.subtitles.clone(),
        })
    }

    /// What the log may say about a source of the title that plays.
    pub fn describe_source(&self, now: &PlaybackSnapshot, stream_id: &str) -> Option<String> {
        let open = lock(&self.open);
        let entry = open.entries.get(now.session_id.as_deref()?)?;
        let updates = entry.session.updates();
        let session = updates.borrow();
        let mut streams = session.streams.iter().map(|ranked| &ranked.candidate);
        let candidate = streams.find(|candidate| candidate.stream_id == stream_id)?;
        let source = &candidate.stream.source;
        let host = match source {
            StreamSource::Torrent { .. } => Some("torrent"),
            _ => source.host(),
        };
        let addon = candidate.addon_names.first().map_or("", |name| name);
        Some(describe_source(addon, host))
    }

    /// Where this video was left, in seconds.
    fn resume_at(&self, show: &Show, video_id: &str) -> f64 {
        // Starting at the beginning is better than not starting.
        let saved = self.library.title(&show.kind, &show.id).ok().flatten();
        saved.map_or(0.0, |title| {
            resume_ms(&title.watch, video_id) as f64 / 1000.0
        })
    }

    /// For titles in which the user chose no other.
    fn quality(&self) -> ranking::Quality {
        lock(&self.playback).quality.0
    }

    /// Tests nothing by itself until it is told to begin.
    fn preparer(&self, session: &Arc<StreamSession>) -> Preparer {
        let tests = lock(&self.playback).test_links;
        Preparer::new(session.clone(), self.prober.clone(), tests)
            .with_torrents(self.torrents.clone())
    }

    /// Hands new rules to the titles that are open.
    fn apply(&self, open: &mut Open) {
        for entry in open.entries.values_mut() {
            entry.context.filters = lock(&self.filters).clone();
            entry.context.plays = *lock(&self.plays);
            entry.session.set_context(entry.context.clone());
        }
    }

    fn context(&self, show: &Show) -> RankContext {
        RankContext {
            quality: self.quality(),
            display_height: self.display_height,
            runtime: show.runtime(),
            throughput_mbps: None,
            follow: None,
            filters: lock(&self.filters).clone(),
            plays: *lock(&self.plays),
        }
    }

    fn session(&self, show: &Show, video_id: &str, context: RankContext) -> Arc<StreamSession> {
        let with_transport = |addon: InstalledAddon| RouterAddon {
            transport: self.addons.transport(&addon.input),
            addon,
        };
        let own = show
            .videos()
            .iter()
            .find(|video| video.id == video_id)
            .and_then(|video| video.streams.clone())
            .filter(|streams| !streams.is_empty())
            .zip(show.install_id.as_deref())
            .and_then(|(streams, id)| Some((streams, self.addons.find(id).ok()?)));
        let session = if let Some((streams, addon)) = own {
            self.router
                .open_fixed(video_id, with_transport(addon), streams, context)
        } else {
            let mut addons = self.addons.enabled().unwrap_or_default();
            // Others would only fill the list with "does not cover this title".
            addons.retain(|a| a.manifest.resources.iter().any(|r| r.name == "stream"));
            let addons = addons.into_iter().map(with_transport).collect();
            self.router.open(&show.kind, video_id, addons, context)
        };
        self.report(&session);
        Arc::new(session)
    }

    /// Sends every change until the session is dropped.
    fn report(&self, session: &StreamSession) {
        let mut updates = session.updates();
        let (emit, journal) = (self.emit.clone(), self.journal.clone());
        tokio::spawn(async move {
            let mut last = Phase::Fetching;
            while updates.changed().await.is_ok() {
                let session = {
                    let now = updates.borrow_and_update();
                    if last != now.phase {
                        journal.answers(&now);
                    }
                    last = now.phase;
                    view(&now)
                };
                emit(AppEvent::StreamSessionChanged { session });
            }
        });
    }

    /// Opens an episode without testing its links yet.
    fn open_quietly(
        &self,
        show: &Arc<Show>,
        video_id: &str,
        mut context: RankContext,
        after: Option<String>,
    ) -> OpenTitle {
        context.runtime = show.runtime();
        let session = self.session(show, video_id, context.clone());
        let id = session.updates().borrow().session_id.clone();
        let preparer = self.preparer(&session);
        let entry = Entry {
            show: show.clone(),
            video_id: video_id.to_owned(),
            session: session.clone(),
            preparer: None,
            tester: preparer.tester(),
            context: context.clone(),
            page_open: false,
            after,
        };
        let mut open = lock(&self.open);
        // An earlier attempt at the same next episode was given up.
        open.entries.retain(|_, old| {
            old.page_open
                || old.after.is_none()
                || old.after != entry.after
                || old.video_id != video_id
        });
        open.entries.insert(id, entry);
        OpenTitle {
            preparer,
            session,
            runtime: context.runtime,
            context,
            resume_at: self.resume_at(show, video_id),
        }
    }

    /// Prepares an open title for the engine.
    fn take(&self, entry: &mut Entry, quality: ranking::Quality) -> OpenTitle {
        entry.context.quality = quality;
        // The last time it played, another quality may have been chosen.
        entry.session.set_context(entry.context.clone());
        let preparer = entry.preparer.take();
        let mut preparer = preparer.unwrap_or_else(|| self.preparer(&entry.session));
        preparer.begin();
        entry.tester = preparer.tester();
        OpenTitle {
            session: entry.session.clone(),
            preparer,
            runtime: entry.context.runtime,
            context: entry.context.clone(),
            resume_at: self.resume_at(&entry.show, &entry.video_id),
        }
    }
}

impl Sessions {
    pub fn new(
        titles: Arc<Titles>,
        browser: Arc<Browser>,
        engine: Arc<Engine>,
        recorder: Arc<Recorder>,
        subtitles: Arc<Subtitles>,
        reporter: Arc<Reporter>,
        database: Database,
    ) -> Result<Sessions, AppError> {
        if let Some(percent) = database.setting("volume")?.and_then(|v| v.parse().ok()) {
            engine.set_volume(percent);
        }
        if database.setting("muted")?.as_deref() == Some("true") {
            engine.set_muted(true);
        }
        let size = database.setting("subtitle_size")?;
        if let Some(percent) = size.and_then(|v| v.parse::<u16>().ok()) {
            engine.set_subtitle_scale(f64::from(percent) / 100.0);
        }
        Ok(Sessions {
            titles,
            browser,
            engine,
            recorder,
            subtitles,
            reporter,
            database,
        })
    }

    pub fn player(&self) -> PlayerSnapshot {
        self.reporter.now()
    }

    pub async fn dispatch(&self, command: Command) -> Result<Reply, AppError> {
        match command {
            Command::OpenStreamSession {
                meta_kind,
                meta_id,
                video_id,
                name,
            } => return self.open(meta_kind, meta_id, video_id, name).await,
            Command::LoadRemaining { session_id } => {
                self.with(&session_id, |entry| entry.session.load_remaining())?;
            }
            Command::RetryAddon {
                session_id,
                install_id,
            } => self.with(&session_id, |entry| entry.session.retry(&install_id))?,
            Command::CloseStreamSession { session_id } => {
                let mut open = lock(&self.titles.open);
                if let Some(entry) = open.entries.get_mut(&session_id) {
                    entry.page_open = false;
                }
                open.tidy();
            }
            Command::PlayBest {
                session_id,
                quality,
                from_start,
            } => {
                let quality = quality.map_or_else(|| self.titles.quality(), |quality| quality.0);
                self.play(&session_id, quality, |engine, title| {
                    let start = if from_start { 0.0 } else { title.resume_at };
                    engine.play_best(title, start);
                })?;
            }
            Command::TestSource {
                session_id,
                stream_id,
            } => self.test(&session_id, &stream_id)?,
            Command::PlayStream {
                session_id,
                stream_id,
            } => {
                let playing = lock(&self.titles.open).playing.clone();
                if playing.as_ref() == Some(&session_id) {
                    self.engine.switch_stream(&stream_id);
                } else {
                    self.play(&session_id, self.titles.quality(), |engine, title| {
                        let start = title.resume_at;
                        engine.play_stream(title, &stream_id, start);
                    })?;
                }
            }
            Command::TryNext => self.engine.try_next(),
            Command::Stop => self.stop(),
            Command::PlayNext => self.engine.play_next(),
            Command::PlayPrevious => self.play_previous()?,
            Command::CancelNext => self.engine.cancel_next(),
            Command::SetPaused { paused } => self.engine.set_paused(paused),
            Command::Seek { position_ms } => self.engine.seek_to(position_ms as f64 / 1000.0),
            Command::SetQuality { quality } => self.engine.set_quality(quality.0),
            Command::SetVolume { percent } => {
                self.engine.set_volume(percent);
                self.database
                    .set_setting("volume", &percent.min(100).to_string())?;
            }
            Command::SetMuted { muted } => {
                self.engine.set_muted(muted);
                self.database.set_setting("muted", &muted.to_string())?;
            }
            Command::SetSpeed { speed } => self.engine.set_speed(speed),
            Command::SelectAudio { track_id } => {
                self.subtitles.select_audio(&track_id)?;
            }
            Command::SelectSubtitle { track_id } => self.subtitles.select(track_id.as_deref())?,
            Command::AddSubtitleFile { name, content } => {
                self.subtitles.add_file(&name, &content)?;
            }
            Command::SetSubtitleDelay { delay_ms } => {
                self.engine.set_subtitle_delay(f64::from(delay_ms) / 1000.0);
            }
            Command::SetSubtitleSize { percent } => {
                let percent = percent.clamp(50, 300);
                self.engine.set_subtitle_scale(f64::from(percent) / 100.0);
                self.database
                    .set_setting("subtitle_size", &percent.to_string())?;
            }
            Command::DismissTorrentNotice => {
                let now = self.engine.updates().borrow().clone();
                let only_torrents = now.torrent_notice.is_some_and(|n| n.stream_id.is_none());
                let waiting =
                    matches!(now.phase, PlaybackPhase::Choosing | PlaybackPhase::Fallback);
                if only_torrents || waiting && now.chosen_by_user {
                    // Nothing plays, and nothing is left to wait for.
                    self.stop();
                } else {
                    self.engine.dismiss_torrent_notice();
                }
            }
            _ => unreachable!("App::dispatch handles every other command"),
        }
        Ok(Reply::Done)
    }

    pub fn stop(&self) {
        self.save();
        let mut open = lock(&self.titles.open);
        self.engine.stop();
        open.playing = None;
        open.tidy();
    }

    /// Stops, and closes the pages of all titles.
    pub fn close_all(&self) {
        self.stop();
        lock(&self.titles.open).entries.clear();
    }

    /// So that nothing about the last title arrives later.
    pub async fn wait_until_idle(&self) {
        let mut updates = self.engine.updates();
        let idle = updates.wait_for(|now| now.session_id.is_none());
        // A player that hangs must not keep anyone from deleting data.
        let _ = timeout(Duration::from_secs(2), idle).await;
    }

    /// Until nothing plays, however long the user takes.
    pub async fn wait_until_left(&self) {
        let mut updates = self.engine.updates();
        // It fails when the player is gone, and then nothing plays either.
        let _ = updates.wait_for(|now| now.session_id.is_none()).await;
    }

    /// As at the first start.
    pub fn reset(&self, settings: &Settings) {
        self.engine.set_volume(100);
        self.engine.set_muted(false);
        self.engine.set_speed(1.0);
        self.engine.set_subtitle_delay(0.0);
        self.engine.set_subtitle_scale(1.0);
        self.apply_settings(settings, None);
    }

    /// Open titles no longer prefer sources that started quickly before.
    pub fn forget_starts(&self) {
        for entry in lock(&self.titles.open).entries.values() {
            entry.session.forget_starts();
        }
    }

    /// Saves the position of what plays, as the last one.
    pub fn save(&self) {
        // The newest position may not have been reported yet.
        let now = self.engine.updates().borrow().clone();
        self.recorder.follow(&now, |id| self.titles.watching(id));
        self.recorder.leave();
    }

    /// Applies to every open title at once.
    pub fn set_filters(&self, filters: &Filters) {
        let mut open = lock(&self.titles.open);
        let filters = {
            let mut now = lock(&self.titles.filters);
            *now = Filters {
                allow_torrents: now.allow_torrents,
                ..filters.clone()
            };
            now.clone()
        };
        self.titles.apply(&mut open);
        // Last, because the engine may have changed the quality of its own titles.
        self.engine.set_filters(filters);
    }

    /// What plays keeps its quality, languages and tests. Everything else applies at once.
    pub fn apply_settings(&self, now: &Settings, before: Option<&Settings>) {
        *lock(&self.titles.playback) = now.playback.clone();
        let list = |languages: &[String]| {
            (!languages.is_empty()).then(|| TrackPreference::Languages(languages.to_vec()))
        };
        let languages = &now.languages;
        let subtitles = match languages.show_subtitles {
            true => list(&languages.subtitles),
            false => Some(TrackPreference::Off),
        };
        self.engine
            .prefer(list(&languages.audio), subtitles.clone());
        self.subtitles.prefer(subtitles);
        self.engine.set_autoplay(now.playback.autoplay_next);
        // Setting these again could disturb the picture.
        let decoding = |settings: &Settings| settings.playback.hardware_decoding;
        if before.map(decoding) != Some(decoding(now)) {
            self.engine.set_hardware_decoding(decoding(now));
        }
        if before.map(|b| b.subtitle_style) != Some(now.subtitle_style) {
            self.engine.set_subtitle_style(now.subtitle_style.into());
        }
        self.set_torrent_use(now.torrents.use_torrents.into());
    }

    /// What plays went the old way, so it cannot go on. The next start goes the new one.
    pub fn torrent_route_changed(&self) {
        self.engine.end_torrent(FailReason::ProxyChanged);
    }

    /// Applies to every open title at once, and to what plays.
    fn set_torrent_use(&self, torrents: TorrentUse) {
        let mut open = lock(&self.titles.open);
        lock(&self.titles.filters).allow_torrents = torrents != TorrentUse::Off;
        *lock(&self.titles.plays) = plays(torrents);
        self.titles.apply(&mut open);
        self.engine.set_torrent_use(torrents);
    }

    async fn open(
        &self,
        kind: String,
        id: String,
        video_id: Option<String>,
        name: String,
    ) -> Result<Reply, AppError> {
        // Without details the sources may still be found.
        let details = self.browser.details(&kind, &id).await;
        let (meta, install_id) = details.map(|d| (d.meta, d.install_id)).unzip();
        let name = meta.as_ref().map_or(name, |meta| meta.preview.name.clone());
        let today = self.database.today()?;
        let saved = self.titles.library.title(&kind, &id)?;
        let watch = saved.as_ref().map_or(&[][..], |title| &title.watch);
        let videos = meta.as_ref().map(|meta| &meta.videos);
        // Without details, the episodes known from before still help.
        let videos = videos.or(saved.as_ref().map(|title| &title.info.videos));
        let resumed = videos
            .filter(|_| !watch.is_empty())
            .and_then(|videos| Some(video_to_open(videos, watch, &today)?.id.clone()));
        let video_id = video_id
            .or(resumed)
            .or_else(|| meta.as_ref()?.default_video_id.clone())
            .or_else(|| Some(first_video(&meta.as_ref()?.videos, &today)?.id.clone()))
            .unwrap_or_else(|| id.clone());
        let show = Arc::new(Show {
            kind,
            id,
            name: clean(&name, 300),
            meta,
            install_id,
        });
        let context = self.titles.context(&show);
        let session = self.titles.session(&show, &video_id, context.clone());
        let mut preparer = self.titles.preparer(&session);
        preparer.begin();
        let entry = Entry {
            show,
            video_id,
            tester: preparer.tester(),
            preparer: Some(preparer),
            session: session.clone(),
            context,
            page_open: true,
            after: None,
        };
        let session = view(&session.updates().borrow());
        let mut open = lock(&self.titles.open);
        open.entries.insert(session.session_id.clone(), entry);
        Ok(Reply::Session { session })
    }

    /// The page that a source of this kind opens.
    pub fn web_link(&self, session_id: &str, stream_id: &str) -> Option<Url> {
        let open = lock(&self.titles.open);
        let updates = open.entries.get(session_id)?.session.updates();
        let session = updates.borrow();
        let mut streams = session.streams.iter().map(|ranked| &ranked.candidate);
        match &streams.find(|c| c.stream_id == stream_id)?.stream.source {
            StreamSource::External { url } => Some(url.clone()),
            _ => None,
        }
    }

    fn with(&self, session_id: &str, act: impl FnOnce(&Entry)) -> Result<(), AppError> {
        let open = lock(&self.titles.open);
        act(open.entries.get(session_id).ok_or_else(not_open)?);
        Ok(())
    }

    fn test(&self, session_id: &str, stream_id: &str) -> Result<(), AppError> {
        let mut open = lock(&self.titles.open);
        let entry = open.entries.get_mut(session_id).ok_or_else(not_open)?;
        let result = entry.tester.test(stream_id).unwrap_or_else(|| {
            // It was played, and what tested its sources ended with that.
            let preparer = self.titles.preparer(&entry.session);
            entry.tester = preparer.tester();
            entry.preparer = Some(preparer);
            entry.tester.test(stream_id).unwrap_or(Ok(()))
        });
        result.map_err(|reason| AppError::new(ErrorCode::InvalidValue, reason.to_string()))
    }

    fn play(
        &self,
        session_id: &str,
        quality: ranking::Quality,
        start: impl FnOnce(&Engine, OpenTitle),
    ) -> Result<(), AppError> {
        // Held to the end, so that the engine gets commands in the order noted here.
        let mut open = lock(&self.titles.open);
        let entry = open.entries.get_mut(session_id).ok_or_else(not_open)?;
        self.recorder.begin();
        let title = self.titles.take(entry, quality);
        let show = entry.show.clone();
        start(&self.engine, title);
        self.follow_series(&show)?;
        open.playing = Some(session_id.to_owned());
        open.tidy();
        Ok(())
    }

    fn play_previous(&self) -> Result<(), AppError> {
        let missing = || AppError::new(ErrorCode::NotFound, "There is no earlier episode.");
        let (show, video_id, mut context, playing) = {
            let open = lock(&self.titles.open);
            let playing = open.playing.as_ref().and_then(|id| open.entries.get(id));
            let entry = playing.ok_or_else(missing)?;
            let video = previous_video(entry.show.videos(), &entry.video_id);
            let video_id = video.ok_or_else(missing)?.id.clone();
            let context = entry.context.clone();
            (entry.show.clone(), video_id, context, open.playing.clone())
        };
        context.quality = self.engine.updates().borrow().quality;
        let mut title = self.titles.open_quietly(&show, &video_id, context, playing);
        title.preparer.begin();
        let session_id = title.session.updates().borrow().session_id.clone();
        let mut open = lock(&self.titles.open);
        self.engine.play_episode(title);
        self.follow_series(&show)?;
        open.playing = Some(session_id);
        open.tidy();
        Ok(())
    }

    /// Lets the engine move on to the next episode by itself.
    fn follow_series(&self, show: &Arc<Show>) -> Result<(), AppError> {
        if show.videos().len() > 1 {
            let opener = Arc::new(Opener {
                titles: self.titles.clone(),
                show: show.clone(),
            });
            let today = self.database.today()?;
            self.engine
                .set_series(show.videos().to_vec(), opener, &today);
        }
        Ok(())
    }
}

fn plays(torrents: TorrentUse) -> Plays {
    Plays {
        torrents: torrents == TorrentUse::On,
        ..Plays::default()
    }
}

fn not_open() -> AppError {
    AppError::new(ErrorCode::NotFound, "This title is no longer open.")
}

fn view(s: &SessionSnapshot) -> StreamSessionView {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    StreamSessionView {
        session_id: s.session_id.clone(),
        revision: s.revision,
        video_id: s.video_id.clone(),
        phase: s.phase.into(),
        addons: s
            .addons
            .iter()
            .map(|addon| AddonProgress {
                install_id: addon.install_id.clone(),
                name: clean(&addon.name, 200),
                status: addon.status.into(),
                count: count(addon.count),
                elapsed_ms: addon.elapsed_ms,
                message: addon.message.clone(),
            })
            .collect(),
        streams: s.streams.iter().map(item).collect(),
        hidden_count: count(s.hidden_count),
        picked_stream_id: s.picked.clone(),
    }
}

fn item(r: &Ranked) -> StreamItem {
    let c = &r.candidate;
    let text = |text: &Option<String>| {
        let text = text.as_deref().map(|text| clean_without_links(text, 2000));
        text.filter(|text| !text.is_empty())
    };
    let (mut youtube_id, mut destination, mut unsupported_reason) = (None, None, None);
    let kind = match &c.stream.source {
        StreamSource::Direct { .. } => StreamKind::Direct,
        StreamSource::Torrent { .. } => StreamKind::Torrent,
        StreamSource::YouTube { id } => {
            youtube_id = Some(id.clone());
            StreamKind::Youtube
        }
        StreamSource::External { url } => {
            destination = links::site(url);
            StreamKind::External
        }
        StreamSource::Unsupported { reason } => {
            unsupported_reason = Some((*reason).to_owned());
            StreamKind::Unsupported
        }
    };
    StreamItem {
        stream_id: c.stream_id.clone(),
        addon_names: c.addon_names.iter().map(|name| clean(name, 200)).collect(),
        kind,
        name: text(&c.stream.name),
        description: text(&c.stream.description),
        filename: text(&c.stream.filename),
        resolution: c.facts.resolution,
        hdr: c.facts.hdr.clone(),
        video_codec: c.facts.video_codec.clone(),
        audio: c.facts.audio.clone(),
        languages: c.facts.languages.clone(),
        size_bytes: c.facts.size_bytes,
        bitrate_mbps: r.bitrate_mbps,
        seeders: c.facts.seeders,
        labelled_cached: c.facts.cached,
        status: match health(c) {
            Health::NotTested => SourceStatus::NotTested,
            Health::Testing => SourceStatus::Testing,
            Health::Fast => SourceStatus::Fast,
            Health::Slow => SourceStatus::Slow,
            Health::NoAnswer => SourceStatus::NoAnswer,
            Health::Dead => SourceStatus::Dead,
        },
        peers: c.peers,
        first_piece_ms: match c.probe {
            Probe::Ok { ms } if kind == StreamKind::Torrent => Some(ms),
            _ => None,
        },
        reasons: r.reasons.clone(),
        hidden_by: r.hidden_by.clone(),
        unsupported_reason,
        youtube_id,
        destination,
    }
}
