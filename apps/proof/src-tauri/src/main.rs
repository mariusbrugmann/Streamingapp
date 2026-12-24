//! Test app for one question: do web controls work on top of mpv video on Windows?

#![windows_subsystem = "windows"]

#[cfg(not(windows))]
compile_error!("the proof app only runs on Windows");

#[path = "../../../desktop/src-tauri/src/layering.rs"]
mod layering;
mod report;

use std::{
    collections::HashMap,
    fs::OpenOptions,
    io::Write,
    os::windows::process::CommandExt,
    process::Command,
    sync::{Arc, LazyLock, Mutex},
    thread,
    time::{Duration, Instant},
};

use media_core::player::{LoadRequest, Player, PlayerError, PlayerEvent};
use player_mpv::{MpvPlayer, PlayerConfig};
use report::{StartTiming, SystemInfo, format_report, host_only};
use tauri::{AppHandle, Emitter, Manager, State, WebviewWindow, WindowEvent};
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const EXIT_LIMIT: Duration = Duration::from_millis(1500);

/// Appends a timed line to the file named by VIDEO_PROOF_TRACE, for the build's own test.
fn trace(stage: &str) {
    static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);
    let elapsed = STARTED.elapsed().as_millis();
    if let Some(path) = std::env::var_os("VIDEO_PROOF_TRACE")
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
    {
        let _ = writeln!(file, "{elapsed} ms: {stage}");
    }
}

#[derive(Default)]
struct Starts {
    /// Load ID to its start time and its place in `timings`.
    pending: HashMap<u64, (Instant, usize)>,
    timings: Vec<StartTiming>,
}

impl Starts {
    fn record(&mut self, event: &PlayerEvent) {
        let (PlayerEvent::Opened { load_id }
        | PlayerEvent::FirstFrame { load_id }
        | PlayerEvent::Failed { load_id, .. }) = event
        else {
            return;
        };
        let Some(&(started, index)) = self.pending.get(load_id) else {
            return;
        };
        let elapsed = Some(u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX));
        let timing = &mut self.timings[index];
        match event {
            PlayerEvent::Opened { .. } => timing.opened_ms = elapsed,
            PlayerEvent::FirstFrame { .. } => timing.first_frame_ms = elapsed,
            PlayerEvent::Failed { reason, .. } => timing.error = Some(reason.to_string()),
            _ => {}
        }
    }
}

struct Proof {
    player: Mutex<Option<MpvPlayer>>,
    starts: Arc<Mutex<Starts>>,
}

impl Proof {
    fn with_player<T>(
        &self,
        action: impl FnOnce(&MpvPlayer) -> Result<T, PlayerError>,
    ) -> Result<T, String> {
        let player = self.player.lock().unwrap();
        let player = player.as_ref().ok_or("the player is closing")?;
        action(player).map_err(|e| e.to_string())
    }
}

// Commands run off the main thread: mpv's window can need the main thread to answer
// messages while a command is in progress.

#[tauri::command(async)]
fn open(address: String, proof: State<'_, Proof>) -> Result<(), String> {
    proof.with_player(|player| {
        // Held across `load` so its first events cannot be handled before it is listed.
        let mut starts = proof.starts.lock().unwrap();
        let started = Instant::now();
        let load_id = player.load(&LoadRequest::parse(&address)?)?;
        starts.timings.push(StartTiming {
            host: host_only(address.trim()),
            ..StartTiming::default()
        });
        let index = starts.timings.len() - 1;
        starts.pending.insert(load_id, (started, index));
        Ok(())
    })
}

/// An address given on the command line, opened as soon as the page is ready.
#[tauri::command]
fn initial_address() -> Option<String> {
    std::env::args().nth(1)
}

#[tauri::command(async)]
fn set_paused(paused: bool, proof: State<'_, Proof>) -> Result<(), String> {
    proof.with_player(|player| player.set_paused(paused))
}

#[tauri::command(async)]
fn seek_to(seconds: f64, proof: State<'_, Proof>) -> Result<(), String> {
    proof.with_player(|player| player.seek_to(seconds))
}

#[tauri::command(async)]
fn toggle_fullscreen(window: WebviewWindow) -> Result<(), String> {
    let on = window.is_fullscreen().map_err(|e| e.to_string())?;
    window.set_fullscreen(!on).map_err(|e| e.to_string())
}

#[tauri::command(async)]
fn get_report(window: WebviewWindow, proof: State<'_, Proof>) -> Result<String, String> {
    let (mpv, decoder) = proof.with_player(|p| Ok((p.mpv_version(), p.decoder())))?;
    let info = SystemInfo {
        app: env!("CARGO_PKG_VERSION").to_owned(),
        mpv,
        windows: windows_version(),
        decoder,
        scale: window.scale_factor().unwrap_or(1.0),
        monitors: window.available_monitors().map_or(0, |m| m.len()),
    };
    Ok(format_report(&info, &proof.starts.lock().unwrap().timings))
}

fn windows_version() -> String {
    Command::new("cmd")
        .args(["/C", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .unwrap_or_default()
}

fn handle_of(window: &WebviewWindow) -> tauri::Result<isize> {
    Ok(window.hwnd()?.0 as isize)
}

fn start_player(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let window = app.get_webview_window("main").ok_or("no main window")?;
    let main = handle_of(&window)?;
    let starts = Arc::new(Mutex::new(Starts::default()));
    let config = PlayerConfig {
        // Windows handles fit in 32 bits, and mpv refuses negative values.
        window_handle: Some(i64::from(main as u32)),
        ..PlayerConfig::default()
    };
    let player = MpvPlayer::new(config, {
        let (app, starts) = (app.clone(), starts.clone());
        move |event| {
            if !matches!(
                event,
                PlayerEvent::Position { .. } | PlayerEvent::Duration { .. }
            ) {
                trace(&format!("{event:?}"));
            }
            starts.lock().unwrap().record(&event);
            if matches!(
                event,
                PlayerEvent::Opened { .. } | PlayerEvent::FirstFrame { .. }
            ) {
                layering::keep_video_below(main);
            }
            let _ = app.emit("player", event);
        }
    })?;
    app.manage(Proof {
        player: Mutex::new(Some(player)),
        starts,
    });
    Ok(())
}

/// Closing mpv's window needs the main thread to keep running, so it happens elsewhere.
fn close(app: AppHandle) {
    thread::spawn(|| {
        thread::sleep(EXIT_LIMIT);
        trace("closing took too long; ending the process");
        // A normal exit runs shutdown code in every loaded library, which can wait
        // forever on threads that are already gone.
        // SAFETY: ending our own process needs nothing to be valid afterwards.
        unsafe {
            let _ = TerminateProcess(GetCurrentProcess(), 0);
        }
    });
    thread::spawn(move || {
        let player = app.state::<Proof>().player.lock().unwrap().take();
        trace("destroying the player");
        drop(player);
        trace("player destroyed");
        app.exit(0);
    });
}

fn main() {
    trace("started");
    tauri::Builder::default()
        .setup(|app| start_player(app.handle()))
        .on_window_event(|window, event| match event {
            WindowEvent::CloseRequested { api, .. } => {
                trace("close requested");
                api.prevent_close();
                let _ = window.hide();
                close(window.app_handle().clone());
            }
            WindowEvent::Resized(_)
            | WindowEvent::Moved(_)
            | WindowEvent::ScaleFactorChanged { .. } => {
                if let Ok(handle) = window.hwnd() {
                    layering::keep_video_below(handle.0 as isize);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            open,
            initial_address,
            set_paused,
            seek_to,
            toggle_fullscreen,
            get_report
        ])
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
