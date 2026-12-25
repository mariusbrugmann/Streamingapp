//! Talks to the user, and reads the screen and the mouse.

use std::{
    fmt::Write as _,
    fs, io,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{
        BLACKNESS, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, GetDC, GetPixel, HDC,
        PatBlt, SRCCOPY, SelectObject,
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
        WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN},
    },
};

use crate::{
    report::Report,
    screen::{Rgb, Watch},
    site,
};

const PORT: u16 = 7125;
const EVERY: Duration = Duration::from_millis(5);

struct App {
    name: String,
    version: String,
    starts: Vec<u32>,
    /// Milliseconds from one look at the screen to the next.
    pace: f32,
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let folder = folder()?;
    let address = site::serve(PORT, folder.join("clip.mp4"))
        .map_err(|e| format!("The clip could not be served: {e}"))?;
    println!("This measures how long an app takes from your click to the first picture.\n");
    println!("Install this addon in both apps:\n\n    {address}\n");
    println!(
        "It has {} films of one plain colour. Use the app on your main",
        site::FILMS
    );
    println!("screen, as large as it gets, and move this window out of the way.\n");

    let mut apps = Vec::new();
    for which in ["first", "second"] {
        let name = ask(&format!("Name of the {which} app (nothing to stop):"))?;
        if name.is_empty() {
            break;
        }
        let version = ask("Its version:")?;
        println!("\nPlay each film once: open its page, wait two seconds, and click what");
        println!("starts it. Go back when the colour shows. Every start is counted here.\n");
        let (starts, pace) = measure(site::FILMS);
        println!("\n{name}: {}\n", Report::of(&starts));
        apps.push(App {
            name,
            version,
            starts,
            pace,
        });
        // What was measured stays, even when the second app is never tried.
        fs::write(folder.join("comparison.txt"), text(&apps))?;
    }
    println!(
        "The results are in {}.",
        folder.join("comparison.txt").display()
    );
    wait_for_enter("Press Enter to close.");
    Ok(())
}

fn folder() -> io::Result<PathBuf> {
    let mut path = std::env::current_exe()?;
    path.pop();
    Ok(path)
}

fn ask(question: &str) -> io::Result<String> {
    println!("{question}");
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(answer.trim().to_owned())
}

pub fn wait_for_enter(why: &str) {
    let _ = ask(why);
}

/// Everything that is written down. Nothing else that was on the screen is kept.
fn text(apps: &[App]) -> String {
    let mut text = format!(
        "From click to first picture\nWindows {}\n",
        windows_version()
    );
    for app in apps {
        let times: Vec<String> = app.starts.iter().map(u32::to_string).collect();
        let _ = write!(
            text,
            "\n{} {}\n{}\n{}\nLooked at the screen every {:.1} ms\n",
            app.name,
            app.version,
            Report::of(&app.starts),
            times.join(" "),
            app.pace
        );
    }
    text
}

fn windows_version() -> String {
    let read = |name: &str| {
        let key = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        windows_registry::LOCAL_MACHINE.open(key)?.get_string(name)
    };
    let part = |name| read(name).unwrap_or_default();
    format!("{} build {}", part("DisplayVersion"), part("CurrentBuild"))
}

/// The starts, and how long one look at the screen took on average.
fn measure(count: usize) -> (Vec<u32>, f32) {
    let screen = Screen::new();
    let (mut watch, mut starts) = (Watch::default(), Vec::new());
    let (began, mut pressed, mut looks) = (Instant::now(), false, 0_u16);
    let mut pace = 0.0;
    while starts.len() < count {
        // The moment it is let go, which is when buttons act.
        let down = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) } < 0;
        let clicked = pressed && !down;
        pressed = down;
        let now = u64::try_from(began.elapsed().as_millis()).unwrap_or(u64::MAX);
        if let Some(start) = watch.sample(now, clicked, &screen.colours()) {
            starts.push(start);
            println!("{} of {count}: {start} ms", starts.len());
        }
        looks = looks.saturating_add(1);
        if looks < u16::MAX {
            pace = began.elapsed().as_secs_f32() * 1000.0 / f32::from(looks);
        }
        thread::sleep(EVERY);
    }
    (starts, pace)
}

/// The main screen. Its nine points are copied one by one, and nothing around them.
struct Screen {
    from: HDC,
    to: HDC,
    points: [POINT; 9],
}

impl Screen {
    fn new() -> Screen {
        unsafe {
            // Otherwise Windows gives a smaller screen when it enlarges everything.
            let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let (width, height) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let from = GetDC(None::<HWND>);
            let to = CreateCompatibleDC(Some(from));
            SelectObject(to, CreateCompatibleBitmap(from, 9, 1).into());
            let _ = PatBlt(to, 0, 0, 9, 1, BLACKNESS);
            let at = |n: i32| POINT {
                x: width * (n % 3 + 1) / 4,
                y: height * (n / 3 + 1) / 4,
            };
            Screen {
                from,
                to,
                points: [0, 1, 2, 3, 4, 5, 6, 7, 8].map(at),
            }
        }
    }

    fn colours(&self) -> [Rgb; 9] {
        let mut x = 0;
        self.points.map(|point| unsafe {
            let _ = BitBlt(
                self.to,
                x,
                0,
                1,
                1,
                Some(self.from),
                point.x,
                point.y,
                SRCCOPY,
            );
            let [red, green, blue, _] = GetPixel(self.to, x, 0).0.to_le_bytes();
            x += 1;
            Rgb(red, green, blue)
        })
    }
}
