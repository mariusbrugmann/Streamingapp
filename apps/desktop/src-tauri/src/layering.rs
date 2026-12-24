//! Keeps mpv's window beneath the web view.
//!
//! mpv creates its own child of the main window. The web view is another child, and
//! being transparent it shows whatever sibling lies under it.

use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{
        GW_CHILD, GW_HWNDNEXT, GetClassNameW, GetWindow, HWND_BOTTOM, SWP_ASYNCWINDOWPOS,
        SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SetWindowPos,
    },
};

/// `main` is the raw handle of the main window. Does nothing until mpv has a window.
pub fn keep_video_below(main: isize) {
    // SAFETY: these calls accept stale handles and report failure instead.
    unsafe {
        let mut child = GetWindow(HWND(main as *mut _), GW_CHILD);
        while let Ok(window) = child {
            if class_name(window) == "mpv" {
                // mpv's window belongs to its own thread, so do not wait for it.
                let _ = SetWindowPos(
                    window,
                    Some(HWND_BOTTOM),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
                );
                return;
            }
            child = GetWindow(window, GW_HWNDNEXT);
        }
    }
}

fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 64];
    // SAFETY: the buffer is valid for the length its slice reports.
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..usize::try_from(length).unwrap_or(0)])
}
