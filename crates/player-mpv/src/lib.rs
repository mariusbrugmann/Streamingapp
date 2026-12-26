//! Playback through libmpv: loads one address at a time and reports what happens.
//!
//! Events are read through the raw bindings because the safe wrapper hides which
//! file an end or error belongs to, and that decides whether a failure is current.

mod reason;

use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int},
    mem::ManuallyDrop,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use libmpv2::{Format, Mpv};
use libmpv2_sys as sys;
use media_core::player::{
    Chapter, FailReason, LoadRequest, Player, PlayerError, PlayerEvent, SubtitleFile,
    SubtitleStyle, Track, TrackKind,
};
use serde_json::Value;

/// The decoders that mpv trusts.
const HARDWARE: &str = "auto-safe";

/// Applied to every player. See the design document, section 9.
const BASE_OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("idle", "yes"),
    ("force-window", "no"),
    ("keep-open", "no"),
    ("cache", "yes"),
    ("cache-pause-initial", "no"),
    ("cache-pause-wait", "1"),
    ("demuxer-max-bytes", "150MiB"),
    ("demuxer-max-back-bytes", "50MiB"),
    ("hwdec", HARDWARE),
    ("network-timeout", "10"),
    // Track numbers mean nothing in another file.
    ("reset-on-next-file", "aid,sid"),
    // After a dropped connection FFmpeg tries again at once, then after 1 and 3 seconds.
    // Its usual limit of 7 would freeze the picture for 11 seconds before another source
    // can take over.
    ("stream-lavf-o", "reconnect_delay_max=3"),
];

/// What must never run. An mpv that was built without scripts does not know these, as in the app.
const FORBIDDEN: &[&str] = &["load-scripts", "ytdl"];

fn unless_unknown(result: libmpv2::Result<()>) -> libmpv2::Result<()> {
    match result {
        Err(libmpv2::Error::Raw(sys::mpv_error_MPV_ERROR_OPTION_NOT_FOUND)) => Ok(()),
        result => result,
    }
}

const WAIT_SECONDS: f64 = 0.1;

#[derive(Debug, Default)]
pub struct PlayerConfig {
    /// Native window that mpv draws inside.
    pub window_handle: Option<i64>,
    /// Applied last, so they can replace the defaults.
    pub extra_options: Vec<(String, String)>,
}

fn mpv_error(error: libmpv2::Error) -> PlayerError {
    PlayerError::Internal(match error {
        libmpv2::Error::Raw(code) => error_text(code),
        other => other.to_string(),
    })
}

/// Create one per process. With more, only the first can say why a file failed, because
/// FFmpeg has a single log.
pub struct MpvPlayer {
    mpv: ManuallyDrop<Arc<Mpv>>,
    stopping: Arc<AtomicBool>,
    events: Option<JoinHandle<()>>,
}

impl MpvPlayer {
    /// `on_event` runs on the player's own thread and must not drop the player.
    pub fn new(
        config: PlayerConfig,
        on_event: impl Fn(PlayerEvent) + Send + 'static,
    ) -> Result<MpvPlayer, PlayerError> {
        // mpv refuses to start unless numbers use a dot as the decimal separator.
        #[cfg(unix)]
        unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
        }

        let mpv = Mpv::with_initializer(|init| {
            for (name, value) in BASE_OPTIONS {
                init.set_option(name, *value)?;
            }
            for name in FORBIDDEN {
                unless_unknown(init.set_option(name, "no"))?;
            }
            if let Some(handle) = config.window_handle {
                init.set_option("wid", handle)?;
            }
            for (name, value) in &config.extra_options {
                init.set_option(name, value.as_str())?;
            }
            Ok(())
        })
        .map_err(mpv_error)?;
        for (name, format) in [
            ("time-pos", Format::Double),
            ("duration", Format::Double),
            ("pause", Format::Flag),
            ("paused-for-cache", Format::Flag),
            ("seeking", Format::Flag),
            ("cache-buffering-state", Format::Int64),
            ("demuxer-cache-time", Format::Double),
            ("volume", Format::Double),
            ("mute", Format::Flag),
            ("speed", Format::Double),
            // As text, mpv writes this list as JSON.
            ("track-list", Format::String),
            ("chapter-list", Format::String),
        ] {
            mpv.observe_property(name, format, 0).map_err(mpv_error)?;
        }
        // SAFETY: the handle is valid and the text is null-terminated.
        unsafe { sys::mpv_request_log_messages(mpv.ctx.as_ptr(), c"warn".as_ptr()) };

        let mpv = Arc::new(mpv);
        let stopping = Arc::new(AtomicBool::new(false));
        let events = thread::Builder::new()
            .name("mpv-events".into())
            .spawn({
                let (mpv, stopping) = (mpv.clone(), stopping.clone());
                move || run_events(&mpv, &stopping, on_event)
            })
            .map_err(|e| PlayerError::Internal(e.to_string()))?;

        Ok(MpvPlayer {
            mpv: ManuallyDrop::new(mpv),
            stopping,
            events: Some(events),
        })
    }

    /// The hardware decoder in use, or `None` when decoding in software.
    pub fn decoder(&self) -> Option<String> {
        self.mpv
            .get_property::<String>("hwdec-current")
            .ok()
            .filter(|name| !name.is_empty() && name != "no")
    }

    /// How much later subtitles appear, in seconds, and their size.
    pub fn subtitle_timing_and_size(&self) -> (f64, f64) {
        let read = |name| self.mpv.get_property::<f64>(name).unwrap_or_default();
        (read("sub-delay"), read("sub-scale"))
    }

    /// How mpv itself writes one of its options, for tests.
    pub fn setting(&self, name: &str) -> String {
        self.mpv.get_property(name).unwrap_or_default()
    }

    pub fn mpv_version(&self) -> String {
        self.mpv.get_property("mpv-version").unwrap_or_default()
    }
}

impl Player for MpvPlayer {
    fn load(&self, request: &LoadRequest) -> Result<u64, PlayerError> {
        if !matches!(request.url.scheme(), "http" | "https") {
            return Err(PlayerError::UnsupportedAddress);
        }
        load_file(&self.mpv, request)
    }

    fn set_paused(&self, paused: bool) -> Result<(), PlayerError> {
        self.mpv.set_property("pause", paused).map_err(mpv_error)
    }

    fn seek_to(&self, seconds: f64) -> Result<(), PlayerError> {
        self.mpv
            .command("seek", &[&seconds.to_string(), "absolute"])
            .map_err(mpv_error)
    }

    fn stop(&self) -> Result<(), PlayerError> {
        self.mpv.command("stop", &[]).map_err(mpv_error)
    }

    fn set_volume(&self, percent: u8) -> Result<(), PlayerError> {
        self.mpv
            .set_property("volume", f64::from(percent.min(100)))
            .map_err(mpv_error)
    }

    fn set_muted(&self, muted: bool) -> Result<(), PlayerError> {
        self.mpv.set_property("mute", muted).map_err(mpv_error)
    }

    fn set_speed(&self, speed: f64) -> Result<(), PlayerError> {
        self.mpv.set_property("speed", speed).map_err(mpv_error)
    }

    fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), PlayerError> {
        let property = match kind {
            TrackKind::Audio => "aid",
            TrackKind::Subtitle => "sid",
        };
        let value = id.map_or("no".to_owned(), |id| id.to_string());
        self.mpv
            .set_property(property, value.as_str())
            .map_err(mpv_error)
    }

    /// The file is small and local, so waiting for mpv to read it takes milliseconds.
    fn add_subtitle(&self, file: &SubtitleFile) -> Result<(), PlayerError> {
        let Some(path) = file.path.to_str() else {
            return Err(PlayerError::Internal("the file's path is not text".into()));
        };
        let language = file.language.as_deref().unwrap_or_default();
        self.mpv
            .command("sub-add", &[path, "select", &file.label, language])
            .map_err(mpv_error)
    }

    fn set_subtitle_delay(&self, seconds: f64) -> Result<(), PlayerError> {
        self.mpv
            .set_property("sub-delay", seconds)
            .map_err(mpv_error)
    }

    fn set_subtitle_scale(&self, scale: f64) -> Result<(), PlayerError> {
        self.mpv.set_property("sub-scale", scale).map_err(mpv_error)
    }

    fn set_hardware_decoding(&self, on: bool) -> Result<(), PlayerError> {
        self.mpv
            .set_property("hwdec", if on { HARDWARE } else { "no" })
            .map_err(mpv_error)
    }

    fn set_subtitle_style(&self, style: SubtitleStyle) -> Result<(), PlayerError> {
        let SubtitleStyle { yellow, boxed } = style;
        // Older versions draw a box whenever the colour behind the text can be seen.
        let border = if boxed {
            "background-box"
        } else {
            "outline-and-shadow"
        };
        match self.mpv.set_property("sub-border-style", border) {
            Err(libmpv2::Error::Raw(sys::mpv_error_MPV_ERROR_PROPERTY_NOT_FOUND)) => {}
            result => result.map_err(mpv_error)?,
        }
        for (name, value) in [
            ("sub-color", if yellow { "#FFFFFF00" } else { "#FFFFFFFF" }),
            (
                "sub-back-color",
                if boxed { "#C0000000" } else { "#00000000" },
            ),
        ] {
            self.mpv.set_property(name, value).map_err(mpv_error)?;
        }
        Ok(())
    }
}

impl Drop for MpvPlayer {
    fn drop(&mut self) {
        self.stopping.store(true, Ordering::Release);
        let ctx = self.mpv.ctx.as_ptr();
        // SAFETY: the handle is valid until it is destroyed below.
        unsafe { sys::mpv_wakeup(ctx) };
        if let Some(events) = self.events.take() {
            let _ = events.join();
        }
        // SAFETY: the event thread has ended, so nothing else uses the handle. The
        // wrapper is never dropped, so it cannot destroy the handle a second time.
        // Unlike the wrapper's own drop, this waits until audio and video have stopped.
        unsafe { sys::mpv_terminate_destroy(ctx) };
    }
}

/// Written the way mpv reads a comma-separated list. A header that could smuggle in
/// another one is left out.
fn header_list(headers: &[(String, String)]) -> String {
    let fields: Vec<String> = headers
        .iter()
        .filter(|(name, value)| !name.contains(['\r', '\n']) && !value.contains(['\r', '\n']))
        .map(|(name, value)| {
            let mut field = format!("{name}: {value}").replace(',', "\\,");
            if field.ends_with('\\') {
                // Otherwise it would escape the next comma. Servers ignore the space.
                field.push(' ');
            }
            field
        })
        .collect();
    fields.join(",")
}

/// Owns the C strings and lists behind a map of text values.
struct TextMap {
    keys: Vec<*const c_char>,
    values: Vec<sys::mpv_node>,
    _text: Vec<CString>,
}

impl TextMap {
    fn new(entries: &[(&str, &str)]) -> Result<TextMap, PlayerError> {
        let mut map = TextMap {
            keys: Vec::new(),
            values: Vec::new(),
            _text: Vec::new(),
        };
        for (key, value) in entries {
            let text = |t: &str| {
                CString::new(t).map_err(|_| PlayerError::Internal("text contains a zero".into()))
            };
            let (key, value) = (text(key)?, text(value)?);
            map.keys.push(key.as_ptr());
            map.values.push(sys::mpv_node {
                u: sys::mpv_node__bindgen_ty_1 {
                    string: value.as_ptr().cast_mut(),
                },
                format: sys::mpv_format_MPV_FORMAT_STRING,
            });
            // Moving a CString does not move the text it points to.
            map._text.extend([key, value]);
        }
        Ok(map)
    }

    /// Valid only while this map exists and is not changed.
    fn list(&mut self) -> sys::mpv_node_list {
        sys::mpv_node_list {
            num: c_int::try_from(self.values.len()).unwrap_or(c_int::MAX),
            values: self.values.as_mut_ptr(),
            keys: self.keys.as_mut_ptr().cast(),
        }
    }
}

fn map_node(list: &mut sys::mpv_node_list) -> sys::mpv_node {
    sys::mpv_node {
        u: sys::mpv_node__bindgen_ty_1 { list },
        format: sys::mpv_format_MPV_FORMAT_NODE_MAP,
    }
}

/// mpv's playlist entry ID identifies a load in every later event about it.
fn load_file(mpv: &Mpv, request: &LoadRequest) -> Result<u64, PlayerError> {
    let headers = header_list(&request.headers);
    let start = request.start_seconds.to_string();
    let mut options = Vec::new();
    if !headers.is_empty() {
        options.push(("http-header-fields", headers.as_str()));
    }
    if request.start_seconds > 0.0 {
        options.push(("start", start.as_str()));
    }
    if request.patient {
        options.push(("network-timeout", "60"));
    }
    let mut option_map = TextMap::new(&options)?;
    let mut option_list = option_map.list();

    // Named arguments, because their order differs between mpv versions.
    let mut arg_map = TextMap::new(&[
        ("name", "loadfile"),
        ("url", request.url.as_str()),
        ("flags", "replace"),
    ])?;
    arg_map.keys.push(c"options".as_ptr());
    arg_map.values.push(map_node(&mut option_list));
    let mut arg_list = arg_map.list();
    let mut command = map_node(&mut arg_list);

    // SAFETY: every list and text above outlives the call. mpv fills `result` on success,
    // and it is released exactly once afterwards.
    unsafe {
        let mut result: sys::mpv_node = std::mem::zeroed();
        let code = sys::mpv_command_node(mpv.ctx.as_ptr(), &mut command, &mut result);
        if code < 0 {
            return Err(PlayerError::Internal(error_text(code)));
        }
        let id = map_int(&result, c"playlist_entry_id");
        sys::mpv_free_node_contents(&mut result);
        id.and_then(|id| u64::try_from(id).ok())
            .ok_or_else(|| PlayerError::Internal("loadfile returned no entry ID".into()))
    }
}

/// # Safety
/// `node` must have been filled in by mpv and not yet freed.
unsafe fn map_int(node: &sys::mpv_node, key: &CStr) -> Option<i64> {
    unsafe {
        if node.format != sys::mpv_format_MPV_FORMAT_NODE_MAP {
            return None;
        }
        let list = &*node.u.list;
        (0..usize::try_from(list.num).ok()?).find_map(|i| {
            let value = &*list.values.add(i);
            (CStr::from_ptr(*list.keys.add(i)) == key
                && value.format == sys::mpv_format_MPV_FORMAT_INT64)
                .then_some(value.u.int64)
        })
    }
}

fn error_text(code: c_int) -> String {
    // SAFETY: mpv returns a static string for every code, including unknown ones.
    let text: *const c_char = unsafe { sys::mpv_error_string(code) };
    unsafe { CStr::from_ptr(text) }
        .to_string_lossy()
        .into_owned()
}

#[derive(Default)]
struct Loads {
    current: Option<u64>,
    awaiting_frame: bool,
    /// Entries mpv created from a playlist, mapped to the load that produced them.
    redirected: HashMap<i64, u64>,
    showed_frame: bool,
    /// The latest cause seen in the log for the current file.
    cause: Option<FailReason>,
    /// A failure held back until the log lines about it have been read.
    failed: Option<(u64, FailReason)>,
}

impl Loads {
    fn id_for(&self, entry: i64) -> u64 {
        self.redirected
            .get(&entry)
            .copied()
            .unwrap_or(entry.unsigned_abs())
    }

    fn started(&mut self, entry: i64) {
        self.current = Some(self.id_for(entry));
        self.awaiting_frame = false;
        self.showed_frame = false;
        self.cause = None;
    }

    fn take_failure(&mut self) -> Option<PlayerEvent> {
        let (load_id, reason) = self.failed.take()?;
        Some(PlayerEvent::Failed {
            load_id,
            reason: self.cause.take().unwrap_or(reason),
        })
    }

    fn ended(&mut self, end: &sys::mpv_event_end_file) -> Option<PlayerEvent> {
        let load_id = self.id_for(end.playlist_entry_id);
        self.current = None;
        self.awaiting_frame = false;
        #[allow(non_upper_case_globals)]
        match end.reason {
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_EOF => {
                Some(PlayerEvent::Ended { load_id })
            }
            // Without a working sound device the video plays silently, but mpv reports its
            // normal end as this error.
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR
                if self.showed_frame && end.error == sys::mpv_error_MPV_ERROR_AO_INIT_FAILED =>
            {
                Some(PlayerEvent::Ended { load_id })
            }
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR => {
                let reason = match end.error {
                    _ if self.showed_frame => FailReason::ConnectionLost,
                    sys::mpv_error_MPV_ERROR_UNKNOWN_FORMAT
                    | sys::mpv_error_MPV_ERROR_NOTHING_TO_PLAY => FailReason::NotVideo,
                    _ => FailReason::Unknown,
                };
                self.failed = Some((load_id, reason));
                None
            }
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_REDIRECT => {
                self.redirected = (0..i64::from(end.playlist_insert_num_entries))
                    .map(|n| (end.playlist_insert_id + n, load_id))
                    .collect();
                None
            }
            _ => None,
        }
    }
}

fn run_events(mpv: &Mpv, stopping: &AtomicBool, on_event: impl Fn(PlayerEvent)) {
    let mut loads = Loads::default();
    while !stopping.load(Ordering::Acquire) {
        let wait = if loads.failed.is_some() {
            0.0
        } else {
            WAIT_SECONDS
        };
        // SAFETY: this is the only thread waiting on the handle, and the event is
        // read completely before the next wait invalidates it.
        let event = unsafe { &*sys::mpv_wait_event(mpv.ctx.as_ptr(), wait) };
        // mpv delivers log lines only once no other event is waiting.
        if matches!(
            event.event_id,
            sys::mpv_event_id_MPV_EVENT_NONE | sys::mpv_event_id_MPV_EVENT_START_FILE
        ) && let Some(failure) = loads.take_failure()
        {
            on_event(failure);
        }
        #[allow(non_upper_case_globals)]
        let out = match event.event_id {
            sys::mpv_event_id_MPV_EVENT_SHUTDOWN => break,
            sys::mpv_event_id_MPV_EVENT_START_FILE => {
                let start = unsafe { &*event.data.cast::<sys::mpv_event_start_file>() };
                loads.started(start.playlist_entry_id);
                None
            }
            sys::mpv_event_id_MPV_EVENT_FILE_LOADED => loads.current.map(|load_id| {
                loads.awaiting_frame = true;
                PlayerEvent::Opened { load_id }
            }),
            // Also sent after every seek, so only the first one per file counts.
            sys::mpv_event_id_MPV_EVENT_PLAYBACK_RESTART if loads.awaiting_frame => {
                loads.awaiting_frame = false;
                loads.showed_frame = true;
                loads.cause = None;
                loads
                    .current
                    .map(|load_id| PlayerEvent::FirstFrame { load_id })
            }
            sys::mpv_event_id_MPV_EVENT_END_FILE => {
                loads.ended(unsafe { &*event.data.cast::<sys::mpv_event_end_file>() })
            }
            sys::mpv_event_id_MPV_EVENT_LOG_MESSAGE => {
                let log = unsafe { &*event.data.cast::<sys::mpv_event_log_message>() };
                let line = unsafe { CStr::from_ptr(log.text) }.to_string_lossy();
                if let Some(cause) = reason::from_log(&line) {
                    loads.cause = Some(cause);
                }
                None
            }
            sys::mpv_event_id_MPV_EVENT_PROPERTY_CHANGE => property_event(
                unsafe { &*event.data.cast::<sys::mpv_event_property>() },
                loads.current,
            ),
            _ => None,
        };
        if let Some(out) = out {
            on_event(out);
        }
    }
}

fn property_event(property: &sys::mpv_event_property, current: Option<u64>) -> Option<PlayerEvent> {
    // SAFETY: mpv guarantees that `data` points to a value of the stated format.
    let name = unsafe { CStr::from_ptr(property.name) };
    #[allow(non_upper_case_globals)]
    match property.format {
        sys::mpv_format_MPV_FORMAT_DOUBLE => {
            let seconds = unsafe { *property.data.cast::<f64>() };
            match name.to_bytes() {
                b"volume" => Some(PlayerEvent::Volume {
                    percent: seconds.round().clamp(0.0, 100.0) as u8,
                }),
                b"speed" => Some(PlayerEvent::Speed { speed: seconds }),
                b"demuxer-cache-time" => current.map(|load_id| PlayerEvent::Buffered {
                    load_id,
                    until_seconds: seconds,
                }),
                b"time-pos" => current.map(|load_id| PlayerEvent::Position { load_id, seconds }),
                b"duration" => current.map(|load_id| PlayerEvent::Duration { load_id, seconds }),
                _ => None,
            }
        }
        sys::mpv_format_MPV_FORMAT_FLAG => {
            let on = unsafe { *property.data.cast::<c_int>() } != 0;
            match name.to_bytes() {
                b"mute" => Some(PlayerEvent::Muted { muted: on }),
                b"pause" => Some(PlayerEvent::Paused { paused: on }),
                b"paused-for-cache" => current.map(|load_id| PlayerEvent::Buffering {
                    load_id,
                    buffering: on,
                }),
                b"seeking" => current.map(|load_id| PlayerEvent::Seeking {
                    load_id,
                    seeking: on,
                }),
                _ => None,
            }
        }
        sys::mpv_format_MPV_FORMAT_INT64 => {
            let percent = unsafe { *property.data.cast::<i64>() }.clamp(0, 100);
            current.map(|load_id| PlayerEvent::BufferingPercent {
                load_id,
                percent: percent as u8,
            })
        }
        sys::mpv_format_MPV_FORMAT_STRING => {
            let text = unsafe { CStr::from_ptr(*property.data.cast::<*const c_char>()) };
            let text = text.to_string_lossy();
            current.map(|load_id| match name.to_bytes() {
                b"chapter-list" => PlayerEvent::Chapters {
                    load_id,
                    chapters: read_chapters(&text),
                },
                _ => PlayerEvent::Tracks {
                    load_id,
                    tracks: read_tracks(&text),
                },
            })
        }
        _ => None,
    }
}

fn read_chapters(json: &str) -> Vec<Chapter> {
    let list: Vec<Value> = serde_json::from_str(json).unwrap_or_default();
    list.iter()
        .filter_map(|chapter| {
            Some(Chapter {
                title: chapter["title"].as_str().unwrap_or_default().to_owned(),
                seconds: chapter["time"].as_f64()?,
            })
        })
        .collect()
}

fn read_tracks(json: &str) -> Vec<Track> {
    let list: Vec<Value> = serde_json::from_str(json).unwrap_or_default();
    let text = |track: &Value, key: &str| {
        track[key]
            .as_str()
            .filter(|text| !text.trim().is_empty())
            .map(str::to_owned)
    };
    list.iter()
        .filter_map(|track| {
            let kind = match track["type"].as_str()? {
                "audio" => TrackKind::Audio,
                "sub" => TrackKind::Subtitle,
                _ => return None,
            };
            let id = track["id"].as_i64()?;
            let language = text(track, "lang").filter(|language| language != "und");
            Some(Track {
                id,
                kind,
                label: text(track, "title")
                    .or_else(|| language.clone())
                    .unwrap_or_else(|| format!("Track {id}")),
                language,
                selected: track["selected"].as_bool().unwrap_or(false),
                file: track["external-filename"].as_str().map(Into::into),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_mpv_without_scripts_starts_too() {
        let forbid =
            |name| Mpv::with_initializer(|init| unless_unknown(init.set_option(name, "no")));
        assert!(forbid("load-something-it-lacks").is_ok());
        // Known, but this is no value for it: a mistake that must not go unnoticed.
        assert!(forbid("network-timeout").is_err());
    }
}
