//! Finds subtitles with the source and with addons, and fetches the one that is wanted.
//!
//! Only this file knows where subtitles come from. The player gets local files whose content
//! was recognised, and the interface gets names and IDs.

use std::{
    fs,
    hash::{BuildHasher, Hasher, RandomState},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, Weak},
    time::Duration,
};

use base64::{Engine as _, prelude::BASE64_STANDARD};
use media_core::{
    language::{code, same},
    model::{Subtitle, parse_subtitles},
    playback::{Engine, PlaybackPhase, PlaybackSnapshot, TrackPreference},
    player::{SubtitleFile, TrackKind},
    registry::InstalledAddon,
    subtitle_file::recognise,
    transport::Request,
};
use reqwest::Client;
use tokio::{
    sync::Notify,
    task::{JoinSet, spawn_blocking},
    time::timeout,
};
use url::Url;

use crate::{
    addons::Addons,
    api::{AppError, ErrorCode, Track, TrackState},
    lock,
    sessions::Titles,
    text::{clean, clean_without_links},
};

const ASK_FOR: Duration = Duration::from_secs(5);
const FETCH_FOR: Duration = Duration::from_secs(10);
const MAX_FILE: usize = 5 * 1024 * 1024;
const MAX_OFFERS: usize = 300;
/// How many of one language are tried before giving up.
const MAX_OWN_TRIES: usize = 3;
/// The user's own files are listed after everything else.
const YOURS: usize = usize::MAX;
const IN_VIDEO: &str = "file-";
const OFFER: &str = "offer-";

/// What the playing source says about itself.
#[derive(Clone)]
pub struct SourceInfo {
    pub kind: String,
    pub video_id: String,
    pub addon_name: String,
    /// Helps addons find subtitles that fit exactly.
    pub extra: Vec<(String, String)>,
    pub subtitles: Vec<Subtitle>,
}

pub struct Subtitles {
    addons: Arc<Addons>,
    titles: Arc<Titles>,
    client: Client,
    folder: PathBuf,
    /// Weak, because the player must stop with the app and not with the last download.
    engine: Weak<Engine>,
    state: Mutex<State>,
    /// Says that the list has changed, so that [`Subtitles::follow`] must be called.
    pub changed: Notify,
}

#[derive(Default)]
struct State {
    session_id: Option<String>,
    stream_id: Option<String>,
    /// What the addons were asked with.
    extra: Option<Vec<(String, String)>>,
    /// Changes with every new round of requests, so that late replies can be told apart.
    round: u64,
    requests: JoinSet<()>,
    downloads: JoinSet<()>,
    offers: Vec<Offer>,
    last_id: u64,
    /// The offer to show as soon as it is here.
    wanted: Option<u64>,
    /// The user chose something, so nothing may be fetched unasked.
    hands_off: bool,
    /// What the settings say about subtitles.
    preferred: Option<TrackPreference>,
}

struct Offer {
    id: u64,
    /// The place of its addon in the list.
    rank: usize,
    source: String,
    label: String,
    language: Option<String>,
    /// Missing for the user's own files.
    url: Option<Url>,
    file: Option<PathBuf>,
    state: TrackState,
}

impl Offer {
    fn speaks(&self, language: &str) -> bool {
        self.language
            .as_deref()
            .is_some_and(|own| same(own, language))
    }

    /// `None` until it has been fetched.
    fn file(&self) -> Option<SubtitleFile> {
        let label = if self.label.is_empty() {
            self.language.as_ref().unwrap_or(&self.source)
        } else {
            &self.label
        };
        Some(SubtitleFile {
            path: self.file.clone()?,
            label: label.clone(),
            language: self.language.clone(),
        })
    }
}

impl State {
    fn find(&mut self, id: u64) -> Option<&mut Offer> {
        self.offers.iter_mut().find(|offer| offer.id == id)
    }

    fn add(&mut self, found: Vec<Subtitle>, rank: usize, source: &str) {
        for subtitle in found {
            let known = |offer: &Offer| offer.url.as_ref() == Some(&subtitle.url);
            if self.offers.len() >= MAX_OFFERS || self.offers.iter().any(known) {
                continue;
            }
            let language = code(&subtitle.lang);
            let label = subtitle.label.or_else(|| {
                // Otherwise the interface shows the language's name.
                language.is_none().then_some(subtitle.lang)
            });
            self.last_id += 1;
            self.offers.push(Offer {
                id: self.last_id,
                rank,
                source: source.to_owned(),
                label: clean_without_links(&label.unwrap_or_default(), 200),
                language,
                url: Some(subtitle.url),
                file: None,
                state: TrackState::Ready,
            });
        }
        self.offers.sort_by_key(|offer| (offer.rank, offer.id));
    }
}

impl Subtitles {
    pub fn new(
        addons: Arc<Addons>,
        titles: Arc<Titles>,
        client: Client,
        cache_dir: &Path,
        engine: &Arc<Engine>,
    ) -> Subtitles {
        let folder = cache_dir.join("subtitles");
        // Left over when the app could not close normally.
        let _ = fs::remove_dir_all(&folder);
        Subtitles {
            addons,
            titles,
            client,
            folder,
            engine: Arc::downgrade(engine),
            state: Mutex::default(),
            changed: Notify::new(),
        }
    }

    /// For titles in which the user chose nothing.
    pub fn prefer(&self, subtitles: Option<TrackPreference>) {
        lock(&self.state).preferred = subtitles;
    }

    /// Must be called for every change of playback.
    pub fn follow(self: &Arc<Self>, now: &PlaybackSnapshot) {
        let mut state = lock(&self.state);
        if state.session_id != now.session_id {
            for file in state.offers.iter().filter_map(|offer| offer.file.as_ref()) {
                // One that is still open goes at the next start.
                let _ = fs::remove_file(file);
            }
            *state = State {
                session_id: now.session_id.clone(),
                round: state.round + 1,
                last_id: state.last_id,
                preferred: state.preferred.take(),
                ..State::default()
            };
        }
        let shown = matches!(
            now.phase,
            PlaybackPhase::Playing | PlaybackPhase::Paused | PlaybackPhase::Buffering
        );
        if !shown {
            return;
        }
        if state.stream_id != now.stream_id {
            state.stream_id = now.stream_id.clone();
            let ids = now.session_id.as_deref().zip(now.stream_id.as_deref());
            if let Some(info) = ids.and_then(|(session, id)| self.titles.source(session, id)) {
                self.new_source(&mut state, info);
            }
        }
        self.fetch_wanted(&mut state, now);
    }

    fn new_source(self: &Arc<Self>, state: &mut State, info: SourceInfo) {
        let same_file = state.extra.as_ref() == Some(&info.extra);
        // What the user chose or added stays. The rest belonged to the source before.
        let wanted = state.wanted;
        state.offers.retain(|offer| {
            let from_addon = offer.rank > 0;
            offer.file.is_some() || wanted == Some(offer.id) || (same_file && from_addon)
        });
        state.add(info.subtitles, 0, &info.addon_name);
        if same_file {
            return;
        }
        state.extra = Some(info.extra.clone());
        state.round += 1;
        state.requests = JoinSet::new();
        let round = state.round;
        let this = self.clone();
        state.requests.spawn(async move {
            // The database can be busy, and whoever describes playback waits for `state`.
            let addons = this.addons.clone();
            let enabled = spawn_blocking(move || addons.enabled()).await;
            let mut addons = enabled.ok().and_then(Result::ok).unwrap_or_default();
            addons.retain(|addon| {
                let manifest = &addon.manifest;
                manifest.handles("subtitles", &info.kind, &info.video_id)
            });
            let mut asking = JoinSet::new();
            for (rank, addon) in (1..).zip(addons) {
                let mut request = Request::new("subtitles", &info.kind, &info.video_id);
                request.extra = info.extra.clone();
                asking.spawn(this.clone().ask(addon, request, rank, round));
            }
            while asking.join_next().await.is_some() {}
        });
    }

    async fn ask(
        self: Arc<Self>,
        addon: InstalledAddon,
        request: Request,
        rank: usize,
        round: u64,
    ) {
        let transport = self.addons.transport(&addon.input);
        let reply = timeout(ASK_FOR, transport.get(&request)).await;
        // An addon without an answer is simply not listed.
        let Ok(Ok(reply)) = reply else { return };
        let found = parse_subtitles(&reply.body).unwrap_or_default();
        let mut state = lock(&self.state);
        if state.round == round {
            state.add(found, rank, &clean(&addon.manifest.name, 200));
            self.changed.notify_one();
        }
    }

    /// The tracks inside the video, then everything that was found or added.
    pub fn list(&self, now: &PlaybackSnapshot) -> Vec<Track> {
        let state = lock(&self.state);
        let inside = now.tracks.iter().filter(|track| track.file.is_none());
        let mut all = in_video(inside, TrackKind::Subtitle);
        if state.session_id != now.session_id {
            return all;
        }
        all.extend(state.offers.iter().map(|offer| {
            let mut tracks = now.tracks.iter();
            Track {
                id: format!("{OFFER}{}", offer.id),
                label: offer.label.clone(),
                language: offer.language.clone(),
                selected: offer.file.is_some()
                    && tracks.any(|track| track.selected && track.file == offer.file),
                source: offer.source.clone(),
                state: offer.state,
            }
        }));
        all
    }

    pub fn select_audio(&self, id: &str) -> Result<(), AppError> {
        let engine = self.engine()?;
        let number = in_video_id(id).ok_or_else(no_track)?;
        engine.select_track(TrackKind::Audio, Some(number));
        Ok(())
    }

    /// `None` turns subtitles off.
    pub fn select(self: &Arc<Self>, id: Option<&str>) -> Result<(), AppError> {
        let engine = self.engine()?;
        let mut state = lock(&self.state);
        match id {
            None => {
                engine.select_track(TrackKind::Subtitle, None);
                state.wanted = None;
            }
            Some(id) if let Some(number) = in_video_id(id) => {
                engine.select_track(TrackKind::Subtitle, Some(number));
                state.wanted = None;
            }
            Some(id) => {
                let number = id.strip_prefix(OFFER).and_then(|id| id.parse().ok());
                let number: u64 = number.ok_or_else(no_track)?;
                state.find(number).ok_or_else(no_track)?;
                state.hands_off = true;
                self.show(&mut state, number);
            }
        }
        state.hands_off = true;
        self.changed.notify_one();
        Ok(())
    }

    /// Shows a file of the user's own. The interface sends its content, never its path.
    pub fn add_file(self: &Arc<Self>, name: &str, content: &str) -> Result<(), AppError> {
        let invalid = |message: &str| AppError::new(ErrorCode::InvalidValue, message);
        let mut state = lock(&self.state);
        if state.session_id.is_none() {
            return Err(AppError::new(ErrorCode::NotFound, "Nothing is playing."));
        }
        // Four characters for every three bytes.
        if content.len() / 4 * 3 > MAX_FILE + 3 {
            return Err(invalid("That file is too large for subtitles."));
        }
        let bytes = BASE64_STANDARD.decode(content);
        let bytes = bytes.map_err(|_| invalid("That file could not be read."))?;
        let Some(file) = self.write(&bytes) else {
            return Err(invalid(
                "That file holds no subtitles that can be shown. SRT, VTT, ASS and SUB files work.",
            ));
        };
        // As in "Film.en.srt" and "Film.en.forced.srt".
        let language = name.rsplit('.').skip(1).take(2).find_map(code);
        state.last_id += 1;
        let id = state.last_id;
        state.offers.push(Offer {
            id,
            rank: YOURS,
            source: "yours".to_owned(),
            label: clean(name, 200),
            language,
            url: None,
            file: Some(file),
            state: TrackState::Ready,
        });
        state.hands_off = true;
        self.show(&mut state, id);
        self.changed.notify_one();
        Ok(())
    }

    /// Fetches subtitles in the first wanted language that the video or an offer has, unless
    /// the user has already chosen something.
    fn fetch_wanted(self: &Arc<Self>, state: &mut State, now: &PlaybackSnapshot) {
        if state.hands_off || state.wanted.is_some() || state.session_id != now.session_id {
            return;
        }
        // Chosen in an episode before this one.
        let chosen = now.chosen_subtitles.as_ref();
        let Some(TrackPreference::Languages(languages)) = chosen.or(state.preferred.as_ref())
        else {
            return;
        };
        for language in languages {
            let inside = now.tracks.iter().any(|track| {
                let own = track.language.as_deref();
                track.kind == TrackKind::Subtitle && own.is_some_and(|own| same(own, language))
            });
            let fitting = || state.offers.iter().filter(|offer| offer.speaks(language));
            if inside || fitting().any(|offer| offer.file.is_some()) {
                return;
            }
            let failed = fitting().filter(|offer| offer.state == TrackState::Failed);
            if failed.count() >= MAX_OWN_TRIES {
                continue;
            }
            let next = fitting().find(|offer| offer.state == TrackState::Ready);
            if let Some(id) = next.map(|offer| offer.id) {
                return self.show(state, id);
            }
        }
    }

    /// Shows an offer, once it is here.
    fn show(self: &Arc<Self>, state: &mut State, id: u64) {
        state.wanted = Some(id);
        let Some(offer) = state.find(id) else { return };
        if let Some(file) = offer.file() {
            state.wanted = None;
            if let Some(engine) = self.engine.upgrade() {
                engine.show_subtitle_file(file, state.hands_off);
            }
            return;
        }
        if offer.state == TrackState::Loading {
            return;
        }
        let Some(url) = offer.url.clone() else { return };
        offer.state = TrackState::Loading;
        let this = self.clone();
        state.downloads.spawn(async move {
            let content = timeout(FETCH_FOR, fetch(&this.client, url)).await;
            let content = content.ok().flatten();
            let mut state = lock(&this.state);
            let wanted = state.wanted == Some(id);
            // Gone when another title or source was started.
            let Some(offer) = state.find(id) else { return };
            // Written under the lock, so that no file outlives its title.
            offer.file = content.and_then(|bytes| this.write(&bytes));
            if offer.file.is_some() {
                offer.state = TrackState::Ready;
                if wanted {
                    this.show(&mut state, id);
                }
            } else {
                offer.state = TrackState::Failed;
                if wanted {
                    state.wanted = None;
                }
            }
            this.changed.notify_one();
        });
    }

    /// Returns nothing for content that is not subtitles.
    fn write(&self, bytes: &[u8]) -> Option<PathBuf> {
        if bytes.len() > MAX_FILE {
            return None;
        }
        let ending = recognise(bytes)?.extension();
        // Different every time, because each state has its own random keys.
        let name = RandomState::new().build_hasher().finish();
        let path = self.folder.join(format!("{name:016x}.{ending}"));
        fs::create_dir_all(&self.folder).ok()?;
        fs::write(&path, bytes).ok()?;
        Some(path)
    }

    fn engine(&self) -> Result<Arc<Engine>, AppError> {
        let gone = || AppError::new(ErrorCode::Internal, "The app is closing.");
        self.engine.upgrade().ok_or_else(gone)
    }
}

fn no_track() -> AppError {
    AppError::new(ErrorCode::NotFound, "That track is no longer there.")
}

fn in_video_id(id: &str) -> Option<i64> {
    id.strip_prefix(IN_VIDEO)?.parse().ok()
}

/// Describes the tracks of one kind.
pub fn in_video<'a>(
    tracks: impl Iterator<Item = &'a media_core::player::Track>,
    kind: TrackKind,
) -> Vec<Track> {
    tracks
        .filter(|track| track.kind == kind)
        .map(|track| Track {
            id: format!("{IN_VIDEO}{}", track.id),
            label: clean(&track.label, 200),
            language: track.language.as_deref().map(|text| clean(text, 20)),
            selected: track.selected,
            source: "file".to_owned(),
            state: TrackState::Ready,
        })
        .collect()
}

async fn fetch(client: &Client, url: Url) -> Option<Vec<u8>> {
    let mut response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len() + chunk.len() > MAX_FILE {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    Some(body)
}
