# Windows Proof Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Prove on a real Windows PC that web controls can sit on top of mpv video with hardware decoding, resizing, fullscreen and measured startup.

**Architecture:** `player-mpv` wraps libmpv and turns its events into our own, and is testable on Linux with no display. A small Tauri app gives mpv the main window's handle, keeps mpv's child window beneath a transparent WebView2, and records timing. GitHub Actions builds a zip the owner can run without developer tools.

**Tech Stack:** Rust 1.97, Tauri 2.13, `libmpv2` 7.0, `windows` 0.101, plain HTML/JS, GitHub Actions.

**Spec:** `docs/superpowers/specs/2026-12-24-media-client-design.md`, sections 8 (Timing), 9, 12.

## Global Constraints

- Windows 10/11 x64. `player-mpv` must also build and test on Linux.
- Licence `GPL-3.0-or-later` in every `Cargo.toml`.
- Tauri stays on 2.x stable; 3.0 is alpha.
- mpv options: `cache=yes`, `cache-pause-initial=no`, `cache-pause-wait=1`, `demuxer-max-bytes=150MiB`, `demuxer-max-back-bytes=50MiB`, `hwdec=auto-safe`, `network-timeout=10`, `ytdl=no`, `config=no`, `load-scripts=no`.
- Only `http`/`https` addresses reach mpv.
- No bundled addon, media link or Stremio branding.

## Review Focus

1. An address with leading/trailing spaces or a newline: it is trimmed and plays (Task 1).
2. An unreachable or non-video address: a clear failure appears and the next address still plays (Task 1).
3. Opening a second address before the first has started: only the second reports a first frame (Task 1).
4. Closing the window during playback: the process exits within 2 s with no lingering audio (Tasks 1 and 3).
5. A signed address containing `?token=`: reports show only its host (Task 2).

## Files

```text
LICENSE  Cargo.toml  .gitignore
crates/player-mpv/src/lib.rs        Player, PlayerEvent, PlayerError
crates/player-mpv/tests/playback.rs
apps/proof/ui/index.html, main.js, style.css
apps/proof/src-tauri/src/main.rs    Commands and startup
apps/proof/src-tauri/src/layering.rs Windows child-window ordering
apps/proof/src-tauri/src/report.rs  Timing and report text
scripts/fetch-mpv.ps1
.github/workflows/ci.yml, windows-proof.yml
docs/proof/checklist.md, results.md
```

---

### Task 1: Player wrapper

**Files:** Create `LICENSE`, `Cargo.toml`, `.gitignore`, `crates/player-mpv/{Cargo.toml,src/lib.rs}`, `crates/player-mpv/tests/playback.rs`, `.github/workflows/ci.yml`

**Interfaces — Produces:**

```rust
pub struct PlayerConfig { pub window_handle: Option<i64>, pub extra_options: Vec<(String, String)> }
pub enum PlayerEvent {
    Opened { load_id: u64 },
    FirstFrame { load_id: u64 },
    Position { seconds: f64 },
    Duration { seconds: f64 },
    Paused(bool),
    Buffering(bool),
    Ended { load_id: u64 },
    Failed { load_id: u64, message: String },
}
pub enum PlayerError { UnsupportedAddress, Mpv(String) }
impl Player {
    pub fn new(config: PlayerConfig, on_event: impl Fn(PlayerEvent) + Send + 'static) -> Result<Player, PlayerError>;
    pub fn load(&self, address: &str) -> Result<u64, PlayerError>; // returns load_id
    pub fn set_paused(&self, paused: bool) -> Result<(), PlayerError>;
    pub fn seek_to(&self, seconds: f64) -> Result<(), PlayerError>;
    pub fn stop(&self) -> Result<(), PlayerError>;
    pub fn decoder(&self) -> Option<String>;      // property hwdec-current
    pub fn mpv_version(&self) -> String;          // property mpv-version
}
// Drop stops the event thread and destroys mpv.
```

- [ ] **Step 1: Create the workspace.** Members `crates/*` and `apps/proof/src-tauri`; `default-members = ["crates/*"]` so Linux skips the app; resolver 3. Add the full GPL-3.0 text as `LICENSE`. Ignore `target/`, `vendor/mpv/`, `node_modules/`.

- [ ] **Step 2: Install test tools:** `sudo apt-get install -y libmpv-dev ffmpeg`

- [ ] **Step 3: Write failing tests.** A helper creates a 3-second 320×180 clip with `ffmpeg -f lavfi -i testsrc=duration=3:size=320x180:rate=25` and serves it from `127.0.0.1` with a small threaded HTTP server that supports `Range` and a `/slow.mkv` path delayed 2 s. Players use extra options `vo=null`, `ao=null`. `wait_for` collects events for up to 5 s.

```rust
#[test] fn opens_then_shows_first_frame() {
    let id = player.load(&server.url("/clip.mkv")).unwrap();
    let events = rx.wait_for(|e| matches!(e, FirstFrame { load_id } if *load_id == id));
    assert!(index_of_opened(&events, id) < index_of_first_frame(&events, id));
}
#[test] fn trims_address() { assert!(player.load(&format!("  {}\n", server.url("/clip.mkv"))).is_ok()); }
#[test] fn refuses_other_schemes() {
    for a in ["file:///etc/passwd", "edl://x", "lavf://x", "C:\\a.mkv", "", "--vo=x"] {
        assert!(matches!(player.load(a), Err(PlayerError::UnsupportedAddress)), "{a}");
    }
}
#[test] fn failure_does_not_break_next_load() {
    let bad = player.load(&server.url("/missing")).unwrap();
    rx.wait_for(|e| matches!(e, Failed { load_id, .. } if *load_id == bad));
    let good = player.load(&server.url("/clip.mkv")).unwrap();
    rx.wait_for(|e| matches!(e, FirstFrame { load_id } if *load_id == good));
}
#[test] fn replaced_load_reports_no_first_frame() {
    let a = player.load(&server.url("/slow.mkv")).unwrap();
    let b = player.load(&server.url("/clip.mkv")).unwrap();
    let events = rx.wait_for(|e| matches!(e, FirstFrame { load_id } if *load_id == b));
    assert!(!events.iter().any(|e| matches!(e, FirstFrame { load_id } if *load_id == a)));
}
#[test] fn first_frame_reported_once_despite_seek() {
    // load, wait for first frame, seek_to(1.0), wait 1 s
    assert_eq!(count_first_frames(&events, id), 1);
}
#[test] fn drop_while_playing_returns_quickly() {
    // start playing, then:
    let t = Instant::now(); drop(player); assert!(t.elapsed() < Duration::from_secs(2));
}
```

- [ ] **Step 4: Run** `cargo test -p player-mpv`. Expected: compile failure, `Player` not found.

- [ ] **Step 5: Implement `Player`.** Set every global mpv option in `Mpv::with_initializer`, plus `idle=yes`, `force-window=no`, `keep-open=no`, and `wid` when a handle is given; apply `extra_options` last. On Linux set the C numeric locale first, which mpv requires. One thread owns `wait_event(0.1)` and checks a stop flag. Observe `time-pos`, `duration`, `pause`, `paused-for-cache`.
  Load tracking: `load` pushes an ID to a pending queue, then sends `loadfile <address> replace`. `StartFile` pops it as current. `FileLoaded` emits `Opened`; the first `PlaybackRestart` after it emits `FirstFrame`. An end caused by an error emits `Failed`; reaching the end emits `Ended`; an end caused by replacement or stop emits nothing. If a replaced load never produces `StartFile`, discard pending IDs using mpv's `playlist_entry_id`, read through `libmpv2-sys` if the wrapper hides it.

- [ ] **Step 6: Run** `cargo test -p player-mpv`. Expected: 7 passed. Run it 10 times to catch timing faults.

- [ ] **Step 7: Add `ci.yml`:** on push, Ubuntu, install the Step 2 packages, then `cargo fmt --check`, `cargo clippy -- -D warnings`, `cargo test`.

- [ ] **Step 8: Commit** `Add mpv player wrapper`

---

### Task 2: Proof app

**Files:** Create everything under `apps/proof/`.

**Interfaces — Consumes:** Task 1. **Produces:** `video-proof.exe` and Tauri commands `open(address)`, `set_paused(paused)`, `seek_to(seconds)`, `toggle_fullscreen()`, `get_report() -> String`; event `player` carrying a serialised `PlayerEvent`.

- [ ] **Step 1: Write failing tests in `report.rs`** (pure code, no Tauri or Windows types):

```rust
pub struct StartTiming { pub host: String, pub opened_ms: Option<u64>, pub first_frame_ms: Option<u64>, pub error: Option<String> }
pub struct SystemInfo { pub app: String, pub mpv: String, pub windows: String, pub decoder: Option<String>, pub scale: f64, pub monitors: usize }
pub fn host_only(address: &str) -> String;
pub fn format_report(info: &SystemInfo, starts: &[StartTiming]) -> String;

#[test] fn host_hides_private_parts() {
    assert_eq!(host_only("https://u:p@cdn.example.com:8443/a/b.mkv?token=SECRET"), "cdn.example.com");
}
#[test] fn report_has_median_and_no_secret() {
    let text = format_report(&info(), &[start(900), start(400), start(700)]);
    assert!(text.contains("Median first frame: 700 ms"));
    assert!(!text.contains("SECRET")); // info/error fixtures contain a full address with SECRET
}
#[test] fn report_works_with_no_starts() { assert!(format_report(&info(), &[]).contains("No starts recorded")); }
```

  Any `http(s)://…` text inside an error is replaced by its host.

- [ ] **Step 2: Run** `rustc --edition 2024 --test apps/proof/src-tauri/src/report.rs` with only the standard library used in that file. Expected: compile failure, then implement, then 3 passed.

- [ ] **Step 3: Implement the window.** Tauri config: 1280×720, minimum 960×600, `transparent: true`, decorations on, content policy `default-src 'self'; style-src 'self'; script-src 'self'`. `html, body` have a transparent background. Create `Player` at startup, before any address is entered, using the main window's `HWND` as an unsigned 32-bit value.

- [ ] **Step 4: Implement `layering.rs`:** `pub fn keep_video_below(main: HWND)`. Enumerate direct children, find the one whose class is `mpv`, and call `SetWindowPos(child, HWND_BOTTOM, …, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE)`. Call it on `Opened`, on `FirstFrame`, and after resize or fullscreen changes. Read `stremio-shell-ng` for reference; if code is copied, credit it in the file and note GPL-3.0.

- [ ] **Step 5: Build the test UI.** Address box, Open, Pause, seek bar, −10/+10, Fullscreen, Copy report; a half-transparent bar over the bottom of the video; a solid coloured square that follows the pointer, to reveal overlay lag; live Opened/First frame times. Show text through `textContent` only.

- [ ] **Step 6: Commit** `Add Windows video proof app`

---

### Task 3: Build it and get a result

**Files:** Create `scripts/fetch-mpv.ps1`, `.github/workflows/windows-proof.yml`, `docs/proof/checklist.md`, `docs/proof/results.md`

- [ ] **Step 1: Write `fetch-mpv.ps1`.** Parameters `-Url` and `-Sha256`. Download an x86_64 (not `v3`) `mpv-dev` archive, stop if the hash differs, extract to `vendor/mpv`, and create `mpv.lib` from the DLL's exports with `dumpbin` and `lib /machine:x64`. The first build uses the latest release from `zhongfly/mpv-winbuild` and prints its URL and hash; commit those values to the workflow.

- [ ] **Step 2: Write `windows-proof.yml`:** `windows-latest`, manual trigger and pushes touching `apps/proof`, `crates/player-mpv` or the script. Run `cargo test -p video-proof`, build release with `LIB` including `vendor/mpv`, then upload `video-proof.zip` holding the exe, `libmpv-2.dll`, `LICENSE`, the mpv build address and the checklist.

- [ ] **Step 3: Push and check the run.** Expected: green, with the artifact attached. Fix build failures here before asking the owner for anything.

- [ ] **Step 4: Write the checklist** with pass/fail boxes:
  1. Video appears and controls are visible on top.
  2. Buttons and pointer square respond over moving video.
  3. Resizing quickly leaves no lasting gaps, flicker or misplaced video.
  4. Fullscreen on and off, five times.
  5. Moving between monitors, and 100%/150% scaling.
  6. An `.mkv` with AC3 or DTS sound; one with ASS subtitles.
  7. 4K HEVC plays smoothly and the report names a hardware decoder.
  8. HDR on an HDR display, if available.
  9. A bad address shows an error and the next one plays.
  10. Closing mid-video ends the sound and the process within 2 s.
  11. Open the same direct link 10 times, then Copy report.

- [ ] **Step 5: Hand the owner the download and checklist, then stop** until they report back.

- [ ] **Step 6: Record `results.md`** with the report and a decision:
  - Items 1–7, 9 and 10 pass: keep this layout.
  - Items 1–5 fail and one focused fix does not solve it: repeat with controls in a transparent top-level window owned by the player window, then rerun items 1–5.
  - HDR alone fails: continue and record it as a known issue.

- [ ] **Step 7: Commit** `Record Windows proof results`
