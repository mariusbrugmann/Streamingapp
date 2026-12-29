#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(windows)]
mod accent;
#[cfg(windows)]
mod layering;
#[cfg_attr(not(windows), allow(dead_code))]
mod logo;
#[cfg_attr(not(windows), allow(dead_code))]
mod startup;
#[cfg_attr(not(windows), allow(dead_code))]
mod stremio_links;
#[cfg_attr(not(windows), allow(dead_code))]
mod torrents;
#[cfg_attr(not(windows), allow(dead_code))]
mod updater;
#[cfg(windows)]
mod window;

fn main() {
    #[cfg(windows)]
    {
        let arguments = std::env::args_os().filter_map(|a| a.into_string().ok());
        if startup::asks_to_give_links_back(&arguments.collect::<Vec<_>>()) {
            use media_app::LinkRegistration;
            // The app is being removed either way.
            let _ = stremio_links::windows::Registration.set(false);
            return;
        }
        window::run();
    }
    #[cfg(not(windows))]
    eprintln!("This app only runs on Windows.");
}
