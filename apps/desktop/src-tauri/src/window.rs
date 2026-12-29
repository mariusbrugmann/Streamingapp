//! The window, with the video below the interface.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use media_app::{
    App, ReadingPace, Services, Updates,
    api::{About, AppError, AppEvent, Command, ErrorCode, Reply, UpdateState, UpdateStatus},
};
use media_core::{
    database::Database, player::PlayerEvent, probe::HttpProber, secrets_windows::DpapiSecretBox,
};
use player_mpv::{MpvPlayer, PlayerConfig};
use tauri::{
    AppHandle, Emitter, Manager, State, WebviewWindow, WebviewWindowBuilder, Window, WindowEvent,
    webview::NewWindowResponse,
};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::mpsc;
use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};

use crate::{
    accent::Accent,
    layering, logo,
    startup::{StartupError, is_own_page, is_web_address, is_youtube, link_in},
    stremio_links::windows::Registration,
    torrents::Torrents,
    updater::windows::Updater,
};

const EXIT_LIMIT: Duration = Duration::from_millis(1500);
/// When the installer of a new version has to be written and started, too.
const INSTALL_LIMIT: Duration = Duration::from_secs(60);
/// For stopping what plays, telling addons so, and deleting what torrents stored. The window is
/// already gone then. Taking the player down comes on top, which can take half a second.
const LAST_WORDS: Duration = Duration::from_millis(700);
/// Enough for the page to draw after it has asked for its first data.
const DRAWING: Duration = Duration::from_millis(100);
/// A page that never asks for anything is shown too, so that its fault can be seen.
const SHOW_ANYWAY: Duration = Duration::from_secs(5);

/// Appends a timed line to the file named by STREAMINGAPP_TRACE, for the build's own test.
fn trace(stage: &str) {
    static STARTED: LazyLock<Instant> = LazyLock::new(Instant::now);
    let elapsed = STARTED.elapsed().as_millis();
    if let Some(path) = std::env::var_os("STREAMINGAPP_TRACE")
        && let Ok(mut file) = OpenOptions::new().create(true).append(true).open(path)
    {
        // Only the test reads this.
        let _ = writeln!(file, "{elapsed} ms: {stage}");
    }
}

struct Shell {
    /// Empty while closing.
    running: Mutex<Option<Running>>,
    closing: AtomicBool,
    shown: AtomicBool,
    fullscreen: AtomicBool,
}

struct Running {
    app: Arc<App>,
    player: Arc<MpvPlayer>,
    updater: Arc<Updater>,
}

/// Why nothing works, when the app could not start.
struct Failed(AppError);

fn lock(running: &Mutex<Option<Running>>) -> MutexGuard<'_, Option<Running>> {
    running.lock().unwrap_or_else(PoisonError::into_inner)
}

#[tauri::command]
async fn dispatch(command: Command, window: WebviewWindow) -> Result<Reply, AppError> {
    if matches!(command, Command::GetSnapshot) {
        let window = window.clone();
        tauri::async_runtime::spawn(async move {
            tokio::time::sleep(DRAWING).await;
            show(window.app_handle());
        });
    }
    if let Some(Failed(error)) = window.try_state::<Failed>().as_deref() {
        return Err(error.clone());
    }
    let shell: State<Shell> = window.state();
    let app = lock(&shell.running).as_ref().map(|r| r.app.clone());
    match app {
        Some(app) => app.dispatch(command).await,
        None => Err(AppError::new(ErrorCode::Internal, "The app is closing.")),
    }
}

// Off the main thread, which has to be free while the window changes.
#[tauri::command(async)]
fn set_fullscreen(on: bool, window: WebviewWindow) -> Result<(), AppError> {
    window
        .set_fullscreen(on)
        .map_err(|_| AppError::new(ErrorCode::Internal, "The window could not change its size."))
}

/// Makes the window visible the first time.
fn show(app: &AppHandle) {
    let shell: State<Shell> = app.state();
    if !shell.shown.swap(true, Ordering::SeqCst) {
        trace("shown");
        bring_forward(app);
    }
}

fn bring_forward(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        // Failing here leaves the window where it was, which is all that can be done.
        let _ = window.unminimize();
        let _ = window.show();
        let _ = window.set_focus();
    }
}

fn build_window(app: &AppHandle, accent: Option<&Accent>) -> tauri::Result<WebviewWindow> {
    let config = &app.config().app.windows[0];
    let browser = app.clone();
    // Before the page loads, so that it never shows in another colour first.
    let colour = accent.and_then(Accent::colour).unwrap_or_default();
    WebviewWindowBuilder::from_config(app, config)?
        // It would save whatever is typed, and so the private keys in addon links.
        .general_autofill_enabled(false)
        // Its cache would keep the addresses of posters, which can hold such keys too.
        .incognito(true)
        .prevent_overflow()
        .initialization_script(format!("window.accentColour = {colour:?};"))
        .on_navigation(is_own_page)
        .on_new_window(move |url, _| {
            if is_youtube(&url) {
                // Without a browser there is nothing to open.
                let _ = browser.opener().open_url(url.as_str(), None::<&str>);
            }
            NewWindowResponse::Deny
        })
        .build()
}

fn start(app: &AppHandle, window: &WebviewWindow) -> Result<Running, AppError> {
    let folder = app
        .path()
        .app_data_dir()
        .map_err(|_| StartupError::Folder)?;
    fs::create_dir_all(&folder).map_err(|_| StartupError::Folder)?;
    let cache_dir = app
        .path()
        .app_local_data_dir()
        .map_err(|_| StartupError::Folder)?
        .join("cache");
    let database = Database::open(&folder.join("app.db")).map_err(StartupError::Data)?;

    let main = window.hwnd().map_err(|_| StartupError::Player)?.0 as isize;
    let config = PlayerConfig {
        // Windows handles fit in 32 bits, and mpv refuses negative values.
        window_handle: Some(i64::from(main as u32)),
        ..PlayerConfig::default()
    };
    let (events, player_events) = mpsc::unbounded_channel();
    let last_position = Mutex::new(0.0);
    let player = MpvPlayer::new(config, move |event| {
        match event {
            PlayerEvent::Opened { .. } | PlayerEvent::FirstFrame { .. } => {
                trace(&format!("{event:?}"));
                layering::keep_video_below(main);
            }
            PlayerEvent::Failed { .. } => trace("failed"),
            PlayerEvent::Ended { .. } | PlayerEvent::Seeking { .. } => trace(&format!("{event:?}")),
            // Only jumps. The first one of a file is where it was asked to begin.
            PlayerEvent::Position { seconds, .. } => {
                let mut last = last_position.lock().unwrap_or_else(PoisonError::into_inner);
                if (seconds - *last).abs() > 2.0 {
                    trace(&format!("{event:?}, after {last:.1}"));
                }
                *last = seconds;
            }
            _ => {}
        }
        // The app stops listening just before the player goes.
        let _ = events.send(event);
    })
    .map_err(|_| StartupError::Player)?;
    let player = Arc::new(player);

    let monitor = window.current_monitor().ok().flatten();
    let height = monitor.map_or(1080, |monitor| monitor.size().height);
    let (browser, page) = (app.clone(), app.clone());
    let updater = Arc::new(Updater::new(app.clone()));
    let services = Services {
        reading: ReadingPace::default(),
        updates: updater.clone(),
        notices: app
            .path()
            .resource_dir()
            .unwrap_or_default()
            .join("notices.json"),
        database,
        secrets: Arc::new(DpapiSecretBox),
        player: player.clone(),
        player_events,
        torrents: Arc::new(Torrents::new(&cache_dir)),
        prober: Arc::new(HttpProber::new().map_err(|_| StartupError::Player)?),
        open_in_browser: Arc::new(move |url| {
            if is_web_address(url) {
                // Without a browser there is nothing to open.
                let _ = browser.opener().open_url(url.as_str(), None::<&str>);
            }
        }),
        cache_dir,
        // Without this folder, saving a file says so.
        downloads: app.path().download_dir().ok(),
        about: About {
            version: app.package_info().version.to_string(),
            player_version: player.mpv_version(),
            torrent_engine_version: torrent_engine::VERSION.to_owned(),
        },
        links: Arc::new(Registration),
        display_height: u16::try_from(height).unwrap_or(u16::MAX),
    };
    // Setting up starts tasks, so it has to happen inside the runtime.
    let app = tauri::async_runtime::block_on(async {
        App::new(services, move |event| {
            let ready = matches!(
                event,
                AppEvent::UpdateChanged {
                    state: UpdateState {
                        status: UpdateStatus::Installing,
                        ..
                    }
                }
            );
            // Only fails while the window is closing.
            let _ = page.emit("app", event);
            if ready {
                close(page.clone());
            }
        })
    })?;
    // `args` would panic at one that is not Unicode, which no link is.
    let arguments = std::env::args_os().filter_map(|a| a.into_string().ok());
    receive_link(&app, &arguments.collect::<Vec<_>>());
    Ok(Running {
        app: Arc::new(app),
        player,
        updater,
    })
}

fn receive_link(app: &App, arguments: &[String]) {
    if let Some(link) = link_in(arguments) {
        trace("link");
        app.receive_link(link);
    }
}

/// Closes the app, and installs the new version if there is one. Closing mpv's window needs the
/// main thread to keep running, so it happens elsewhere.
fn close(handle: AppHandle) {
    let shell: State<Shell> = handle.state();
    if shell.closing.swap(true, Ordering::SeqCst) {
        return;
    }
    if let Some(window) = handle.get_webview_window("main") {
        // The sound stops a moment later.
        let _ = window.hide();
    }
    thread::spawn(move || {
        let began = Instant::now();
        let shell: State<Shell> = handle.state();
        // On its own line, so that commands arriving now are refused instead of waiting.
        let running = lock(&shell.running).take();
        let installs = running.as_ref().is_some_and(|r| r.app.update_ready());
        end_after(if installs { INSTALL_LIMIT } else { EXIT_LIMIT });
        if let Some(Running {
            app,
            player,
            updater,
        }) = running
        {
            // First of all the sound. A command still at work can hold on to the app.
            tauri::async_runtime::block_on(async {
                let _ = app.dispatch(Command::Stop).await;
                trace("stopped");
                app.finish(LAST_WORDS.saturating_sub(began.elapsed())).await;
                trace("finished");
            });
            drop(app);
            // The app lets go of the player a moment later, from its own tasks.
            while Arc::strong_count(&player) > 1 {
                thread::sleep(Duration::from_millis(5));
            }
            trace("app gone");
            drop(player);
            trace("player destroyed");
            if installs {
                // So that the next start is not taken for a second one.
                tauri_plugin_single_instance::destroy(&handle);
                trace("installing");
                let result = updater.install();
                // Only reached when it failed. The version before still works.
                trace(&format!("not installed: {result:?}"));
                handle.restart();
            }
        }
        handle.exit(0);
    });
}

/// Ends the process if it is still there by then.
fn end_after(limit: Duration) {
    thread::spawn(move || {
        thread::sleep(limit);
        trace("closing took too long; ending the process");
        // A normal exit runs shutdown code in every loaded library, which can wait
        // forever on threads that are already gone.
        // SAFETY: ending our own process needs nothing to be valid afterwards.
        unsafe {
            let _ = TerminateProcess(GetCurrentProcess(), 0);
        }
    });
}

fn on_window_event(window: &Window, event: &WindowEvent) {
    match event {
        WindowEvent::CloseRequested { api, .. } => {
            trace("close requested");
            api.prevent_close();
            close(window.app_handle().clone());
        }
        WindowEvent::Resized(_)
        | WindowEvent::Moved(_)
        | WindowEvent::ScaleFactorChanged { .. } => {
            if let Ok(handle) = window.hwnd() {
                layering::keep_video_below(handle.0 as isize);
            }
            let Some(shell) = window.try_state::<Shell>() else {
                return;
            };
            let now = window.is_fullscreen().unwrap_or(false);
            if shell.fullscreen.swap(now, Ordering::SeqCst) != now {
                // The page only misses this while the window is closing.
                let _ = window.emit("fullscreen", now);
            }
        }
        _ => {}
    }
}

pub fn run() {
    trace("started");
    tauri::Builder::default()
        // Must come first, so that a second start ends before it does anything.
        .plugin(tauri_plugin_single_instance::init(|app, arguments, _| {
            trace("started again");
            // Missing while the first start is still setting up.
            if let Some(shell) = app.try_state::<Shell>() {
                let running = lock(&shell.running).as_ref().map(|r| r.app.clone());
                if let Some(app) = running {
                    receive_link(&app, &arguments);
                }
            }
            bring_forward(app);
        }))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(|app| {
            let handle = app.handle().clone();
            let accent = Accent::new();
            let window = build_window(&handle, accent.as_ref())?;
            if let Some(accent) = accent {
                let page = window.clone();
                let handle = window.hwnd()?.0 as isize;
                if let Some(colour) = accent.colour() {
                    logo::windows::show(handle, &colour);
                }
                accent.on_change(move |colour| {
                    trace(&format!("accent {colour}"));
                    logo::windows::show(handle, &colour);
                    // Only fails while the window is closing.
                    let _ = page.emit("accent", colour);
                });
                app.manage(accent);
            }
            let running = match start(&handle, &window) {
                Ok(running) => Some(running),
                Err(error) => {
                    trace(&error.message);
                    app.manage(Failed(error));
                    None
                }
            };
            app.manage(Shell {
                running: Mutex::new(running),
                closing: AtomicBool::new(false),
                shown: AtomicBool::new(false),
                fullscreen: AtomicBool::new(false),
            });
            thread::spawn(move || {
                thread::sleep(SHOW_ANYWAY);
                show(&handle);
            });
            Ok(())
        })
        .on_window_event(on_window_event)
        .invoke_handler(tauri::generate_handler![dispatch, set_fullscreen])
        .run(tauri::generate_context!())
        .expect("the app could not start");
}
