//! Measures how long an app takes from a click to the first picture, by looking at the screen,
//! so that it treats every app the same. See item 33 of `docs/app/checklist.md`.

#![cfg_attr(not(windows), allow(dead_code))]

mod report;
mod screen;
mod site;

#[cfg(windows)]
mod windows;

fn main() {
    #[cfg(windows)]
    if let Err(error) = windows::run() {
        eprintln!("{error}");
        windows::wait_for_enter("Press Enter to close.");
        std::process::exit(1);
    }
    #[cfg(not(windows))]
    eprintln!("This program only works on Windows.");
}
