#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod layering;
#[cfg_attr(not(windows), allow(dead_code))]
mod startup;
#[cfg_attr(not(windows), allow(dead_code))]
mod stremio_links;
#[cfg_attr(not(windows), allow(dead_code))]
mod torrents;
#[cfg(windows)]
mod window;

fn main() {
    #[cfg(windows)]
    window::run();
    #[cfg(not(windows))]
    eprintln!("This app only runs on Windows.");
}
