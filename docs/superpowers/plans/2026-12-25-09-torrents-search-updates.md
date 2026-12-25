# Torrent Tests, List Search and Updates Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Torrents are tested and replaced like direct links, search finds every title in the user's addon lists, and Settings shows updates in full.

**Architecture:** `Preparer` tests both kinds of source and hands an opened torrent on to playback. The present torrent engine gets a proxy and deletes data on stop. A new `TitleIndex` in `media-core` (FTS5 in the app's database) is filled by `media-app` from addon lists. The present updater gets more states and waits for the user before installing.

**Tech Stack:** As in stage 8. No new dependency.

**Spec:** `docs/superpowers/specs/2026-12-25-torrents-search-updates-design.md`; `2026-12-24-media-client-design.md` where it is silent.

## Global Constraints

- `media-app` and `media-core` have no Tauri, mpv or UI dependency. The UI imports only `@app/client`, React and its own files.
- Stream and saved addon addresses, and the proxy's password, never cross to the UI, a log or an error text. Poster addresses are sealed in the database.
- No torrent traffic before the user accepted the current notice. With a proxy set, no torrent traffic goes past it; if it cannot be used, torrents fail.
- No addon, service or content is named or suggested. No tracker list. Search texts are never saved.
- **Nothing is published by a workflow or by Claude.** No plan step reads, prints or commits a secret.
- A database from any earlier version opens with nothing lost. Released entries of `VERSIONS` never change.
- Values, exactly: settle 400 ms; two direct and two torrent tests by themselves; direct limit 2 s, torrent limit 4 s; fast is an expected start within 2,500 ms; fewer than 5 peers is slow; test reuse 2 min; stall limit 15 s; 10 pages per list; 24 h between readings; 30 days; 50,000 titles; from 2 letters.
- TypeScript types are generated from Rust. Every task leaves the whole workspace building, including clippy for `x86_64-pc-windows-gnu`.
- Everything works by keyboard, with visible focus and screen-reader labels, at 960×600, 1280×720, 1920×1080 and 3840×2160.

## Decisions this plan makes

| Topic | Decision |
|---|---|
| Deleting on stop | 5 s after the last use, so that opening the same source once more (stall, lost connection) and changing files do not start over. Closing the app deletes too, for at most 1 s; the next start removes any rest |
| When torrents are tested | Once all addons answered, or 1.5 s after the 400 ms, so that the two are well chosen |
| Pressing Play during a test | The test goes on without its 4 s limit, and playback uses it |
| Proxy while something plays | Changing it stops a torrent that plays, and says why |
| Checking a proxy | Connects to it and signs in. No other computer is contacted |
| A torrent with only UDP trackers, behind a proxy | Fails at once: "Behind the proxy, this torrent has no way to find others." |
| Too many requests to GitHub | The updater library does not tell this apart from "no release". One message covers both |
| Update during a film | **Restart and install** stops the film, saves the place and installs. It was pressed on purpose |

## Review Focus

1. A profile switch or an addon turned off while results show: its titles must go. (Task 7)
2. An addon that ignores `skip` and sends the same page for ever: reading must stop at the first page with nothing new. (Task 7)
3. A stall while the user has paused: it must not count as lost. (Task 2)
4. A saved proxy that cannot be decrypted (new Windows account): torrents must fail, not go direct. (Task 5)
5. Typing `"`, `*`, `-` or `NEAR(` in search: ordinary text, never an FTS error. (Task 6)

## Files

| File | Responsibility |
|---|---|
| `crates/media-core/src/ranking.rs`, `prepare.rs`, `playback/worker.rs`, `player.rs` | One scale, tests, handing on, stall limit |
| `crates/torrent-engine/src/lib.rs`, new `proxy.rs` | Deletion, progress, proxy |
| new `crates/media-core/src/titles.rs` | `TitleIndex` |
| new `crates/media-app/src/lists.rs` | Reads lists in the background |
| `crates/media-app/src/{browse,sessions,torrents,updates,api}.rs` | Merging, status, settings, update states |
| `apps/desktop/src-tauri/src/{torrents,updater}.rs` | Adapters |
| `packages/client/src/mock/*` | A scenario per state |
| UI: `SourceList`, `TorrentNotice`, `TorrentSettings`, new `ProxyDialog`, `Search`, `Detail`, new `UpdateSettings`, `UpdateBar` | Template |

---

### Task 1: One scale for both kinds

**Files:** Modify `ranking.rs`, `prepare.rs`, `media-app/src/{api,sessions}.rs`, `SourceList.tsx`, mock. Test: `ranking.rs`, `tests/prepare.rs`, `tests/sessions.rs`, `detail.spec.ts`.

**Interfaces:**
- Produces: `Probe::{None, Running, Ok{ms}, NoAnswer, Failed}`; `Candidate.peers: Option<u32>`; `pub enum Health {NotTested, Testing, Fast, Slow, NoAnswer, Dead}`; `pub fn health(c: &Candidate) -> Health`; API `SourceStatus` with the same six names in camelCase, replacing `ProbeState`; `StreamItem.status`, `.peers: Option<u32>`, `.first_piece_ms: Option<u32>`.

- [ ] **Step 1: Failing tests**

```rust
#[test] fn health_follows_the_expected_start() {
    // direct, AFTER_PROBE_MS = 500
    assert_eq!(health(&direct(Probe::Ok { ms: 2000 })), Health::Fast);
    assert_eq!(health(&direct(Probe::Ok { ms: 2001 })), Health::Slow);
    assert_eq!(health(&torrent(Probe::Ok { ms: 900 }, Some(5))), Health::Fast);
    assert_eq!(health(&torrent(Probe::Ok { ms: 900 }, Some(4))), Health::Slow);
    assert_eq!(health(&direct(Probe::NoAnswer)), Health::NoAnswer);
    assert_eq!(health(&direct(Probe::Failed)), Health::Dead);
}
#[test] fn no_answer_ranks_between_untested_and_dead() // order: untested, NoAnswer, Failed
#[test] fn a_tested_torrent_beats_a_slower_direct_link() // torrent Ok 600/peers 9 before direct Ok 2400, same quality
#[tokio::test] async fn a_link_that_times_out_has_no_answer() // FailReason::TimedOut → Probe::NoAnswer; HttpStatus(404) → Probe::Failed
```

- [ ] **Step 2:** `cargo test -p media-core` → FAIL, `health` not found.
- [ ] **Step 3: Implement.** In `sort_key`, replace `c.probe == Probe::Failed` by `0` / `1` (NoAnswer) / `2` (Failed). A torrent with a passed test and fewer than 5 peers is not `is_fast()`. `sessions.rs` maps `health()` to `SourceStatus`.
- [ ] **Step 4:** `cargo test -p media-core -p media-app` → PASS. The generated `api.ts` changes.
- [ ] **Step 5: UI.** Label per status: "Not tested", "Testing", "Fast", "Slow", "No answer yet", "Does not work"; torrents add "12 people". Playwright test `every_status_has_words` checks all six in scenario `sourceStatus`. Run `npm run typecheck && npm test`, `npx playwright test detail --trace off --reporter=dot` → PASS.
- [ ] **Step 6:** Commit "Judge direct links and torrents on one scale".

### Task 2: A video that waits too long is lost

**Files:** Modify `playback/worker.rs`, `player.rs`. Test: `tests/playback.rs`.

**Interfaces:** Produces `const STALL_LIMIT: Duration = 15 s`; `FailReason::Stalled` ("No more of the video arrived.").

- [ ] **Step 1: Failing tests** (paused Tokio time, existing `Rig`):

```rust
async fn a_stalled_torrent_is_opened_again_then_replaced()
//  play torrent; Buffering{true}; advance 14.9 s → still Buffering; 15 s → Reconnecting, same stream;
//  first frame, Buffering{true} again, 15 s → next candidate, a direct link, start at the same position
async fn a_stalled_direct_link_goes_on_to_a_torrent()
async fn data_that_trickles_is_not_a_stall()       // Buffered rises, or BufferingPercent rises, every 10 s for 60 s → never lost
async fn a_paused_video_does_not_stall()           // paused for 60 s while buffering → never lost; on resume a full 15 s again
async fn a_picked_source_that_stalls_is_not_replaced() // reopened once, then the next one is offered, not played
```

- [ ] **Step 2:** `cargo test -p media-core --test playback stall` → FAIL.
- [ ] **Step 3: Implement** `Current.stalled_at: Option<Instant>`, set on `Buffering{true}`, moved on progress, cleared on `Buffering{false}`, pause and stage change; part of `deadline()`; ends in `self.lost(FailReason::Stalled)`.
- [ ] **Step 4:** `cargo test -p media-core` → PASS. **Step 5:** Commit "Leave a source that stops sending".

### Task 3: Torrent data goes when playback stops

**Files:** Modify `torrent-engine/src/lib.rs`, `src-tauri/src/torrents.rs`, `media-app/src/lib.rs`, `TorrentSettings.tsx`. Test: `torrent-engine/tests/play.rs`.

**Interfaces:** Produces `Options.keep_unused: Duration` (app: 5 s).

- [ ] **Step 1: Failing tests**

```rust
async fn stopping_deletes_the_data()                  // keep_unused 200 ms; drop Opened; eventually folder has no file
async fn opening_again_in_time_keeps_the_data()       // drop, reopen within keep_unused: uploaded() of the seeder does not grow for bytes already read
async fn two_open_files_keep_the_torrent()            // dropping one deletes nothing
```

`reopening_uses_what_is_there` and the disk-limit tests get `keep_unused: Duration::MAX`.
- [ ] **Step 2:** run → FAIL. **Step 3:** `look_after` also wakes at the earliest `unused_since + keep_unused` and removes those torrents through `delete_oldest`'s way. `App::finish` calls `torrents.clear()` with a 1 s limit before `shut_down`.
- [ ] **Step 4:** `cargo test -p torrent-engine` and `-p media-app` → PASS. The setting is now called "Most disk space while a torrent plays"; "Clear" goes, since nothing stays (command `ClearTorrentData` too).
- [ ] **Step 5:** Commit "Delete torrent data when playback stops".

### Task 4: Test torrents before Play

**Files:** Modify `player.rs`, `prepare.rs`, `playback/{mod,worker}.rs`, `torrent-engine/src/lib.rs`, `media-app/src/{sessions,api,settings}.rs`, `TorrentNotice.tsx`, `SourceList.tsx`. Test: `tests/prepare.rs`, `tests/playback.rs`, `media-app/tests/torrents.rs`, `torrent-engine/tests/play.rs`.

**Interfaces:**
- Consumes: Task 1's `Probe`, `Candidate.peers`.
- Produces: `TorrentSource::progress(&self, info_hash: &str) -> Option<TorrentActivity>` (`None` until the file list is here); `Preparer::new(session, prober, torrents: Option<Arc<dyn TorrentSource>>, enabled)`; `Preparer::set_torrents(&self, on: bool)`; `Preparer::open_torrent(&self, stream_id: &str, request: TorrentRequest) -> impl Future<Output = Result<Arc<dyn OpenTorrent>, FailReason>>`; `Command::TestSource{session_id, stream_id}`; `TorrentSettings.accepted_notice: u8`, `const NOTICE: u8 = 2`.

- [ ] **Step 1: Failing tests**

```rust
// prepare.rs, FakeTorrents, paused time
async fn tests_two_torrents_once_all_addons_answered()  // 5 torrents: exactly the best two opened
async fn waits_1500_ms_for_slow_addons()
async fn torrents_that_are_off_are_never_opened()       // set_torrents(false), also by TestSource
async fn a_silent_swarm_has_no_answer_after_4_s()       // NoAnswer, peers kept, future dropped
async fn a_file_that_is_no_video_is_dead()              // FailReason::NotVideo → Failed
async fn play_takes_over_a_finished_test()              // open() called once in all
async fn play_takes_over_a_running_test()               // play at 3 s, answer at 6 s: opened once, plays
async fn an_unused_test_is_dropped_after_2_min_and_on_leaving()
async fn any_source_can_be_tested_by_hand()             // the fifth torrent, and a direct link, beyond the limits
async fn a_first_test_cannot_be_repeated_while_it_runs()
// media-app/tests/torrents.rs
async fn an_older_yes_is_asked_again()                  // saved {"useTorrents":"on"} without acceptedNotice → Ask, limits kept
async fn accepting_saves_the_notice_version()
async fn an_open_page_starts_testing_once_accepted()
```

- [ ] **Step 2:** run the three files → FAIL.
- [ ] **Step 3: Implement.** A test is `open()` within 4 s; `ms` is the time until it returned. While it runs, peers come from `progress()` once a second. `Test::Opened{at, ms, torrent}` keeps it; taking it over removes it. The worker opens torrents only through `open_torrent`. `address()` stays for direct links. Per-addon `allow_probe` and `test_links` count for torrents too, but not for `TestSource`.
- [ ] **Step 4:** Engine test `progress_starts_with_the_file_list`. Then `cargo test --workspace` → PASS.
- [ ] **Step 5: UI.** Notice text: "To see which torrents work, the app connects to other people as soon as you open a title, even before you press Play. They can see your IP address. While you watch, the video is also uploaded to them. Some networks and countries restrict this. You are responsible for what you play." Setting "Test links" says that it covers torrents. Each source with a player gets **Test**, disabled while testing; its result is announced (`role="status"`). Playwright: `tests_a_source_by_hand`, `the_notice_says_when_others_see_you`.
- [ ] **Step 6:** Commit "Test torrents before Play and use the test".

### Task 5: A proxy for torrents

**Files:** Create `torrent-engine/src/proxy.rs`, `ProxyDialog.tsx`. Modify `torrent-engine/src/lib.rs`, `media-app/src/{torrents,lib,api,privacy}.rs`, `src-tauri/src/torrents.rs`, `TorrentSettings.tsx`. Test: `torrent-engine/tests/proxy.rs`, `media-app/tests/torrents.rs`, `torrents.spec.ts`.

**Interfaces:**
- Produces in `media-core::player`: `pub struct Proxy {host: String, port: u16, login: Option<(String, String)>}` with a `Debug` that prints only "Proxy"; `pub enum TorrentRoute {Direct, Proxy(Proxy), Blocked}`.
- `TorrentControl::set_route(&self, route: TorrentRoute)`; `async fn check_proxy(&self, proxy: &Proxy) -> Result<(), FailReason>` (10 s); `fn is_running(&self) -> bool`.
- API: `Command::SetTorrentProxy{host, port, user: Option<String>, password: Option<String>}` (`password: None` keeps the saved one), `RemoveTorrentProxy`, `TestTorrentProxy`; `AppSnapshot.torrents: TorrentState{engine: off|starting|running, proxy: off|checking|works|fails, proxy_host, proxy_port, proxy_user, has_password}`; `AppEvent::TorrentStateChanged{state}`; `FailReason::{ProxyFailed, NoWayBehindProxy}`.

- [ ] **Step 1: Failing tests.** `tests/common` gets a small SOCKS5 server that records targets and can require a login.

```rust
async fn everything_goes_through_the_proxy()   // plays; seeder saw only the proxy's connection; an HTTP tracker given by name reached the proxy as a name, not an address
async fn udp_trackers_and_the_public_network_are_not_used() // a UDP socket posing as tracker receives nothing for 3 s; options have dht None
async fn a_dead_proxy_never_goes_direct()      // proxy stopped mid-play: reading ends; seeder sees no new connection
async fn a_wrong_password_fails()
async fn only_udp_trackers_fail_at_once()      // NoWayBehindProxy
async fn blocked_opens_nothing()
// media-app
async fn the_password_is_sealed_and_never_shown() // not in the database file, snapshot, events, log or exports
async fn a_proxy_that_cannot_be_read_blocks_torrents()
async fn changing_the_proxy_stops_a_torrent_but_not_a_direct_link()
async fn deleting_all_data_removes_the_proxy()
```

- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3: Implement.** `SessionOptions.connect.proxy_url = socks5h://…` with percent-encoded login; `dht: None`; `udp://` trackers removed from the magnet and in `Torrent::new`. `set_route` ends the session and all torrents. Saved sealed under setting `torrent_proxy`. The route is set before anything can open a torrent.
- [ ] **Step 4:** `cargo test --workspace` → PASS; read `vendor/librqbit` for every `UdpSocket`, `TcpStream::connect` and `reqwest` use, and list in the commit message why each is covered.
- [ ] **Step 5: UI** in Settings, Torrents: state of engine and proxy, **Set up a proxy**, **Test**, **Remove**. Playwright: `sets_up_and_tests_a_proxy`, `a_failing_proxy_says_that_torrents_wait`.
- [ ] **Step 6:** Commit "Add a proxy for torrents only".

### Task 6: The index of titles

**Files:** Create `crates/media-core/src/titles.rs`. Modify `database.rs`, `lib.rs`. Test: in `titles.rs`, `database.rs`.

**Interfaces:** Produces

```rust
pub struct ListKey { pub install_id: String, pub kind: String, pub catalog_id: String }
pub struct TitleIndex; // new(database: Database, secrets: Arc<dyn SecretBox>)
fn save(&self, list: &ListKey, items: &[MetaPreview], now: i64) -> Result<usize, DatabaseError>; // how many were new to this list
fn search(&self, text: &str, addons: &[String], limit: usize) -> Result<Vec<MetaPreview>, DatabaseError>;
fn find(&self, kind: &str, id: &str, addons: &[String]) -> Result<Option<MetaPreview>, DatabaseError>;
fn last_read(&self, list: &ListKey) -> Result<Option<i64>, DatabaseError>;
fn finish_reading(&self, list: &ListKey, now: i64) -> Result<(), DatabaseError>;
fn tidy(&self, now: i64) -> Result<(), DatabaseError>; // 30 days, 50,000
fn is_empty(&self, addons: &[String]) -> Result<bool, DatabaseError>;
```

- [ ] **Step 1: Failing tests**

```rust
fn finds_by_the_start_of_every_word()   // "sec gar" → "The Secret Garden"; "ecret" → nothing
fn ignores_accents_and_capitals()       // "amelie" → "Amélie"
fn a_year_narrows()                     // "dune 1984" → only the one with releaseInfo "1984"; "1984" alone → the film "1984" first
fn the_exact_name_comes_first()         // "it" → "It" before "It Follows" before "Italian Job"
fn signs_are_ordinary_text()            // `"`, `*`, `-`, `NEAR(`, `a OR b`, "" → Ok, never an error
fn one_title_in_two_lists_appears_once()
fn only_given_addons_count()
fn removing_an_addon_removes_its_titles()   // via registry.remove
fn posters_are_sealed()                 // the address is not in the database file, and comes back whole
fn old_and_surplus_titles_go()          // 30 days + 1 s; 50,001 → the longest unseen goes
fn a_version_4_database_keeps_everything()
fn fifty_thousand_titles_answer_within_50_ms() // release build only: #[cfg_attr(debug_assertions, ignore)]
```

- [ ] **Step 2:** `cargo test -p media-core titles` → FAIL.
- [ ] **Step 3: Implement** version 5: `list_titles(rowid, install_id → addons ON DELETE CASCADE, kind, catalog_id, meta_id, name, release_info, poster_shape, sealed_poster, details_json, seen_at, UNIQUE(install_id, kind, catalog_id, meta_id))`, `list_reads(install_id, kind, catalog_id, read_at)`, and an external-content FTS5 table on `name` with `tokenize='unicode61 remove_diacritics 2'`, kept equal by triggers. Every word goes in as `"word"*` with `"` doubled.
- [ ] **Step 4:** run → PASS. **Step 5:** Commit "Index the titles in addon lists".

### Task 7: Fill the index and search it

**Files:** Create `media-app/src/lists.rs`. Modify `browse.rs`, `lib.rs`, `api.rs`, `privacy.rs`, `packages/client/src/{client,store}.ts`. Test: `media-app/tests/lists.rs` (new), `tests/browse.rs`, `client.test.ts`.

**Interfaces:**
- Consumes: Task 6.
- Produces: `Command::SearchLists{text}` → `Reply::SearchLists{result: ListResults}`; `ListResults{state: empty|reading|ready, items: Vec<MetaPreview>}` (at most 60); `AppEvent::ListsChanged` (at most once a second while reading); `Reply::Search` and `SearchGroupChanged` without titles that `SearchLists` finds for the same text; `Meta.from_list: bool`.

- [ ] **Step 1: Failing tests**

```rust
async fn reads_ten_pages_and_no_more()          // skip = number received so far; at most 10 requests
async fn stops_when_a_page_has_nothing_new()    // an addon that ignores skip gets 2 requests
async fn a_list_without_skip_is_read_once()
async fn one_page_at_a_time_and_never_while_a_video_starts_or_plays()
async fn reads_again_after_a_day()              // also after a restart: last_read counts
async fn a_failing_list_waits_for_the_next_start_and_leaves_the_rest()
async fn home_and_discover_fill_it_at_once()
async fn a_film_on_page_three_is_found_without_a_search_addon()
async fn finds_after_a_restart_without_network()
async fn a_new_addon_is_read_right_away()
async fn titles_of_other_profiles_and_disabled_addons_are_left_out()
async fn search_groups_leave_out_what_the_lists_have()  // same kind and ID; the group stays, "ready" and empty if nothing is left
async fn addon_search_results_are_not_saved()
async fn a_film_without_details_opens_from_its_list()   // from_list true, a stream session opens with its ID
async fn a_series_without_details_does_not()            // NotFound "None of your addons knows the episodes of this series."
async fn nothing_to_search_is_said()                    // state empty
```

- [ ] **Step 2:** run → FAIL.
- [ ] **Step 3: Implement** `lists.rs`: one task, 1 s between pages, first page 5 s after start; reads through `Fetcher` without its 5-minute store; waits on the sessions' "idle" signal. Only catalogs with `needs_nothing()`; Discover pages come in through `Browser::catalog`. `delete_all_data` empties it.
- [ ] **Step 4:** `cargo test -p media-app`, `npm test` → PASS. **Step 5:** Commit "Search the lists of the user's addons".

### Task 8: The search page

**Files:** Modify `Search.tsx`, `Detail.tsx`, the search field in the top bar, mock `data.ts`, `scenarios.ts`. Test: `browse.spec.ts`, `detail.spec.ts`.

**Interfaces:** Consumes Task 7's commands and events.

- [ ] **Step 1: Failing tests:** `finds_titles_while_typing` (from the second letter, no Enter); `asks_addons_when_typing_pauses` (once, 400 ms after the last key); `an_old_answer_never_replaces_a_new_one`; `titles_appear_once`; `focus_stays_when_more_arrives`; `says_that_lists_are_being_read`; `offers_an_addon_when_there_is_nothing_to_search`; `a_film_from_a_list_opens`; `works_by_keyboard_at_every_size`.
- [ ] **Step 2:** `npx playwright test browse detail --trace off --reporter=dot` → FAIL.
- [ ] **Step 3: Implement.** Row "In your lists" first, then addon groups. Texts: "Your lists are being read for the first time. More titles will appear."; "Nothing to search yet" with "Install an addon that has lists or can search."; "Only its list knows this title, so there are no details."
- [ ] **Step 4:** run, with `npm run typecheck` → PASS. **Step 5:** Commit "Show titles from the lists while typing".

### Task 9: Updates in full

**Files:** Modify `media-app/src/{updates,api,links,lib}.rs`, `src-tauri/src/{updater,main}.rs`, `torrent-engine/src/lib.rs` (`pub const VERSION: &str = "9.1.0"`, tested against `Cargo.toml`), `UpdateBar.tsx`, `Settings.tsx`; create `UpdateSettings.tsx`. Test: `media-app/tests/updates.rs`, `updates.spec.ts`.

**Interfaces:** Produces

```rust
pub struct UpdateView { current_version, latest_version: Option<String>, status: UpdateStatus,
    download_percent: Option<u8>, last_checked: Option<i64>, notes: Option<String>, message: Option<String>, hidden: bool }
pub enum UpdateStatus { Idle, Checking, UpToDate, Available, Downloading, Ready, Installing, Error, Unsupported }
```

`About.torrent_engine_version`; `Command::{CheckForUpdate, DownloadUpdate, InstallUpdate, DismissUpdate}`; `LinkTarget::ReleasePage` → `{CARGO_PKG_REPOSITORY}/releases/tag/v{latest}`; `UpdateError::NoRelease`; `Updates::is_supported() -> bool`. The window closes on `Installing` instead of `Ready`.

- [ ] **Step 1: Failing tests** (replacing those for the old states)

```rust
async fn says_up_to_date_and_when()                 // last_checked saved, and there after a restart
async fn each_failure_has_its_words()               // offline, NoRelease, Refused, Disk → status Error, message, asking again works
async fn a_silent_check_that_fails_shows_no_bar()   // status Error in Settings, hidden = true
async fn a_finished_download_waits_for_the_user()   // Ready; update_ready() false for as long as nobody presses
async fn installing_saves_the_place_and_closes()    // during a film: position saved, then Installing
async fn later_hides_the_bar_but_not_the_section()
async fn missing_notes_do_not_stop_it()
async fn without_a_key_it_is_unsupported_and_never_asks()
async fn the_release_page_opens_only_for_a_plain_version()   // "1.2.0/../../x" is refused
```

- [ ] **Step 2:** `cargo test -p media-app --test updates` → FAIL. **Step 3: Implement.** `Error::ReleaseNotFound` → `NoRelease`: "No release was found. Either there is none yet, or GitHub is busy. Try again later."
- [ ] **Step 4:** run → PASS.
- [ ] **Step 5: UI.** Section **Updates** with versions, last check, status, progress bar (`role="progressbar"`), notes, **What's new on GitHub**, the switch, and one main button: **Check for updates** → **Download** → **Restart and install**. Playwright: one test per status, `the_bar_never_covers_a_film`. Adjust `scripts/smoke-installer.mjs` to press both buttons.
- [ ] **Step 6:** `npx playwright test updates settings` → PASS. Commit "Show updates in full and wait before installing".

### Task 10: Proof on Windows, and documents

**Files:** Modify `scripts/{smoke-app,test-addon,measure}.mjs`, `.github/workflows/windows-app.yml`, `README.md`, `docs/privacy.md`, `docs/app/checklist.md`, `docs/superpowers/specs/2026-12-24-ui-ux-breakdown.md`, roadmap. Create `.github/workflows/real-torrent.yml`, `scripts/real-torrent.mjs`.

- [ ] **Step 1: New steps in `smoke-app.mjs`:** "finds a film on page three of a list", "finds it after a restart without network"; "no torrent traffic before the notice is accepted" (the seeder counts no connection while titles are opened); "marks a tested torrent and starts from the test"; "goes from a dead link to a torrent"; "goes from a torrent whose seeder stopped to a link, at the same place" (within 40 s, ±10 s); "plays a torrent through the proxy only"; "leaves no torrent data after stopping"; "every state of Updates that needs no release".
- [ ] **Step 2:** `measure.mjs` runs while lists are being read and torrent tests are on. The start targets stay as they are.
- [ ] **Step 3:** `real-torrent.yml`, only `workflow_dispatch` with a magnet as input, no default, `permissions: contents: read`. It plays and seeks an openly licensed film that the person starting it chose, and reports peers and first-piece time. `actionlint` → no output.
- [ ] **Step 4: Documents.** UI breakdown: Search, Title detail (six states, **Test**), Settings (Torrents with proxy, Updates), fields, commands, events of Tasks 1–9. `privacy.md`: titles of lists are stored, posters encrypted; list reading once a day; torrents are contacted on opening a title; proxy. Checklist items 34–40: search in own lists, a real torrent tested before Play, fallback both ways, proxy, empty folder after stopping, update section. README and roadmap row 9.
- [ ] **Step 5:** All local checks: `cargo fmt --check`, clippy for both targets, `cargo test --workspace`, `npm run typecheck`, `npm test`, `npm run build`, `npm run test:ui`, `node --test scripts/tests/*.mjs` → all pass.
- [ ] **Step 6:** Push, start Windows app and CI on the branch, read every step's result. Expected: green, start targets met. Commit "Prove torrents, search and updates on Windows".

## Not in this plan

Search without addons, separate updates for mpv or the engine, other proxy kinds than SOCKS5, a new look.

## Needs the owner

| What | When | Without it |
|---|---|---|
| Update key and a first release | Before updates can be tried for real | Proven only with test releases |
| Checklist items 34–40 on their own PC | After Task 10 | Real addons and torrents stay untried |
