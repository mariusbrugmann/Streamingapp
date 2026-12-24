# App Interface Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A Windows app in which someone installs their own addon, finds a title by browsing or searching, and plays it, behind a template interface that can be replaced without touching the core.

**Architecture:** A new crate, `media-app`, joins the addon engine and the playback engine behind one function, `App::dispatch(Command)`, and one stream of `AppEvent`s. It knows nothing about Tauri, so it is tested on Linux. `packages/client` wraps that boundary in TypeScript generated from the Rust types and includes a mock for design work. The template UI imports only that package. The Tauri shell adds a window, layering and nothing else.

**Tech Stack:** Rust 1.97, Tokio 1.55, Tauri 2.13, ts-rs 12.0.1 (generated types), tauri-plugin-single-instance 2.5.5, tauri-plugin-opener 2.7.3. Node 22, TypeScript 7.1, React 19.3, Vite 8.4, Vitest 5.1, Playwright 1.63 (matches the installed browser).

**Spec:** `docs/superpowers/specs/2026-12-24-media-client-design.md`, sections 4–9, 11, 14, and `docs/superpowers/specs/2026-12-24-ui-ux-breakdown.md`, which is binding for screens, states, data and command names.

**Start condition:** Tasks 1–8 need nothing from the owner. Task 9 puts the interface over real video, so it uses what the owner's Windows report says. Without the report, build Task 9 as the proof app does. If the report shows a layering fault, controls move to a separate transparent window (design, section 9) and only Task 9 changes.

## Global Constraints

- `media-app` and `media-core` have no Tauri, mpv or UI dependency. The UI imports only `@app/client`, React and its own files.
- The app ships empty. No addon, debrid service or content is named or suggested in code, tests, mock data or text. Mock titles are invented.
- Stream addresses, request headers and full addon addresses never cross to the UI. Addon addresses appear only as `https://host/…/manifest.json`.
- Addon text is untrusted: rendered as text, never HTML, with control and direction-changing characters removed. Image addresses other than `http`/`https` are dropped.
- TypeScript types for data, commands and events are generated from Rust and never written by hand.
- Every session event carries an ID and an increasing `revision`; older revisions are dropped.
- Values, exactly: search waits 300 ms; stream requests 3 s (Primary) and 5 s (Backup); manifest 5 s, 2 MB; other replies 10 MB; position at most 4 times a second; countdown and fallback values as in stage 3.
- Everything works by keyboard, with visible focus and screen-reader labels.
- Windows: 960×600 minimum; checked at 960×600, 1280×720, 1920×1080 and 3840×2160.
- Each new library must have a licence compatible with GPL-3.0-or-later.

## Decisions this plan makes

The spec leaves these open. Each is a proposal the owner can change.

| Topic | Decision |
|---|---|
| UI framework | React with TypeScript and plain CSS. Most ready-made components, including 21st.dev's, are written for React, so a final design can use them |
| Template look | Plain, dark and complete. Effort goes into states and behaviour, because the look will be replaced |
| Catalog and detail requests | 10 s limit, at most 8 at once, reused for 5 minutes or as the addon's cache headers say |
| Episode opened first | The first released episode of season 1 or later. Resume and "next unwatched" need stage 5 |
| Torrent, YouTube and web links | Listed, with "Not available in this version yet". Stages 6 and 7 turn them on |
| Leaving the player | Esc leaves fullscreen first, then stops and returns to the title |
| Volume and mute | Remembered between launches. Speed returns to normal for each title |
| Track choice | A chosen audio or subtitle language is kept when the source, quality or episode changes |
| Second launch | Brings the open window forward instead of starting twice |
| Working name | "Streamingapp" until the owner picks one. The data folder is named after the app identifier, so the name should be settled before anyone relies on the app |

## Not in this stage

Library, Continue Watching, resume, watched marks, subtitle addons and files, and the filter editor: stage 5. Until the settings page exists, each title starts on Auto quality. Torrents: stage 6. Profiles, settings page, `stremio://` links, YouTube and web links: stage 7. Installer and updates: stage 8. Menu entries for these are absent, not disabled.

## Review Focus

1. An older reply arrives after a newer one (typing a search quickly, or opening a second title): the older one never replaces the newer (Tasks 4 and 6).
2. An addon goes offline after being installed: its rows show their own error with retry, and everything else still works, including removing it (Tasks 3 and 4).
3. Sources arrive while someone is about to click one: the item under the pointer or focus does not move (Task 7).
4. Addon text with HTML, very long words, right-to-left text or emoji: shown as text, without breaking the page (Tasks 3 and 7).
5. The window is closed, or another title opened, while a video is starting: no sound continues, and nothing from the first title appears (Tasks 5 and 9).

## Files

```text
crates/media-core/src/          Modify: faults (Task 1), player controls (Task 2)
crates/player-mpv/src/lib.rs    Modify: volume, speed, tracks, buffer
crates/media-app/src/
  lib.rs            App, Services, dispatch
  api.rs            Command, Reply, AppEvent, AppError and every type the UI sees
  addons.rs         Inspect, install, change, remove
  browse.rs         Home, catalogs, search, title details
  sessions.rs       Open titles, sources, playback, next and previous episode
  text.rs           Cleans addon text and image addresses; reads runtimes
crates/media-app/tests/{addons,browse,sessions}.rs
crates/player-mpv/tests/app.rs  Search to first frame with real mpv
package.json                    npm workspace
packages/client/src/
  generated/        Written by `cargo test -p media-app`
  client.ts         Client interface and typed calls
  store.ts          Latest state per ID; drops stale events
  tauri.ts          Real connection
  mock/{index.ts,scenarios.ts}  A fake for each state in the breakdown
apps/desktop/ui/src/
  app.tsx, router.ts, state.ts, style.css
  screens/{Home,Discover,Search,Detail,Addons,Player}.tsx
  parts/            Poster, Row, SourceList, QualityMenu, Dialog, InstallDialog, Scrubber
apps/desktop/ui/tests/          Playwright, against the mock
apps/desktop/src-tauri/src/{main.rs,layering.rs}
scripts/test-addon.mjs          Local addon and video server for tests
scripts/smoke-app.mjs           Drives the real app on Windows
.github/workflows/{ci.yml,windows-app.yml}
```

---

### Task 1: Clear known faults

Faults deferred from the first two reviews. They are fixed now because this stage is the first to show these values to a person.

**Files:** Modify `crates/media-core/src/{stream_text,registry,probe}.rs`, `playback/{mod,worker}.rs`, `crates/addon-cli/src/main.rs` and their tests.

**Interfaces — Produces:** `PlaybackSnapshot` gains `pub paused: bool`.

- [ ] **Step 1: Write failing tests:**

```rust
// stream_text.rs
assert_eq!(facts("1,234.5 MB").size_bytes, Some(1_234_500_000));
assert_eq!(facts("1080p 8.5 Mb/s").size_bytes, None);           // a speed is not a size
assert_eq!(facts("ENG 1080p").languages, ["eng"]);
assert_eq!(facts("540p").resolution, Some(540));                // and 360p; both count as Lower
// registry.rs
simultaneous_edits_keep_both_changes      // two threads: one sets enabled, one sets allow_probe, 50 rounds
// probe.rs
empty_reply_fails                         // 200 with no body -> NotVideo
unlabelled_page_fails                     // body starts "<!DOCTYPE html" or "<html", no content type or text/plain -> NotVideo
// tests/playback.rs
pausing_during_a_switch_is_visible        // phase Switching, paused true
unlisted_source_is_explained              // play_stream("nope") -> Failed, notice "That source is no longer listed."
quality_chosen_after_the_end_is_used      // Ended, set_quality(720), seek_to(60) -> loads the 720p source at 60
reopening_waits_briefly                   // after a loss the same link is loaded again 500 ms later, not at once
// addon-cli/tests/cli.rs
catalog_gives_up_after_10_s
extra_argument_is_not_repeated            // stderr lacks SECRET
prints_no_control_characters              // resources, types and catalog ids containing \x1b
inspect_and_catalog_read_addon_primary    // address omitted -> first entry of ADDON_PRIMARY
```

- [ ] **Step 2:** Run `cargo test -p media-core -p addon-cli`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement. `Registry::update` reads and writes in one `Immediate` transaction. The 500 ms applies only to reopening a lost source, not to fallback.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Fix faults deferred from earlier reviews`.

---

### Task 2: Volume, speed, tracks and buffer

**Files:** Modify `media-core/src/{player.rs,database.rs,playback/mod.rs,playback/worker.rs}`, `player-mpv/src/lib.rs`, `media-core/tests/playback.rs`, `player-mpv/tests/playback.rs`.

**Interfaces — Produces:**

```rust
// player.rs — added to trait Player
fn set_volume(&self, percent: u8) -> Result<(), PlayerError>;      // 0..=100
fn set_muted(&self, muted: bool) -> Result<(), PlayerError>;
fn set_speed(&self, speed: f64) -> Result<(), PlayerError>;        // 0.25..=4.0
fn select_track(&self, kind: TrackKind, id: Option<i64>) -> Result<(), PlayerError>; // None = off

pub enum TrackKind { Audio, Subtitle }
pub struct Track { pub id: i64, pub kind: TrackKind, pub label: String, pub language: Option<String>, pub selected: bool }
// added to PlayerEvent
Volume { percent: u8, muted: bool }, Speed { speed: f64 },
Tracks { load_id: u64, tracks: Vec<Track> },
Buffered { load_id: u64, until_seconds: f64, percent: Option<u8> }, // percent only while buffering

// Engine: set_volume, set_muted, set_speed, select_track with the same arguments
// PlaybackSnapshot gains: volume: u8, muted: bool, speed: f64, tracks: Vec<Track>,
//                         buffered_ms: u64, buffering_percent: Option<u8>
// database.rs
impl Database { pub fn setting(&self, name: &str) -> Result<Option<String>, DatabaseError>;
                pub fn set_setting(&self, name: &str, value: &str) -> Result<(), DatabaseError>;
                pub fn today(&self) -> Result<String, DatabaseError>; }   // local YYYY-MM-DD, from SQLite
```

mpv properties: `volume`, `mute`, `speed`, `track-list`, `demuxer-cache-time`, `cache-buffering-state`, `aid`, `sid`. A label is the track's title, else its language, else `Track n`.

- [ ] **Step 1: Write failing tests:**

```rust
// tests/playback.rs (scripted player)
controls_reach_the_player_and_snapshot
out_of_range_values_are_limited           // volume 150 -> 100, speed 9.0 -> 4.0
speed_resets_for_a_new_title              // but not on fallback, reload or quality switch
chosen_languages_survive_a_source_change  // pick "deu" audio, subtitles off; next load reports tracks -> both applied once
missing_language_keeps_the_files_default
no_choice_means_no_track_command
buffer_updates_share_the_position_limit   // still at most four publishes a second
// player-mpv/tests/playback.rs (clip with two audio tracks and one subtitle track, made with ffmpeg)
lists_tracks_with_languages
selecting_a_track_changes_the_list
volume_and_speed_are_reported
```

- [ ] **Step 2:** Run `cargo test -p media-core -p player-mpv`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement. A user's track choice is remembered as a language (or "off") for the current title and its following episodes.
- [ ] **Step 4:** Run the same command, and `cargo clippy -p video-proof --target x86_64-pc-windows-gnu -- -D warnings`. Expected: PASS.
- [ ] **Step 5:** Commit `Add volume, speed and track choice`.

---

### Task 3: App service and addons

**Files:** Create `crates/media-app/{Cargo.toml,src/{lib,api,addons,text}.rs,tests/addons.rs}`, `.cargo/config.toml` (`TS_RS_LARGE_INT = "number"`, export folder `packages/client/src/generated`). Modify `ci.yml`.

**Interfaces — Produces:**

```rust
pub struct Services {
    pub database: Database,
    pub secrets: Arc<dyn SecretBox>,
    pub player: Arc<dyn Player>,
    pub player_events: mpsc::UnboundedReceiver<PlayerEvent>,
    pub prober: Arc<dyn Prober>,
    pub open_in_browser: Arc<dyn Fn(&Url) + Send + Sync>,
    pub display_height: u16,
}
impl App {
    pub fn new(services: Services, emit: impl Fn(AppEvent) + Send + Sync + 'static) -> Result<App, AppError>;
    pub async fn dispatch(&self, command: Command) -> Result<Reply, AppError>;
}

// api.rs — serde camelCase, tagged by "type", all derive ts_rs::TS
pub struct AppError { pub code: ErrorCode, pub message: String, pub retryable: bool }
pub enum ErrorCode { BadAddress, Unreachable, NotAManifest, BadJson, ManifestHasNoAddress,
    NeedsConfiguration, AlreadyInstalled, NotFound, InvalidValue, NothingToPlay, Storage, Internal }
pub enum Command { GetSnapshot,
    InspectAddon { text }, InstallAddon { text }, UpdateAddon { install_id, patch: AddonChange },
    ReorderAddons { install_ids }, PinMetaAddon { install_id: Option<String> },
    OpenConfiguration { target: ConfigTarget },          // Installed { install_id } | Text { text }
    RefreshAddon { install_id }, RemoveAddon { install_id },
    /* Tasks 4 and 5 add theirs */ }
pub enum Reply { Done, Snapshot { snapshot: AppSnapshot }, Inspection { inspection: Inspection }, Addon { addon: AddonItem }, /* … */ }
pub struct AppSnapshot { pub addons: Vec<AddonItem>, pub player: PlayerSnapshot }
pub struct Inspection { pub name, pub version, pub description, pub logo, pub display_url, pub resources, pub types,
    pub warnings: Vec<Warning>, pub needs_configuration: bool, pub installed_as: Option<String> }
pub enum AppEvent { AddonsChanged { addons }, PlayerChanged { player }, /* … */ }
```

`AddonItem` and `PlayerSnapshot` have the breakdown's section 3 fields, minus `medianReplyMs`, `torrent` and `fullscreen` (the shell owns fullscreen). `AlreadyInstalled` errors carry the existing `install_id` in `Inspection.installed_as` when inspecting.

```rust
// text.rs
pub fn clean(text: &str, max_chars: usize) -> String;   // drops control and bidi override characters, keeps emoji and line breaks
pub fn image(address: &str) -> Option<String>;          // http/https only
pub fn runtime(text: &str) -> Option<Duration>;         // "148 min", "2h 28min", "2:28:00", "148"
```

- [ ] **Step 1: Write failing tests** (addons served by wiremock, a plain test `SecretBox`):

```rust
inspect_then_install                      // nothing saved by inspecting; AddonsChanged after installing
each_bad_input_has_its_own_code           // one case per ErrorCode up to AlreadyInstalled
needs_configuration_opens_its_page        // open_in_browser gets …/configure; nothing installed
pasted_snippet_installs
change_reorder_pin_remove
removing_works_when_the_addon_is_offline
refresh_reports_new_resources             // health Changed until the user has seen it (UpdateAddon clears it)
offline_refresh_keeps_the_addon           // health Unreachable
no_private_text_crosses                   // serialise every Reply, AppEvent and AppError produced: no SECRET
clean_removes_direction_overrides         // "a\u{202e}b\u{1b}c" -> "abc"; "👨‍👩‍👧" unchanged
runtime_forms
generated_types_have_no_bigint
```

- [ ] **Step 2:** Run `cargo test -p media-app`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement. CI's `lint` job also runs `cargo test -p media-app` and `git diff --exit-code packages/client/src/generated`; `test-windows` also tests `media-app`.
- [ ] **Step 4:** Run the same command. Expected: PASS, and `packages/client/src/generated/` exists.
- [ ] **Step 5:** Commit `Add the app service and addon commands`.

---

### Task 4: Browsing

**Files:** Create `media-app/src/browse.rs`, `tests/browse.rs`. Modify `api.rs`, `lib.rs`, `media-core/src/{manifest,model}.rs`.

**Interfaces — Produces:**

```rust
Command::GetHome { request_id: String }                         -> Reply::Home { rows: Vec<CatalogRow> }
Command::GetCatalog { install_id, kind, id, genre: Option<String>, skip: u32 }
                                                                -> Reply::Catalog { items: Vec<MetaPreview>, has_more: bool }
Command::Search { request_id: String, text: String }            -> Reply::Search { groups: Vec<CatalogRow> }
Command::RetryRow { request_id, row_id }                        -> Reply::Done
Command::GetMeta { kind, id }                                   -> Reply::Meta { meta: Meta }
pub struct CatalogRow { pub row_id, pub install_id, pub addon_name, pub catalog_name, pub kind, pub catalog_id,
    pub status: LoadStatus, pub items: Vec<MetaPreview>, pub message: Option<String> }
AppEvent::CatalogRowChanged { request_id, row }, AppEvent::SearchGroupChanged { request_id, group }
// AppSnapshot gains: catalogs: Vec<CatalogInfo>  (install_id, addon_name, name, kind, id, genres, needs_genre, can_skip)
```

The caller chooses `request_id`, so an event can never arrive before the caller knows its ID. A new `GetHome` or `Search` cancels the one before it. Details come from `meta_candidates` in order until one answers. `media-core` reads `behaviorHints.defaultVideoId` into `Meta.default_video_id`. A catalog that requires a genre is offered in Discover, using its first genre.

- [ ] **Step 1: Write failing tests:**

```rust
home_shows_rows_as_they_finish            // reply lists all rows as Loading, in addon order; one event per row
one_broken_row_leaves_the_rest            // Error with message; RetryRow asks only that addon
catalogs_with_other_required_extras_are_left_out
at_most_eight_requests_run_at_once
new_search_cancels_the_old                // old request_id emits nothing afterwards
search_asks_only_searchable_catalogs
search_text_is_encoded                    // "a/b & ü" arrives intact
genre_and_skip_page_through               // has_more false once a page adds nothing new
repeated_titles_appear_once_per_row
meta_falls_back_to_the_next_addon
meta_unknown_everywhere_is_not_found      // retryable when at least one addon failed rather than answered
default_video_id_is_kept
results_are_reused_for_five_minutes       // or for max-age, and not after no-store
```

- [ ] **Step 2:** Run `cargo test -p media-app --test browse`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test -p media-app -p media-core`. Expected: PASS.
- [ ] **Step 5:** Commit `Add home, discovery, search and title details`.

---

### Task 5: Sources and playback commands

**Files:** Create `media-app/src/sessions.rs`, `tests/sessions.rs`, `player-mpv/tests/app.rs`. Modify `api.rs`, `lib.rs`, `media-core/src/{router.rs,playback/choose.rs}`.

**Interfaces — Produces:**

```rust
Command::OpenStreamSession { meta_kind, meta_id, video_id: Option<String> } -> Reply::Session { session: StreamSessionView }
Command::{LoadRemaining, CloseStreamSession} { session_id }, RetryAddon { session_id, install_id }
Command::PlayBest { session_id, quality: Option<Quality> }, PlayStream { session_id, stream_id }
Command::{TryNext, Stop, PlayNext, PlayPrevious, CancelNext}
Command::SetPaused { paused }, Seek { position_ms }, SetQuality { quality }, SetVolume { percent }, SetMuted { muted },
         SetSpeed { speed }, SelectAudio { track_id }, SelectSubtitle { track_id: Option<i64> }
AppEvent::StreamSessionChanged { session: StreamSessionView }     // the breakdown's StreamSession and StreamItem
// PlayerSnapshot gains: title: Option<PlayingTitle> { meta_id, meta_kind, video_id, name, label, artwork }, previous: Option<NextEpisode>, timing: Option<StartTiming>
// media-core
impl StreamRouter { pub fn open_fixed(&self, video_id: &str, addon: RouterAddon, streams: Vec<RawStream>, ctx: RankContext) -> StreamSession; }
pub fn previous_video<'a>(videos: &'a [Video], current_id: &str) -> Option<&'a Video>;
```

An open title keeps its `StreamSession`, runtime and context until closed. Its `Preparer` goes to the engine on Play, and a new one is made if the title is played again. `PlayStream` for the title already playing becomes `Engine::switch_stream`. The app's `TitleOpener` registers the next episode's session like any other, so the source list follows. Volume and mute are saved with `set_setting`. When a video carries its own `streams`, only those are used, through `open_fixed`.

- [ ] **Step 1: Write failing tests** (scripted player from stage 3's tests, wiremock addons):

```rust
opening_a_title_streams_its_sources       // revisions increase; kinds, facts, reasons and probe state filled in
series_opens_first_released_episode       // not a special, not an unreleased one; defaultVideoId wins
embedded_streams_ask_no_addon
unsupported_kinds_say_why                 // torrent, YouTube, external: "Not available in this version yet"
no_stream_addon_differs_from_no_results   // addons empty vs. addons all "unsupported" vs. all "empty"
play_best_then_choose_from_the_list       // second is a switch, position kept
play_again_after_stop
closing_the_page_keeps_playing_title_alive
stop_during_start_leaves_nothing_running
next_episode_uses_the_apps_opener         // PlayingTitle and session follow
previous_episode
volume_is_restored_on_next_launch
unknown_session_is_not_found
no_private_text_crosses                   // as in Task 3, for sessions and player events
// player-mpv/tests/app.rs — real mpv, pasted-JSON addon, local video server from tests/common/site.rs
search_to_first_frame                     // InstallAddon, Search, GetMeta, OpenStreamSession, PlayBest -> Playing
```

- [ ] **Step 2:** Run `cargo test -p media-app --test sessions`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `cargo test -p media-app -p media-core -p player-mpv`. Expected: PASS.
- [ ] **Step 5:** Commit `Play titles through the app service`.

---

### Task 6: Typed client and mock

**Files:** Create root `package.json`, `packages/client/**`. Modify `ci.yml` (a `web` job), `.gitignore`.

**Interfaces — Produces:**

```ts
// client.ts — package name "@app/client"
export interface Transport {
  send(command: Command): Promise<Reply>;                    // rejects with AppError
  listen(onEvent: (event: AppEvent) => void): () => void;
  setFullscreen(on: boolean): Promise<void>;
  onFullscreen(listener: (on: boolean) => void): () => void;
}
export function createClient(transport: Transport): Client;  // one method per command, named as in the breakdown
// store.ts
export type State = { ready: boolean; addons: AddonItem[]; catalogs: CatalogInfo[]; player: PlayerSnapshot;
  rows: Record<string, CatalogRow[]>; sessions: Record<string, StreamSessionView>; fullscreen: boolean };
client.state(): State;  client.subscribe(listener: () => void): () => void;
// tauri.ts, mock/index.ts
export function tauriTransport(): Transport;
export function mockTransport(scenario: ScenarioName): Transport;
export const scenarios: Record<ScenarioName, Scenario>;      // one per row of every state table in scope
```

- [ ] **Step 1: Write failing Vitest tests:**

```ts
"keeps the newest revision whichever arrives first"          // event rev 5, then reply rev 3 -> 5
"an event before its reply is not lost"
"ignores rows of a replaced request"
"forgets all but the four newest sessions, never the playing one"
"turns a rejected command into an AppError"
"every scenario starts and reaches its state"                // loops over scenarios
"the mock plays, pauses, seeks, switches and fails like the engine"
```

- [ ] **Step 2:** Run `npm test -w packages/client`. Expected: FAIL.
- [ ] **Step 3:** Implement. No React here. Artwork in the mock is generated SVG.
- [ ] **Step 4:** Run `npm test -w packages/client && npm run typecheck`. Expected: PASS.
- [ ] **Step 5:** Commit `Add the typed client and mock backend`.

---

### Task 7: Browse and title screens

**Files:** Create `apps/desktop/ui/**` except `screens/{Addons,Player}.tsx`; `tests/{browse,detail,boundary}.spec.ts`.

**Interfaces — Consumes:** `@app/client`. **Produces:** `npm run dev -w apps/desktop/ui` opens the UI on the mock, with a scenario switch (`?scenario=name`, or the menu shown only on the mock). Routes: `#/`, `#/discover/:installId/:kind/:id`, `#/search/:text`, `#/title/:kind/:id/:videoId?`, `#/addons`, `#/player`.

Behaviour the state tables do not settle:
- The source list keeps its order while the pointer or focus is inside it. New items wait behind "Show n new sources", and leaving the list applies them.
- The list can be sorted, filtered by addon and copied as diagnostics, which hold hosts, statuses and timings but no links.
- Play works while sources are still being found.
- Going back restores the previous scroll position and focus.

- [ ] **Step 1: Write failing Playwright tests** at 1280×720 on the mock:

```ts
"every Home, Discover, Search and Detail state shows its message and action"   // loops over scenarios
"search waits 300 ms and shows only the last search"
"a source does not move under the pointer or focus"
"copied diagnostics hold no link"
"addon text is shown as text"                   // <img onerror>, a 400-letter word, Arabic, emoji: no overflow, no script
"a broken poster shows the title"
"browse to Play using only the keyboard"        // focus visible at each step
"back restores scroll and focus"
"no page scrolls sideways"                      // all four sizes
"no accessibility violations"                   // axe-core, every scenario
"the UI imports only @app/client, react and itself"
```

- [ ] **Step 2:** Run `npm run test:ui`. Expected: FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run `npm run test:ui && npm run typecheck && npm run build`. Expected: PASS. Look at a screenshot of each screen at each size and fix what looks broken.
- [ ] **Step 5:** Commit `Add the browse and title screens`.

---

### Task 8: Addons and player screens

**Files:** Create `screens/{Addons,Player}.tsx`, `parts/{InstallDialog,QualityMenu,Scrubber}.tsx`, `tests/{addons,player}.spec.ts`.

Player keys: Space or K pause; ←/→ 10 s; ↑/↓ volume 5; M mute; F or double-click fullscreen; Esc as decided above; N next episode. Keys do nothing while typing or inside a menu. Controls hide after 3 s without input, never while paused, while a menu is open or while focus is on a control, and the pointer hides with them. The page is opaque except in the player from the first frame on, so an idle player never shows through.

- [ ] **Step 1: Write failing Playwright tests:**

```ts
"every Addons, Install and Player state shows its message and action"
"install: paste, check, review, install"        // nothing installed before the last step
"removing asks first and says what is lost"
"cancelling a check ignores its late answer"
"reorder with the keyboard"
"each player key does its job, and none while typing"
"controls hide and return"
"seeking shows the chosen time until the player reports it"   // the handle does not jump back
"disabled qualities say why"
"countdown can be cancelled or skipped"
"Esc leaves fullscreen, then the player"
"the page is opaque until the first frame"
"controls are readable over white, black and moving video"    // contrast of text on its own backing at least 4.5:1
"no accessibility violations"
```

- [ ] **Step 2:** Run `npm run test:ui`. Expected: the new tests FAIL.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Run the Task 7 commands. Expected: PASS. Look at the screenshots again.
- [ ] **Step 5:** Commit `Add the addon and player screens`.

---

### Task 9: Windows app

**Files:** Create `apps/desktop/src-tauri/**`. Move `layering.rs` from the proof app, which then uses it by path. Modify `Cargo.toml`.

**Interfaces — Produces:** one Tauri command, `dispatch(command: Command) -> Result<Reply, AppError>`; `set_fullscreen(on)`; events `app` (an `AppEvent`) and `fullscreen` (a boolean). No other command is allowed in `capabilities/default.json`.

- Content policy: `default-src 'self'; img-src 'self' https: http: data:; style-src 'self'; script-src 'self'; connect-src ipc: http://ipc.localhost`.
- Data in the app-data folder; `DpapiSecretBox` for addon addresses; `HttpProber`; display height from the current monitor.
- Startup, close (within 2 s, forced at 1.5 s) and layering as in the proof app. The window appears only once the page has drawn, so there is no white flash.
- If the database cannot be opened, or is newer than the app, the window says so instead of closing silently.
- `open_in_browser` accepts only `http`/`https`. The web view cannot navigate away from the app or open windows.

- [ ] **Step 1:** Write unit tests that run on Linux: `web_addresses_only` for the browser opener, and `startup_errors_are_sentences`.
- [ ] **Step 2:** Run `cargo test -p desktop`. Expected: FAIL to compile.
- [ ] **Step 3:** Implement. Everything Windows-only sits behind `cfg(windows)`, so the tests build on Linux.
- [ ] **Step 4:** Run the tests and `cargo clippy -p desktop --target x86_64-pc-windows-gnu -- -D warnings`. Expected: PASS.
- [ ] **Step 5:** Commit `Add the Windows app`.

---

### Task 10: Prove it on Windows

**Files:** Create `scripts/{test-addon,smoke-app}.mjs`, `.github/workflows/windows-app.yml`, `docs/app/checklist.md`. Modify `README.md`, the roadmap, `ci.yml`.

`test-addon.mjs` serves a manifest, a searchable catalog, details for one film and one two-episode series, and three sources: one dead, one at 720p, one at 1080p, with a generated clip. `smoke-app.mjs` starts the built app with web-view debugging on, which only the test enables, connects Playwright to it, and works the real interface.

- [ ] **Step 1: Write `smoke-app.mjs`.** It fails unless all of this happens:

```text
installs the test addon by pasting its address
finds the film by search and opens it
presses Play: a picture within 5 s, although the best-ranked source is dead
a screenshot of the window shows both video and controls
switches to 720p and keeps its position within 2 s
goes to fullscreen and back; pauses; seeks
a second launch leaves one window
closes mid-video within 2 s, with no process left
starts again: the addon and the volume are still there
the data folder contains no readable addon address
```

- [ ] **Step 2:** Add the workflow: build the UI, build the app, collect the zip (app, `libmpv-2.dll`, build note, licence, checklist), run the smoke test and print its screenshots in the log. Run it. Expected: PASS.
- [ ] **Step 3:** Write the owner's checklist: install one of their own addons, browse, search, play a film and an episode, change quality, switch tracks, fullscreen on each monitor, and note anything confusing. Include how to report a fault without posting a private link.
- [ ] **Step 4:** Update the README (what works, how to run the UI on the mock, how to replace the design) and the roadmap. Run every check from CI once locally. Expected: PASS.
- [ ] **Step 5:** Commit `Prove the app on Windows`.

---

## Left for later stages

- Measuring the connection speed, so ranking can avoid sources too heavy for it, and saving the reply cache to disk: stage 5.
- Removing the proof app: once the owner has returned its report and the new app passes the same checks.
- A source picked by hand must still answer within 2 s to replace one that is playing. Revisit after the owner has tried real links.
