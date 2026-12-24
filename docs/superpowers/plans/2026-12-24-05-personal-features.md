# Personal Features Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** The app remembers what someone watches: it resumes where they stopped, keeps their library and watched marks, finds subtitles, and hides the sources they never want, all still there after a restart.

**Architecture:** `media-core` gains one store for titles and watch positions, pure functions that decide what comes next, and subtitle files in the playback engine. `media-app` gains a recorder that follows the engine and saves positions, a subtitle finder, and a sender for watch activity. The engine stays the only owner of playback state, and the interface still only sends commands and draws snapshots.

**Tech Stack:** As in stage 4. New direct dependency: `base64` (MIT or Apache-2.0).

**Spec:** `docs/superpowers/specs/2026-12-24-media-client-design.md`, sections 5–8 and 11, and `docs/superpowers/specs/2026-12-24-ui-ux-breakdown.md`: Home, Library, Title detail, Player overlay, Addon detail, and the source filters under Settings.

**Start condition:** None. The owner's checklist for stage 4 is still open; a layering fault there changes only `window.rs`.

## Global Constraints

- `media-app` and `media-core` have no Tauri, mpv or UI dependency. The UI imports only `@app/client`, React and its own files.
- No addon, subtitle service, tracking service or content is named or suggested in code, tests, mock data or text.
- Stream, subtitle and full addon addresses never cross to the UI, and are never stored readable. Poster addresses can hold a key, so they are sealed with `SecretBox` before they are saved.
- Addon and subtitle data is untrusted. Text is cleaned as in stage 4.
- Everything stays on the PC, except activity sent to an addon whose switch the user turned on. Both switches start off.
- Subtitles never delay or stop playback.
- TypeScript types for data, commands and events are generated from Rust.
- Values, exactly: watched at 90%; position saved every 10 s while playing, and on pause, stop, end, episode change and close; subtitle requests 5 s per addon; subtitle file 10 s and 5 MB; activity request 3 s; at most 100 video IDs per library event.
- Every task leaves the whole workspace building: `npm run typecheck` and clippy for `x86_64-pc-windows-gnu` pass at each commit, so whoever changes a type also adapts the client, the mock and `window.rs`.
- Everything works by keyboard, with visible focus and screen-reader labels, at 960×600, 1280×720, 1920×1080 and 3840×2160.

## Decisions this plan makes

The spec leaves these open. Each is a proposal the owner can change.

| Topic | Decision |
|---|---|
| When a position counts | After 30 s of actual playing in one sitting, so a quick look never overwrites the real position. Reaching 90% counts at once |
| Very short videos | Films and episodes under 3 minutes are never saved: they are usually an addon's "still downloading" clip |
| After 90% | The video is marked watched and starts from the beginning next time |
| Play on a started title | The button says "Resume from 43:12". A second button starts from the beginning |
| Episode opened first | The one in progress, else the first unwatched one after the last watched, else the first |
| Next episode | Starts from the beginning, or resumes if it was already started |
| Continue Watching | Started videos, and the next episode after a watched one. Newest first, up to 50. Removing a title hides it until it is watched again |
| Library | Only titles the user adds. Continue Watching covers everything else |
| Subtitle and audio language | The last choice, including "Off", is used for every title until the settings page exists |
| Subtitle order | A track inside the video wins; an addon's is fetched only when picked or when it is the only one in the remembered language |
| Subtitle size and delay | Size is remembered. Delay returns to zero for each video |
| Own subtitle file | Chosen with the system's file window. The app gets its content, never its path |
| Filters | A dialog opened from the source list, applied at once. The playing source is never stopped by a filter |
| Activity events | As in the current addon protocol: `player` with start, pause and stop; `library` with add, remove, watched and unwatched |
| `getLibrary` | Replaced: the library is part of the snapshot and of `libraryChanged` |
| `Video.watch` | Replaced by `TitleState`, so that marks can change without loading the details again |

## Not in this stage

The torrent switch in the filters: stage 6. Profiles, export, the settings page with language order, subtitle style, autoplay, default quality and "Clear history": stage 7. New episodes of a followed series are noticed when its page is opened, not in the background. Until "Clear history" exists, "Mark as unwatched" deletes a saved position.

## Review Focus

1. The window is closed, or the PC is switched off, mid-film: at most 10 s are lost, and an orderly close loses nothing (Tasks 3 and 10).
2. The new source is a shorter cut than the saved position: it counts as a failed source, never as watched (Task 3).
3. A "subtitle" file is really something else. A test showed that a text file starting with `# mpv EDL` makes mpv contact any server it names, so only recognised subtitle formats reach mpv (Task 5).
4. The addon that supplied a saved title is removed or offline: the title keeps its name and poster in the library, and can be opened and removed (Tasks 4 and 8).
5. An activity addon hangs: closing the app still takes under 2 s, and later events keep their order (Task 7).

## Files

```text
crates/media-core/src/
  database.rs         Version 3: titles, watch_state, profiles.filters_json
  library.rs          New. Saved titles and positions
  watching.rs         New. What to resume, what comes next, what counts as watched
  language.rs         New. One code per language, whatever form it came in
  subtitle_file.rs    New. Decides whether bytes are subtitles, and their file ending
  player.rs, playback/{mod,worker}.rs   Subtitle files, delay, size, resume, live filters
  registry.rs, ranking.rs               Filters saved with the profile
crates/player-mpv/src/lib.rs            Subtitle files, delay, size
crates/media-app/src/
  api.rs              New commands, events and types
  library.rs          New. Library commands and views
  recorder.rs         New. Follows playback: saves positions, reports activity
  subtitles.rs        New. Finds, fetches and offers subtitles
  activity.rs         New. Sends events to addons that may have them
packages/client/src/  client.ts, store.ts, mock/
apps/desktop/ui/src/
  screens/Library.tsx           New
  parts/{ContinueRow,FilterDialog,SubtitleMenu}.tsx   New
  screens/{Home,Detail,Player,Addons}.tsx, parts/SourceList.tsx, app.tsx, router.ts
apps/desktop/src-tauri/src/window.rs    Cache folder, orderly close, small screens
scripts/{test-addon,smoke-app}.mjs, docs/app/checklist.md, README.md
```

---

### Task 1: Save titles and positions

**Files:** Create `crates/media-core/src/library.rs`. Modify `database.rs`, `lib.rs`.

**Interfaces — Produces:**

```rust
pub struct TitleInfo { pub kind: String, pub id: String, pub name: String,
    pub release_info: Option<String>, pub poster: Option<String>, pub poster_shape: PosterShape,
    /// id, title, season, episode and released are kept; the rest is left empty.
    pub videos: Vec<Video> }
pub struct WatchState { pub video_id: String, pub position_ms: u64, pub duration_ms: Option<u64>,
    pub watched: bool, pub updated_at: i64 }                       // milliseconds since 1970
pub struct SavedTitle { pub info: TitleInfo, pub added_at: Option<i64>, pub hidden_at: Option<i64>,
    pub watch: Vec<WatchState> }

impl Library {
    pub fn new(db: Database, secrets: Arc<dyn SecretBox>) -> Library;
    pub fn remember(&self, title: &TitleInfo) -> Result<(), DatabaseError>;
    pub fn set_added(&self, kind: &str, id: &str, added: bool, now: i64) -> Result<(), DatabaseError>;
    pub fn hide(&self, kind: &str, id: &str, now: i64) -> Result<(), DatabaseError>;
    pub fn record(&self, kind: &str, id: &str, state: &WatchState) -> Result<(), DatabaseError>;
    pub fn set_watched(&self, kind: &str, id: &str, videos: &[String], watched: bool, now: i64)
        -> Result<(), DatabaseError>;
    pub fn title(&self, kind: &str, id: &str) -> Result<Option<SavedTitle>, DatabaseError>;
    pub fn titles(&self) -> Result<Vec<SavedTitle>, DatabaseError>;
}
```

- [ ] **Step 1: Write failing tests** in `library.rs` and `database.rs`:

```rust
upgrades_version_2_keeping_data            // addons and start_timings survive; both new tables empty
everything_survives_reopening              // remember, set_added, record; reopen -> title() is equal
positions_of_a_title_are_separate          // two videos, two positions
less_information_never_erases_more         // remember with no poster and no videos keeps the old ones
new_episodes_are_added                     // remember with 3 videos after 2 -> 3
unwatched_forgets_the_position             // set_watched(false) -> that video has no WatchState
watched_clears_the_position                // set_watched(true) -> position_ms 0, watched true
leaving_the_library_keeps_positions        // set_added(false) -> added_at None, watch unchanged
an_untouched_title_is_forgotten            // set_added(false) with no watch states -> title() is None
poster_address_is_not_readable             // poster with SECRET -> the bytes "SECRET" are not in app.db*
unreadable_poster_is_left_out              // SecretBox::open fails -> title() has poster None, name kept
```

- [ ] **Step 2:** Run `cargo test -p media-core -- library database`. Expected: FAIL, `library` does not exist.
- [ ] **Step 3:** Add version 3:

```sql
CREATE TABLE titles (
    kind TEXT NOT NULL, meta_id TEXT NOT NULL, name TEXT NOT NULL, release_info TEXT,
    poster_shape TEXT NOT NULL, sealed_poster BLOB, videos_json TEXT NOT NULL,
    added_at INTEGER, hidden_at INTEGER, PRIMARY KEY (kind, meta_id)) STRICT;
CREATE TABLE watch_state (
    kind TEXT NOT NULL, meta_id TEXT NOT NULL, video_id TEXT NOT NULL,
    position_ms INTEGER NOT NULL, duration_ms INTEGER, watched INTEGER NOT NULL,
    updated_at INTEGER NOT NULL, PRIMARY KEY (kind, meta_id, video_id),
    FOREIGN KEY (kind, meta_id) REFERENCES titles (kind, meta_id) ON DELETE CASCADE) STRICT;
ALTER TABLE profiles ADD COLUMN filters_json TEXT NOT NULL DEFAULT '{}';
```

Then implement `Library`. Each method that writes uses one transaction.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Save titles and watch positions`.

---

### Task 2: Decide what to watch next

**Files:** Create `crates/media-core/src/watching.rs`. Modify `lib.rs`.

**Interfaces — Consumes:** Task 1's types; `first_video`, `next_video`, `video_label` in `playback/choose.rs`. **Produces:**

```rust
pub const WATCHED_SHARE: f64 = 0.9;
pub fn is_finished(position_ms: u64, duration_ms: Option<u64>) -> bool;
/// Where to start this video: 0 unless it is partly watched.
pub fn resume_ms(watch: &[WatchState], video_id: &str) -> u64;
/// The episode a series opens with.
pub fn video_to_open<'a>(videos: &'a [Video], watch: &[WatchState], today: &str) -> Option<&'a Video>;
pub enum Progress { New, InProgress, Watched }
pub fn progress(title: &SavedTitle, today: &str) -> Progress;
pub struct UpNext { pub video_id: String, pub label: Option<String>, pub watch: Option<WatchState>, pub at: i64 }
/// `None` when the title was hidden since, or nothing is left to watch.
pub fn up_next(title: &SavedTitle, today: &str) -> Option<UpNext>;
```

A video is in progress when its `position_ms` is above 0, also if it was watched before. "Latest" means the highest `updated_at`, then the highest season and episode, because marking a season gives every episode the same time.

- [ ] **Step 1: Write failing tests:**

```rust
assert!(is_finished(90, Some(100)) && !is_finished(89, Some(100)) && !is_finished(90, None));
opens_the_episode_in_progress              // e1 watched, e2 at 5 min -> e2
opens_the_one_after_the_last_watched       // e1..e3 watched at the same time -> e4
skips_watched_and_unreleased               // e1 and e3 watched, e3 latest, e4 in 2999 -> e2
opens_the_first_when_all_are_watched       // -> e1
specials_do_not_come_next                  // s1e2 watched last, only s0e1 unwatched -> s1e1
a_film_is_up_next_only_when_started        // at 5 min -> Some; watched -> None; untouched -> None
a_series_continues_after_an_episode        // e1 watched -> e2, watch None, label "S1 E2 · Title"
a_hidden_title_returns_when_watched_again  // hidden_at 10: at 5 -> None, at 11 -> Some
progress_ignores_specials_and_unreleased   // all released s1 watched -> Watched
unknown_episodes_still_resume              // videos empty, one state at 5 min -> that video_id
```

- [ ] **Step 2:** Run `cargo test -p media-core watching`. Expected: FAIL.
- [ ] **Step 3:** Implement. No database access and no clock in this file.
- [ ] **Step 4:** Run it again. Expected: PASS.
- [ ] **Step 5:** Commit `Choose what to resume and what comes next`.

---

### Task 3: Record and resume

**Files:** Create `crates/media-app/src/recorder.rs`. Modify `media-core/src/playback/{mod,worker}.rs`, `media-app/src/{lib,api,player,sessions}.rs`. Tests: `media-core/tests/playback.rs`, `media-app/tests/library.rs` (new).

**Interfaces — Produces:**

```rust
// playback/mod.rs
pub struct OpenTitle { /* as before */ pub resume_at: f64 }        // seconds
// play_next and play_episode start there; play_best and play_stream keep start_seconds.

// api.rs
Command::PlayBest { session_id, quality, from_start: bool }        // from_start defaults to false

// recorder.rs
impl Recorder {
    pub fn new(library: Library) -> Recorder;
    /// Called for every playback snapshot, with what is playing.
    pub fn follow(&self, now: &PlaybackSnapshot, title: Option<&PlayingTitle>);
    /// Saves the last known position at once.
    pub fn flush(&self);
}
```

`Command::Stop` saves before it stops the engine, and answers after the position is on disk. `OpenStreamSession` without `video_id` uses `video_to_open`; the addon's own suggestion comes first only when nothing was watched. Database errors while recording are ignored: losing a position is better than disturbing playback.

- [ ] **Step 1: Write failing tests.** Tests use Tokio's paused time.

```rust
// media-core/tests/playback.rs
next_episode_resumes                       // OpenTitle.resume_at 120 -> load starts at 120
ending_before_the_first_frame_is_a_failure // start at 5000 s, file ends at once -> next source, not Ended

// media-app/tests/library.rs
resumes_after_a_restart                    // play 60 s, stop, rig_in(same folder), playBest -> load at 60 s
from_start_begins_at_zero
playing_a_chosen_source_resumes_too
a_short_look_changes_nothing               // saved 40:00; play 10 s from the start, stop -> still 40:00
saves_every_10_s                           // play 45 s, drop the app without Stop -> position >= 35 s
pausing_saves_at_once
finishing_marks_watched                    // seek to 90% after 5 s -> watched, position 0
a_short_clip_is_not_watched                // 60 s long film ends -> no watch state
changing_source_keeps_one_position         // switch at 5 min, stop -> about 5 min, not 0
the_next_episode_gets_its_own_position     // e1 ends, e2 plays 40 s -> e1 watched, e2 at about 40 s
a_series_opens_at_the_right_episode        // e1 watched -> session.videoId is e2
```

- [ ] **Step 2:** Run `cargo test -p media-core -p media-app`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. Playing time counts only while the phase is `Playing`, `Buffering` or `Switching` and not paused. The recorder saves from a blocking task, one at a time, always with the newest position.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Resume where the last sitting stopped`.

---

### Task 4: Library commands

**Files:** Create `crates/media-app/src/library.rs`. Modify `api.rs`, `lib.rs`, `browse.rs`, `sessions.rs`. Test: `media-app/tests/library.rs`.

**Interfaces — Produces:**

```rust
Command::GetTitleState { meta_kind, meta_id }                      // -> Reply::TitleState { state }
Command::SetInLibrary { meta_kind, meta_id, name, in_library: bool }
Command::SetWatched { meta_kind, meta_id, name, video_ids: Vec<String>, watched: bool }
Command::RemoveFromContinue { meta_kind, meta_id }

AppSnapshot { /* + */ library: Vec<LibraryItem>, continue_watching: Vec<WatchItem> }
AppEvent::LibraryChanged { library: Vec<LibraryItem>, continue_watching: Vec<WatchItem> }
AppEvent::TitleStateChanged { state: TitleState }

pub struct WatchState { position_ms: u64, duration_ms: Option<u64>, watched: bool, updated_at: i64 }
pub struct TitleState { meta_kind, meta_id, in_library: bool, videos: BTreeMap<String, WatchState> }
pub struct WatchItem { meta: MetaPreview, video_id: String, label: Option<String>, watch: Option<WatchState> }
pub struct LibraryItem { meta: MetaPreview, added_at: i64, progress: Progress,   // new | inProgress | watched
    next_video_id: Option<String>, next_label: Option<String>, watch: Option<WatchState> }
```

`name` is used only when no addon has details. Both events are sent after a command that changes something, and when a video stops, ends or is followed by another, but not for the save every 10 s. Whenever details of a saved title are loaded, `Library::remember` gets them, so new episodes and posters arrive.

- [ ] **Step 1: Write failing tests:**

```rust
adding_and_removing                        // libraryChanged both times; the snapshot agrees
a_title_survives_its_addon                 // add, remove the addon, restart -> name and poster still listed
works_without_details                      // addon offline: setInLibrary keeps the given name
marking_a_season                           // 3 ids -> 3 watched, one titleStateChanged
stopping_moves_a_title_to_the_front        // continueWatching[0] is the one just stopped
removing_from_continue_keeps_the_position  // gone from continueWatching; playBest still resumes
new_episodes_appear                        // all watched; getMeta now has one more -> it is up next
saving_does_not_flood                      // 60 s of playing -> no libraryChanged until stop
at_most_50_to_continue
text_is_cleaned                            // name with control characters
```

- [ ] **Step 2:** Run `cargo test -p media-app`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement, then run `cargo test -p media-app` once more to regenerate `api.ts`.
- [ ] **Step 4:** Expected: PASS, and `npm run typecheck` passes.
- [ ] **Step 5:** Commit `Add the library to the app`.

---

### Task 5: Subtitle files in the player

**Files:** Create `media-core/src/{language,subtitle_file}.rs`. Modify `media-core/src/{player,lib}.rs`, `playback/{mod,worker}.rs`, `player-mpv/src/lib.rs`, every `Player` fake. Tests: both `playback.rs` files.

**Interfaces — Produces:**

```rust
// language.rs — ISO 639-2/T, the form stream_text.rs already uses
pub fn code(text: &str) -> Option<String>;
// subtitle_file.rs
pub enum SubtitleFormat { Srt, Vtt, Ass, MicroDvd }                // extension() -> "srt" | "vtt" | "ass" | "sub"
pub fn recognise(bytes: &[u8]) -> Option<SubtitleFormat>;
// player.rs
pub struct SubtitleFile { pub path: PathBuf, pub label: String, pub language: Option<String> }
Track { /* + */ pub file: Option<PathBuf> }                        // set for added files
fn add_subtitle(&self, file: &SubtitleFile) -> Result<(), PlayerError>;    // adds and selects it
fn set_subtitle_delay(&self, seconds: f64) -> Result<(), PlayerError>;
fn set_subtitle_scale(&self, scale: f64) -> Result<(), PlayerError>;
// playback/mod.rs
impl Engine {
    pub fn select_subtitle_file(&self, file: SubtitleFile);
    pub fn set_subtitle_delay(&self, seconds: f64);                // limited to -60..=60
    pub fn set_subtitle_scale(&self, scale: f64);                  // limited to 0.5..=3
    /// Used for every title from now on, until the user picks something else.
    pub fn prefer(&self, audio: Option<TrackPreference>, subtitle: Option<TrackPreference>);
}
pub enum TrackPreference { Off, Language(String) }
PlaybackSnapshot { /* + */ pub subtitle_delay: f64, pub subtitle_scale: f64 }
```

- [ ] **Step 1: Write failing tests:**

```rust
// language.rs
for (text, expected) in [("en", "eng"), ("eng", "eng"), ("ger", "deu"), ("pt-BR", "por"),
    ("English", "eng"), ("fre", "fra"), ("NL", "nld")] { assert_eq!(code(text).as_deref(), Some(expected)); }
assert_eq!(code("Commentary"), None); assert_eq!(code(""), None);
// subtitle_file.rs
recognises_each_format                     // with and without a byte-order mark, CRLF, leading blank lines, Latin-1
refuses_everything_else                    // "# mpv EDL v0\n…", "#EXTM3U\n…", "<html>", gzip, an MKV start, empty;
                                           // also an EDL first line with "-->" later in the file
// media-core/tests/playback.rs
a_file_is_added_again_after_a_switch       // new load -> add_subtitle with the same path
the_next_episode_keeps_only_the_language   // e1 used a "deu" file -> e2 gets no file, selects its own "deu" track
turning_subtitles_off_drops_the_file       // later switch -> no add_subtitle, sid off
preferred_languages_apply_to_a_new_title   // "ger" track chosen for preference "deu"
delay_is_per_video_and_size_stays          // new title -> set_subtitle_delay(0), scale unchanged
delay_survives_a_source_change
// player-mpv/tests/playback.rs, real mpv
adds_and_selects_a_subtitle_file           // Tracks: file set, language set, selected
a_broken_subtitle_file_does_not_stop_the_video
delay_and_size_reach_mpv                   // read back sub-delay 1.5 and sub-scale 1.5
```

- [ ] **Step 2:** Run `cargo test -p media-core -p player-mpv`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. `recognise` looks only at the first line that is not blank: `WEBVTT`, `[Script Info]`, `{number}{number}`, a line holding `-->`, or a number whose next line holds `-->`. In mpv: `sub-add <path> select <label> <language>`, `sub-delay`, `sub-scale`; read `external-filename` from the track list. Languages are compared through `code`. mpv keeps the delay between files, so the engine resets it.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Play subtitle files`.

---

### Task 6: Find subtitles

**Files:** Create `crates/media-app/src/subtitles.rs`. Modify `api.rs`, `lib.rs`, `player.rs`, `sessions.rs`, `addons.rs`, `apps/desktop/src-tauri/src/window.rs` (`cache_dir`: the app's local data folder plus `cache`), and the client, mock and `Player.tsx` (track IDs become text). Test: `media-app/tests/subtitles.rs` (new).

**Interfaces — Consumes:** Task 5; `parse_subtitles`, `RawStream::{subtitles, video_hash, video_size, filename}`. **Produces:**

```rust
Services { /* + */ cache_dir: PathBuf }
Track { id: String, label, language: Option<String>, selected: bool, source: String,   // "file", an addon's name, or "yours"
    state: TrackState }                                            // ready | loading | failed
Command::SelectAudio { track_id: String }
Command::SelectSubtitle { track_id: Option<String> }
Command::AddSubtitleFile { name: String, content: String }         // base64
Command::SetSubtitleDelay { delay_ms: i32 }
Command::SetSubtitleSize { percent: u16 }                          // 50..=300
PlayerSnapshot { /* + */ subtitle_delay_ms: i32, subtitle_size: u16 }
```

Subtitles inside the video are listed first, then the source's own, then each addon's in addon order. Requests go out after the first picture, to every enabled addon that handles `subtitles` for this type and video ID: `/subtitles/{type}/{videoId}/{extra}.json`, with `videoHash`, `videoSize` and `filename` for whatever is known. (The protocol text calls the ID a file hash; addons are in practice given the video ID.) `PlayerSnapshot.revision` is now counted in `media-app`, because subtitles can arrive while the engine is silent, and the client drops snapshots that are not newer.

- [ ] **Step 1: Write failing tests:**

```rust
subtitles_come_after_the_picture           // no request before FirstFrame; path has videoHash, videoSize, filename
unknown_values_are_left_out                // no hash -> no "videoHash="
one_slow_addon_does_not_hide_others        // A at once, B never: A listed; B given up after 5 s
an_offer_is_fetched_only_when_picked       // no request for the file before selectSubtitle
picking_shows_loading_then_selected
a_failed_download_is_shown                 // 404, over 5 MB, 10 s, HTML instead -> state failed, video goes on
hostile_content_never_reaches_the_player   // "# mpv EDL v0" -> failed, no add_subtitle call
remembered_language_is_fetched_by_itself   // chose "ger" last time; the video has none; the addon has "deu"
a_track_in_the_video_wins                  // both have "deu" -> nothing fetched
off_is_remembered                          // restart, new title -> sid off, nothing fetched
own_file_is_added                          // base64 srt -> source "yours", selected; an MKV -> error, nothing changes
new_source_asks_again_when_it_differs      // another filename -> new request; the chosen subtitle stays
at_most_300_offers_and_no_repeats          // the same address twice -> once
files_are_removed                          // after stop, and at the next start, cache_dir/subtitles is empty
no_address_leaks                           // SECRET in a subtitle address: not in events, file names or the database
```

- [ ] **Step 2:** Run `cargo test -p media-app`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. Only `http` and `https` addresses are fetched. Files get a random name under `cache_dir/subtitles`. Languages and size are settings `audio_language`, `subtitle_language` (a code or `off`) and `subtitle_size`. A choice without a known language is not remembered.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Find subtitles with addons`.

---

### Task 7: Filters and shared activity

**Files:** Create `crates/media-app/src/activity.rs`. Modify `media-core/src/{ranking,registry,stream_text}.rs`, `playback/{mod,worker}.rs`, `media-app/src/{api,lib,sessions,recorder,library}.rs`. Tests: `media-core/tests/playback.rs`, `media-app/tests/{filters,activity}.rs` (new).

**Interfaces — Produces:**

```rust
// media-core
impl Registry { pub fn filters(&self) -> Result<Filters, RegistryError>;
                pub fn set_filters(&self, filters: &Filters) -> Result<(), RegistryError>; }
impl Engine { /// Changes what may be chosen from now on. What plays goes on.
              pub fn set_filters(&self, filters: Filters); }
// api.rs — Filters without allow_torrents, in camelCase; hdr is any | only | never
Command::SetFilters { filters: Filters }
AppSnapshot { /* + */ filters: Filters }
AppEvent::FiltersChanged { filters: Filters }
// activity.rs
pub enum PlayerAction { Start, Pause, Stop }
pub enum LibraryAction { Add, Remove, Watched(Vec<String>), Unwatched(Vec<String>) }
impl Activity {
    pub fn player(&self, action: PlayerAction, kind: &str, video_id: &str, position_ms: u64, duration_ms: u64);
    pub fn library(&self, action: LibraryAction, kind: &str, meta_id: &str);
    pub async fn finish(&self, limit: Duration);
}
impl App { /// Saves the position and lets the last events out.
           pub async fn finish(&self, limit: Duration); }
```

Requests are `/player/{type}/{videoId}/action=start&currentTime={ms}&duration={ms}.json` and `/library/{type}/{metaId}/action=libraryAdd.json` (`libraryRemove`; `watched` and `unwatched`, with `&videoId=a,b` for episodes). Only enabled addons whose switch is on and whose manifest handles that resource, type and ID get them. Each addon has its own queue, so one event waits for the one before it.

- [ ] **Step 1: Write failing tests:**

```rust
// filters.rs
filters_survive_a_restart
open_titles_change_at_once                 // block CAM -> streamSessionChanged, hiddenCount 1, "CAM"
what_plays_goes_on                         // its source becomes hidden -> no new load
a_later_quality_change_keeps_the_filters   // set_filters, then set_quality -> hidden sources stay hidden
impossible_limits_are_refused              // min above max -> error, nothing saved
words_are_tidied                           // [" Dubbed ", "", "dubbed"] -> ["Dubbed"]; at most 100, 50 characters each
damaged_filters_count_as_none              // filters_json "{" -> Filters::default()
// activity.rs
nothing_is_sent_by_default
sends_start_pause_stop                     // exact paths, in this order
a_seek_sends_the_state_again               // while paused -> pause with the new currentTime; at most one a second
changing_source_sends_nothing
the_next_episode_stops_the_first           // stop e1, then start e2
marking_120_episodes_sends_two_events      // 100 and 20 ids
watched_by_itself_sends_no_library_event   // the addon derives it from stop
other_types_and_switched_off_addons_get_nothing
a_hanging_addon_does_not_mix_up_the_order  // first request times out after 3 s, the next follows
finish_gives_up_in_time                    // hanging addon, limit 700 ms -> returns by 800 ms
```

- [ ] **Step 2:** Run `cargo test -p media-core -p media-app`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. The engine holds its own copy of the ranking context, so `SetFilters` must change the engine's copy as well as those of the open titles. A seek is a jump of more than 2 s from where playback should be. The replies of `player` and `library` requests are ignored.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Add source filters and activity sharing`.

---

### Task 8: Library, Continue Watching and watched marks in the interface

**Files:** Create `screens/Library.tsx`, `parts/ContinueRow.tsx`, `apps/desktop/ui/tests/library.spec.ts`. Modify `screens/{Home,Detail}.tsx`, `app.tsx`, `router.ts`, `style.css`, `packages/client/src/{client,store}.ts`, `mock/`.

**Interfaces — Produces:** client methods `getTitleState`, `setInLibrary`, `setWatched`, `removeFromContinue`, and `playBest(sessionId, quality, fromStart = false)`. `State` gains `library`, `continueWatching`, `filters` and `titles: Record<string, TitleState>`, keyed `kind/id`. Route `/library`. Mock scenarios: `library`, `library-empty`, `library-no-matches`, `library-addon-gone`, `home-continue`, `home-offline`, `detail-resume`, `detail-watched`.

| Place | What it does |
|---|---|
| Home | A first row, "Continue watching": poster, name, episode, progress bar. The poster opens the title; **Resume** plays at once; **Remove** hides it. Shown even with no addons or no connection |
| Library | Filter: All, Not started, In progress, Watched. Type. Sort: recently watched, name, recently added |
| Detail | "Resume from 43:12" with "Start from the beginning" beside it. "Add to library" / "In library". Watched ticks and progress bars on episodes. "Mark as watched" for the title, an episode and a season |

- [ ] **Step 1: Write failing tests:**

```ts
"the library shows each state"                 // every scenario above: text and action, axe, fits at 4 sizes
"filter, type and sort are kept when going back"
"resume starts playing from Home in one step"  // playBest sent, then #/player
"remove moves the focus to the next title"
"play says where it resumes"                   // "Resume from 43:12"; the second button sends fromStart true
"marking a season updates every episode"       // one setWatched with every released episode of the season
"marks reach a screen reader"                  // episode button name includes "Watched" or "12 minutes left"
"a title whose addon is gone can be removed"
"older news about a title is dropped"          // Vitest: an event before the reply to getTitleState wins
```

- [ ] **Step 2:** Run `npm test` and `npm run test:ui -- library`. Expected: FAIL.
- [ ] **Step 3:** Implement with the existing `Poster`, `Row` and `Choice` parts and arrow-key movement.
- [ ] **Step 4:** Run `npm run typecheck`, `npm test` and `npm run test:ui`. Expected: PASS, including all earlier tests.
- [ ] **Step 5:** Look at screenshots of each new scenario at 960×600 and 1920×1080 and fix what looks wrong. Commit `Show the library and what to continue`.

---

### Task 9: Subtitles, filters and sharing in the interface

**Files:** Create `parts/{SubtitleMenu,FilterDialog}.tsx`. Modify `screens/{Player,Addons}.tsx`, `parts/SourceList.tsx`, `style.css`, the client and the mock. Tests: `player.spec.ts`, `detail.spec.ts`, `addons.spec.ts`.

**Interfaces — Produces:** client methods `addSubtitleFile(file: File)`, `setSubtitleDelay`, `setSubtitleSize`, `setFilters`. Scenarios: `player-subtitles` (many languages, one loading, one failed), `filters-set`, `addons-activity`.

| Place | What it does |
|---|---|
| Subtitle menu | Off, then languages with the chosen and in-video ones first, each with its source. "Open a file". Delay in steps of 0.1 s with the value shown and a reset. Size. Keys `z` and `x` change the delay |
| Filter dialog | Opened by "Filters" in the source list, and by "Edit filters" when everything is hidden. Resolution range, largest size, bitrate range, HDR, languages, codecs, release types, blocked words. "Clear all". Shows how many sources are hidden now |
| Addon detail | "Share what I play" and "Share library changes", only for addons that take them. Turning one on first says what is sent and to which host |

- [ ] **Step 1: Write failing tests:**

```ts
"300 subtitles can be reached by keyboard"        // grouped by language; typing a letter jumps
"a failed subtitle says so and the video goes on"
"opens a subtitle file"                           // setInputFiles -> addSubtitleFile; over 5 MB -> refused before sending
"delay and size keep the menu open"
"filters apply without closing the page"          // setFilters sent; hidden count changes
"wrong limits are explained beside the field"     // min above max -> not sent
"sharing is explained before it is turned on"     // Cancel leaves it off
"sharing is absent for other addons"
"two quick presses of pause count as two"         // left over from stage 4
```

- [ ] **Step 2:** Run `npm run test:ui -- player detail addons`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `npm run typecheck`, `npm test` and `npm run test:ui`. Expected: PASS.
- [ ] **Step 5:** Check screenshots as in Task 8. Commit `Add subtitles, filters and sharing to the interface`.

---

### Task 10: Prove it on Windows

**Files:** Modify `apps/desktop/src-tauri/src/window.rs`, `scripts/{test-addon,smoke-app}.mjs`, `docs/app/checklist.md`, `README.md`, the roadmap.

- [ ] **Step 1:** Extend the test addon: videos of 200 s (shorter ones are not saved), a `subtitles` resource with an English and a German file whose addresses hold the key, and `player` and `library` resources that keep a list of what they were sent.
- [ ] **Step 2:** Add steps to `smoke-app.mjs`, before the shell is changed:

```text
resumes after a restart          play, seek to 100 s, play 35 s, close; start again; Resume -> within 5 s of there
marks an episode watched         play to the end -> watched tick on its page
shows an addon's subtitle        pick German -> the text is in a screenshot; still there after a quality change
remembers the subtitle language  the next episode has German by itself
opens a subtitle file
keeps the filters                block a word, restart -> the source is still hidden
sends activity only when asked   the list is empty; switch on, play, close -> start … stop, in order
closes within 2 s with a hanging activity addon
stores no readable address       now also subtitle addresses, posters and the cache folder
opens fully on a 1024×768 screen left over from stage 4
```

- [ ] **Step 3:** Push and run the "Windows app" workflow. Expected: FAIL at `sends activity only when asked`, because closing does not wait for the `stop` event yet.
- [ ] **Step 4:** In `window.rs`: call `App::finish(700 ms)` after hiding the window and before dropping the app, and keep the window inside the screen with `prevent_overflow`.
- [ ] **Step 5:** Push again. Expected: every step passes. Look at the screenshots.
- [ ] **Step 6:** Add checklist items for resume, library, subtitles, filters and restart; remove these features from "Not in this version yet"; mark stage 5 as built in the roadmap. Commit `Prove the personal features on Windows`.

---

## Final checks

- [ ] `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, `cargo test -p desktop`, and clippy for `x86_64-pc-windows-gnu`. Expected: clean.
- [ ] `npm run typecheck && npm test && npm run build && npm run test:ui`. Expected: PASS.
- [ ] `git diff --exit-code` after the tests. Expected: no change, so the generated types are current.
- [ ] Both GitHub workflows of the last commit are green.
