//! Playback through libmpv: loads one address at a time and reports what happens.
//!
//! Events are read through the raw bindings because the safe wrapper hides which
//! file an end or error belongs to, and that decides whether a failure is current.

use std::{
    collections::HashMap,
    ffi::{CStr, CString, c_char, c_int},
    mem::ManuallyDrop,
    ptr,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
};

use libmpv2::{Format, Mpv};
use libmpv2_sys as sys;
use serde::Serialize;

/// Applied to every player. See the design document, section 9.
const BASE_OPTIONS: &[(&str, &str)] = &[
    ("config", "no"),
    ("load-scripts", "no"),
    ("ytdl", "no"),
    ("idle", "yes"),
    ("force-window", "no"),
    ("keep-open", "no"),
    ("cache", "yes"),
    ("cache-pause-initial", "no"),
    ("cache-pause-wait", "1"),
    ("demuxer-max-bytes", "150MiB"),
    ("demuxer-max-back-bytes", "50MiB"),
    ("hwdec", "auto-safe"),
    ("network-timeout", "10"),
];

const WAIT_SECONDS: f64 = 0.1;

#[derive(Debug, Default)]
pub struct PlayerConfig {
    /// Native window that mpv draws inside.
    pub window_handle: Option<i64>,
    /// Applied last, so they can replace the defaults.
    pub extra_options: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum PlayerEvent {
    Opened { load_id: u64 },
    FirstFrame { load_id: u64 },
    Position { seconds: f64 },
    Duration { seconds: f64 },
    Paused { paused: bool },
    Buffering { buffering: bool },
    Ended { load_id: u64 },
    Failed { load_id: u64, message: String },
}

#[derive(Debug, thiserror::Error)]
pub enum PlayerError {
    #[error("only http and https addresses can be played")]
    UnsupportedAddress,
    #[error("mpv: {0}")]
    Mpv(String),
}

impl From<libmpv2::Error> for PlayerError {
    fn from(error: libmpv2::Error) -> Self {
        let message = match error {
            libmpv2::Error::Raw(code) => error_text(code),
            other => other.to_string(),
        };
        PlayerError::Mpv(message)
    }
}

pub struct Player {
    mpv: ManuallyDrop<Arc<Mpv>>,
    stopping: Arc<AtomicBool>,
    events: Option<JoinHandle<()>>,
}

impl Player {
    /// `on_event` runs on the player's own thread and must not drop the player.
    pub fn new(
        config: PlayerConfig,
        on_event: impl Fn(PlayerEvent) + Send + 'static,
    ) -> Result<Player, PlayerError> {
        // mpv refuses to start unless numbers use a dot as the decimal separator.
        #[cfg(unix)]
        unsafe {
            libc::setlocale(libc::LC_NUMERIC, c"C".as_ptr());
        }

        let mpv = Mpv::with_initializer(|init| {
            for (name, value) in BASE_OPTIONS {
                init.set_option(name, *value)?;
            }
            if let Some(handle) = config.window_handle {
                init.set_option("wid", handle)?;
            }
            for (name, value) in &config.extra_options {
                init.set_option(name, value.as_str())?;
            }
            Ok(())
        })?;
        mpv.observe_property("time-pos", Format::Double, 0)?;
        mpv.observe_property("duration", Format::Double, 0)?;
        mpv.observe_property("pause", Format::Flag, 0)?;
        mpv.observe_property("paused-for-cache", Format::Flag, 0)?;

        let mpv = Arc::new(mpv);
        let stopping = Arc::new(AtomicBool::new(false));
        let events = thread::Builder::new()
            .name("mpv-events".into())
            .spawn({
                let (mpv, stopping) = (mpv.clone(), stopping.clone());
                move || run_events(&mpv, &stopping, on_event)
            })
            .map_err(|e| PlayerError::Mpv(e.to_string()))?;

        Ok(Player {
            mpv: ManuallyDrop::new(mpv),
            stopping,
            events: Some(events),
        })
    }

    /// Replaces whatever is playing. The returned ID appears in later events.
    pub fn load(&self, address: &str) -> Result<u64, PlayerError> {
        let url = url::Url::parse(address.trim()).map_err(|_| PlayerError::UnsupportedAddress)?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(PlayerError::UnsupportedAddress);
        }
        load_file(&self.mpv, url.as_str())
    }

    pub fn set_paused(&self, paused: bool) -> Result<(), PlayerError> {
        Ok(self.mpv.set_property("pause", paused)?)
    }

    pub fn seek_to(&self, seconds: f64) -> Result<(), PlayerError> {
        Ok(self
            .mpv
            .command("seek", &[&seconds.to_string(), "absolute"])?)
    }

    pub fn stop(&self) -> Result<(), PlayerError> {
        Ok(self.mpv.command("stop", &[])?)
    }

    /// The hardware decoder in use, or `None` when decoding in software.
    pub fn decoder(&self) -> Option<String> {
        self.mpv
            .get_property::<String>("hwdec-current")
            .ok()
            .filter(|name| !name.is_empty() && name != "no")
    }

    pub fn mpv_version(&self) -> String {
        self.mpv.get_property("mpv-version").unwrap_or_default()
    }
}

impl Drop for Player {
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

/// mpv's playlist entry ID identifies a load in every later event about it.
fn load_file(mpv: &Mpv, address: &str) -> Result<u64, PlayerError> {
    let address = CString::new(address).map_err(|_| PlayerError::UnsupportedAddress)?;
    let mut args = [
        c"loadfile".as_ptr(),
        address.as_ptr(),
        c"replace".as_ptr(),
        ptr::null(),
    ];
    // SAFETY: `args` is null-terminated and outlives the call. mpv fills `result` on
    // success, and it is released exactly once afterwards.
    unsafe {
        let mut result: sys::mpv_node = std::mem::zeroed();
        let code = sys::mpv_command_ret(mpv.ctx.as_ptr(), args.as_mut_ptr(), &mut result);
        if code < 0 {
            return Err(PlayerError::Mpv(error_text(code)));
        }
        let id = map_int(&result, c"playlist_entry_id");
        sys::mpv_free_node_contents(&mut result);
        id.and_then(|id| u64::try_from(id).ok())
            .ok_or_else(|| PlayerError::Mpv("loadfile returned no entry ID".into()))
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
            sys::mpv_end_file_reason_MPV_END_FILE_REASON_ERROR => Some(PlayerEvent::Failed {
                load_id,
                message: error_text(end.error),
            }),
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
        // SAFETY: this is the only thread waiting on the handle, and the event is
        // read completely before the next wait invalidates it.
        let event = unsafe { &*sys::mpv_wait_event(mpv.ctx.as_ptr(), WAIT_SECONDS) };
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
                loads
                    .current
                    .map(|load_id| PlayerEvent::FirstFrame { load_id })
            }
            sys::mpv_event_id_MPV_EVENT_END_FILE => {
                loads.ended(unsafe { &*event.data.cast::<sys::mpv_event_end_file>() })
            }
            sys::mpv_event_id_MPV_EVENT_PROPERTY_CHANGE => {
                property_event(unsafe { &*event.data.cast::<sys::mpv_event_property>() })
            }
            _ => None,
        };
        if let Some(out) = out {
            on_event(out);
        }
    }
}

fn property_event(property: &sys::mpv_event_property) -> Option<PlayerEvent> {
    // SAFETY: mpv guarantees that `data` points to a value of the stated format.
    let name = unsafe { CStr::from_ptr(property.name) };
    #[allow(non_upper_case_globals)]
    match property.format {
        sys::mpv_format_MPV_FORMAT_DOUBLE => {
            let seconds = unsafe { *property.data.cast::<f64>() };
            match name.to_bytes() {
                b"time-pos" => Some(PlayerEvent::Position { seconds }),
                b"duration" => Some(PlayerEvent::Duration { seconds }),
                _ => None,
            }
        }
        sys::mpv_format_MPV_FORMAT_FLAG => {
            let on = unsafe { *property.data.cast::<c_int>() } != 0;
            match name.to_bytes() {
                b"pause" => Some(PlayerEvent::Paused { paused: on }),
                b"paused-for-cache" => Some(PlayerEvent::Buffering { buffering: on }),
                _ => None,
            }
        }
        _ => None,
    }
}
