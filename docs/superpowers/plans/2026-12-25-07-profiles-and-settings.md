# Profiles and Settings Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Everything the app decides by itself can be seen and changed on one page, addon setups can be kept side by side and moved to another PC, and YouTube and web links open.

**Architecture:** `media-core` learns to hold several profiles, to write and read a profile file, and to change playback settings while running. `media-app` applies settings and profile switches to what is open and keeps a small journal in memory for the exported log. The shell adds only what needs Windows: the `stremio://` registration and permission for YouTube's own player inside the page.

**Tech Stack:** As in stage 6. New dependency, Windows only: `windows-registry` (MIT or Apache-2.0).

**Spec:** `docs/superpowers/specs/2026-12-24-media-client-design.md`, sections 5, 7, 8 and 11, and `docs/superpowers/specs/2026-12-24-ui-ux-breakdown.md`: Profiles, Settings, Dialogs, YouTube source.

**Start condition:** None. Builds on the stage 6 branch, merged or not. The owner's checklists stay open.

## Global Constraints

- `media-app` and `media-core` have no Tauri, mpv or UI dependency. The UI imports only `@app/client`, React and its own files.
- No addon, service or content is named or suggested in code, tests, mock data or text. The only video named is an openly licensed one, in the Windows smoke test.
- Stream and saved addon addresses never cross to the UI. A link that arrives from the browser may, like one the user pastes.
- Addon data, profile files and links from the browser are untrusted. Text is cleaned as in stage 4.
- The log and the settings page show hosts at most, never links, titles, video IDs, search text or file paths.
- Nothing is collected or sent. Files are written only when the user asks.
- A database from any earlier stage opens with nothing lost. Released database versions never change.
- Values, exactly: profile names 1 to 50 characters after trimming; at most 50 profiles; profile file 10 MB and 500 addons; at most 10 languages per list; journal 1000 lines; 20 recent starts.
- TypeScript types are generated from Rust. Every task leaves the whole workspace building: `npm run typecheck` and clippy for `x86_64-pc-windows-gnu` pass at each commit, so whoever changes a type also adapts the client, the mock and the shell.
- Everything works by keyboard, with visible focus and screen-reader labels, at 960×600, 1280×720, 1920×1080 and 3840×2160.

## Decisions this plan makes

The spec leaves these open. Each is a proposal the owner can change.

| Topic | Decision |
|---|---|
| Creating, duplicating and importing a profile | Always makes a new one and switches to it. Nothing existing is overwritten |
| Removing an addon | From this profile only. Its link is deleted once no profile uses it |
| Switching while something plays | The video goes on. Its next episode already uses the new profile's addons and filters |
| Exported file | `<name>.profile.json` in the Downloads folder, never replacing a file. The app says what it is called |
| Export without links | Holds each addon's name, public ID and choices, and the filters. No link, no host |
| Export with links | Also holds each addon's link and its description, so importing works offline. The dialog warns: "Anyone with this file can use your addons, and any account in their links." |
| Activity sharing in the file | Left out. Importing never turns on telling an addon what is watched |
| Addons that must be added again | Listed on the Addons page until added or dismissed, also after a restart. Adding one restores its choices |
| Torrent settings | One for the whole app, not per profile. They concern the connection and the disk |
| Track choices in the player | Last for the title and its later episodes. The settings decide for everything else. What stage 5 remembered becomes the first setting |
| Several subtitle languages | The first wins, wherever it comes from: an addon's Danish replaces the video's own English when Danish is first |
| Default quality | Used by **Play** and for testing links. A choice in the player still applies to that title only |
| Link testing off | For titles opened from then on. Switching source then starts the new one untested |
| Subtitle style | White or yellow, with or without a dark box, for plain text subtitles. Styled ones keep their own look. Size stays where it is, and also appears here |
| YouTube | YouTube's own player, on its own page. Started by a click only. **Play** offers it when a title has nothing else. Position and "watched" are not saved, as that needs YouTube's script inside the app |
| Web links | A dialog names the site first. The browser opens after a click |
| `stremio://` links | Off by default. When on, a click in the browser opens the install dialog with the link filled in. Turning it off gives the links back to whichever app had them |
| Clear history | Stops playback, then forgets positions and watched marks. The library stays |
| Delete all data | Stops playback and empties everything in place, without a restart. Exported files stay |
| The log | Kept in memory only, and written to Downloads when asked |

## Not in this stage

- Updates and the third-party notices page: stage 8. **About** shows the version, the licence and a link to the source.
- Addon lists that an addon supplies (`addon_catalog`): the design has them, but no stage did. Moved to stage 8 so they are not lost.
- Reply times per addon over the long run. The source list already shows them for each title.

## Review Focus

1. Someone updates from stage 6: their answer about torrents, limits, volume and languages survive, although the saved settings lack every new field (Task 4).
2. A profile file is damaged, huge, from a newer version, or made to do harm (public `http` links, a name full of control characters, 10,000 addons): a clear reason, and nothing half-imported (Task 6).
3. Profiles share an addon: removing it or deleting a profile leaves the other profile whole (Task 5).
4. Switching profile mid-film: the film goes on, and an addon that was told about its start is also told about its stop (Task 7).
5. The YouTube page sits inside the app's window: it can neither call the app's commands nor take the window elsewhere (Task 1).

## Files

```text
crates/media-core/src/
  database.rs         Version 4: profiles.missing_json. Reset. Overwrites what it deletes
  registry.rs         Several profiles, addons shared between them
  profile_file.rs     New. The exported file: writing, checking, reading
  player.rs, playback/{mod,worker}.rs   Language lists, autoplay, decoding, subtitle style
  library.rs, history.rs                Clear history, times of starts
crates/player-mpv/src/lib.rs            Decoding and subtitle style
crates/media-app/src/
  settings.rs         New fields, upgrade, checks
  profiles.rs         New. Profile commands and events
  links.rs            New. Opening web links, links from the browser
  journal.rs          New. The log
  downloads.rs        New. Saves a file without replacing one
  api.rs, lib.rs, sessions.rs, addons.rs, subtitles.rs, activity.rs
apps/desktop/src-tauri/src/
  stremio_links.rs    New. Registration with Windows, over a small trait
  startup.rs, window.rs, ../tauri.conf.json
packages/client/src/  client.ts, store.ts, mock/
apps/desktop/ui/src/
  screens/{Settings,Profiles,YouTube}.tsx                    New
  parts/{FilterFields,LanguageList,LinkDialog,Confirm}.tsx   New
  parts/{FilterDialog,TorrentSettings,SourceList,InstallDialog}.tsx
  screens/{Detail,Addons}.tsx, app.tsx, router.ts
apps/desktop/ui/tests/{settings,profiles,links}.spec.ts      New
scripts/{test-addon,smoke-app}.mjs, docs/app/checklist.md, README.md, roadmap
```

---

### Task 1: YouTube and web links

First, because YouTube refuses players that do not identify themselves (its "error 153"), and only a Windows run shows whether it accepts this window.

**Files:** Create `crates/media-app/src/links.rs`, `ui/src/screens/YouTube.tsx`, `ui/src/parts/LinkDialog.tsx`, `ui/tests/links.spec.ts`. Modify `model.rs`, `sessions.rs`, `api.rs`, `startup.rs`, `window.rs`, `tauri.conf.json`, `Detail.tsx`, `SourceList.tsx`, `router.ts`, mock, `test-addon.mjs`, `smoke-app.mjs`. Test `crates/media-app/tests/sessions.rs`.

**Interfaces — Produces:**
- `StreamItem.youtube_id: Option<String>`, `StreamItem.destination: Option<String>` (the host of a web link). Both kinds lose `unsupported_reason`.
- `Command::OpenLink { target: LinkTarget }`, with `LinkTarget::{Stream { session_id, stream_id }, Web { url }, Youtube { id }}`.
- `youtube_id(text: &str) -> Option<String>` in `model.rs`: exactly 11 of `A-Z a-z 0-9 _ -`.
- `is_youtube(url: &Url) -> bool` in `startup.rs`: `https`, host `youtube.com`, `www.youtube.com` or `youtu.be`.
- Route `/youtube/<id>/<name>`.

- [ ] **Step 1: Write failing tests**

`sessions.rs`:
- `a_web_link_shows_its_site_and_opens_in_the_browser`: a source `{"externalUrl": "https://shop.example/x?key=SECRET"}` has `destination == Some("shop.example")`; the serialised session lacks `SECRET`; `OpenLink` with its ID calls `open_in_browser` once with the full address.
- `only_web_addresses_are_opened`: `Web` with `file:///C:/x`, `ms-settings:`, `javascript:1` gives `InvalidValue`, and the browser is not called.
- `play_never_picks_youtube`: with one YouTube source and one dead direct link, `PlayBest` ends `Failed`. `youtube_id == Some("aaaaaaaaaaa")`.
- `a_bad_youtube_id_is_unsupported`: `../../x`, `aaaaaaaaaaa?x=1` and 12 letters list as `Unsupported`.

`startup.rs`: `is_youtube` is true for the three hosts, false for `https://youtube.com.evil.example/` and `http://youtube.com/`. `is_own_page` stays false for every YouTube address.

`links.spec.ts`, with new mock scenarios `sources-links` and `youtube-only`:
- Choosing a web link opens a dialog holding "shop.example"; Escape sends nothing; **Open in browser** sends `openLink`.
- Choosing a YouTube source sends `stop` and shows an `iframe` titled with the film's name, whose address is `https://www.youtube-nocookie.com/embed/<id>?autoplay=1&fs=0&rel=0`. **Back** returns to the film with focus on that source. Tab reaches **Back**, **Fullscreen** and **Open in browser**.
- In `youtube-only` the main button says **Play on YouTube**.
- The film page lists trailers and links from its details.

The route is intercepted in these tests, so no request leaves.

- [ ] **Step 2: Run them** — `cargo test -p media-app --test sessions && cargo test -p desktop && npx playwright test links --trace off`. Expected: FAIL to compile, then missing screens.

- [ ] **Step 3: Implement.** The frame has `referrerPolicy="strict-origin-when-cross-origin"`, `allow="autoplay; encrypted-media"` and `sandbox="allow-scripts allow-same-origin allow-popups allow-presentation"`. The content policy gains only `frame-src https://www.youtube-nocookie.com`. `on_new_window` still refuses, but passes `is_youtube` addresses to the browser. The page's own fullscreen button uses `setFullscreen`, as the video fills only the page.

- [ ] **Step 4: Add a Windows step** `plays YouTube's own player, which cannot reach the app`. The test addon offers the openly licensed `aqz-KE-bpKQ`. Pass when the frame shows YouTube's player and no text matching `153`; a "sign in to confirm" page counts as reached and is printed. Inside the frame, `window.__TAURI_INTERNALS__?.invoke("dispatch", { command: { type: "getSnapshot" } })` must be missing or reject. Setting `top.location` there must leave the app's page open.

If YouTube shows error 153, set `"useHttpsScheme": true` in the window's settings, adapt the smoke test's address, and run again, checking that `http` posters still load. If it still refuses, the page shows only **Open in browser**, and the plan's YouTube decision is changed to say so.

- [ ] **Step 5: Run everything, commit, push, wait for both GitHub runs** — Expected: PASS. `git commit -m "Open YouTube videos and web links"`

---

### Task 2: Playback settings in the engine

**Files:** Modify `player.rs`, `playback/{mod,worker}.rs`, `player-mpv/src/lib.rs`, fakes. Test `crates/media-core/tests/playback.rs`, `crates/player-mpv/tests/*`.

**Interfaces — Produces:**
```rust
pub enum TrackPreference { Off, Languages(Vec<String>) }      // first is best
pub struct SubtitleStyle { pub yellow: bool, pub boxed: bool }
trait Player { fn set_hardware_decoding(&self, on: bool); fn set_subtitle_style(&self, style: SubtitleStyle); } // both -> Result<(), PlayerError>
impl Engine { pub fn set_autoplay(&self, on: bool); pub fn set_hardware_decoding(&self, on: bool);
              pub fn set_subtitle_style(&self, style: SubtitleStyle); }
// Engine::set_series loses its `autoplay` argument.
```

- [ ] **Step 1: Write failing tests**
  - `the_first_language_on_the_list_wins`: tracks `eng`, `dan`; preferred `["dan","eng"]` picks `dan`; `["fra","eng"]` picks `eng`; `["fra"]` leaves the file's own.
  - `a_choice_in_the_player_beats_the_settings_until_the_next_title`.
  - `turning_autoplay_off_stops_a_countdown`: `next` is still offered, `starts_in_ms` is `None`, and nothing starts within 30 s of simulated time. Turning it on again affects the next end only.
  - mpv: `style_and_decoding_change_while_playing`: reads back `sub-color` `#FFFFFF00`, `sub-back-color` `#C0000000`, `hwdec` `no`, then the defaults again.
- [ ] **Step 2: Run** — `cargo test -p media-core -p player-mpv`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** Current mpv needs `sub-border-style=background-box` for a box, while the 0.37 on Linux has no such property and draws the box from `sub-back-color` alone. Set both and ignore only "property not found" for the first. Defaults: white `#FFFFFFFF`, no box, `auto-safe`.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Let playback settings change while the app runs"`

---

### Task 3: Settings that apply

**Files:** Modify `media-app/src/{api,settings,lib,sessions,subtitles}.rs`, `client.ts`, `store.ts`, mock. Test `crates/media-app/tests/settings.rs` (new), `subtitles.rs`.

**Interfaces — Consumes:** Task 2. **Produces**, every struct with `#[serde(default)]`:
```rust
pub struct Settings { pub playback: PlaybackSettings, pub languages: LanguageSettings,
                      pub subtitle_style: SubtitleStyle, pub torrents: TorrentSettings }
pub struct PlaybackSettings { pub quality: Quality, pub autoplay_next: bool, pub test_links: bool,
                              pub hardware_decoding: bool }          // Auto, true, true, true
pub struct LanguageSettings { pub audio: Vec<String>, pub show_subtitles: bool, pub subtitles: Vec<String> } // [], true, []
```

- [ ] **Step 1: Write failing tests**
  - `play_uses_the_default_quality`: 720p chosen in settings; `PlayBest { quality: None }` starts the 720p source, and that is the one tested before Play.
  - `link_testing_can_be_turned_off`: the prober is never called for a title opened afterwards, also not on a switch.
  - `autoplay_off_offers_the_next_episode_only`.
  - `an_earlier_language_from_an_addon_replaces_a_later_one_in_the_video`; `nothing_is_fetched_when_subtitles_are_off`; `a_choice_in_the_player_is_not_saved`.
  - `bad_settings_are_refused_whole`: 11 languages, `"xx1"`, 3000 as quality give `InvalidValue`, and a snapshot shows the old ones.
  - `settings_apply_in_the_order_they_were_sent`: 50 changes from two tasks; engine, database and last event agree.
- [ ] **Step 2: Run** — `cargo test -p media-app`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** `show_subtitles: false` is `Off`; an empty list means no preference. `SelectAudio`, `SelectSubtitle` and `AddSubtitleFile` stop writing `audio_language` and `subtitle_language`.
- [ ] **Step 4: Run all Rust and web checks** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Save and apply playback, language and subtitle settings"`

---

### Task 4: Nothing lost when updating

**Files:** Modify `settings.rs`, `database.rs`. Test in both.

**Interfaces — Produces:** `Database` version 4, which adds `ALTER TABLE profiles ADD COLUMN missing_json TEXT NOT NULL DEFAULT '[]'`. `Database::open` also sets `PRAGMA secure_delete = ON`.

- [ ] **Step 1: Write failing tests**
  - `settings_of_stage_6_are_kept`: the literal text `{"torrents":{"useTorrents":"on","uploadLimitKb":500,"diskLimitGb":20}}` loads with those values and defaults for the rest.
  - `one_unreadable_part_does_not_lose_the_others`: a bad `languages` keeps `torrents`; bad `torrents` become `Ask`, never `On`.
  - `remembered_languages_become_settings`: `audio_language = "jpn"` and `subtitle_language = "eng"` give `["jpn"]` and `["eng"]`; `"off"` gives `show_subtitles: false`. Once settings are saved, the old values no longer count.
  - `upgrades_version_3_keeping_data`, in the style of the two before it, with a title, a position and filters.
- [ ] **Step 2: Run** — `cargo test -p media-core database && cargo test -p media-app settings`. Expected: FAIL. If the first one passes already because of Task 3, note that and go on.
- [ ] **Step 3: Implement.** Each part of the settings is read and checked by itself.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Keep saved settings when the app is updated"`

---

### Task 5: Several profiles in the registry

**Files:** Modify `registry.rs`. Test in it.

**Interfaces — Consumes:** Task 4's column. **Produces:**
```rust
pub struct Profile { pub id: i64, pub name: String, pub addon_count: u32, pub active: bool, pub missing: Vec<MissingAddon>,
                     pub only_here: Vec<String> }                          // names of addons no other profile uses
pub struct MissingAddon { pub addon_id: String, pub name: String, pub choices: AddonChoices }
pub struct AddonChoices { pub enabled: bool, pub tier: Tier, pub timeout_ms: u32, pub allow_probe: bool, pub pinned: bool }
impl Registry {
  pub fn profiles(&self) -> Result<Vec<Profile>, _>;                       // by name, ignoring case
  pub fn create_profile(&self, name: &str) -> Result<i64, _>;              // these three also switch to it
  pub fn duplicate_profile(&self, id: i64, name: &str) -> Result<i64, _>;
  pub fn add_profile(&self, new: NewProfile) -> Result<i64, _>;            // Task 6, in one transaction
  pub fn rename_profile(&self, id: i64, name: &str) -> Result<(), _>;
  pub fn switch_profile(&self, id: i64) -> Result<(), _>;
  pub fn delete_profile(&self, id: i64) -> Result<(), _>;                  // the active one: switches to the first left
  pub fn forget_missing(&self, addon_id: &str) -> Result<(), _>;
}
pub struct NewProfile { pub name: String, pub filters: Filters, pub addons: Vec<(AddonInput, Manifest, AddonChoices)>, pub missing: Vec<MissingAddon> }
// RegistryError gains BadName, NameTaken, TooManyProfiles, LastProfile.
```

- [ ] **Step 1: Write failing tests**
  - `each_profile_has_its_own_choices`: order, tier, enabled, pin and filters differ after switching back and forth.
  - `an_addon_can_be_in_two_profiles`: installing the same link in a second profile works and shares one `addons` row; twice in the same profile is `AlreadyInstalled`; `find` and `pin_meta` look only at the active profile.
  - `removing_from_one_profile_keeps_the_other`; `the_last_use_deletes_the_link`: the row and its start times are gone. The same through `delete_profile`, and `only_here` named it before.
  - `the_last_profile_stays`; `names_are_trimmed_and_unique_ignoring_case`: `" Ærø "` clashes with `"ærø"`; empty, 51 characters and control characters are `BadName`; the 51st profile is refused.
  - `adding_a_missing_addon_restores_its_choices`: matched by the manifest's `id`; the entry then disappears; sharing stays off.
  - `there_is_always_one_active_profile`: after every operation, also when its transaction fails midway.
- [ ] **Step 2: Run** — `cargo test -p media-core registry`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** Compare names with Rust's `to_lowercase`, as SQLite knows only ASCII.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Keep several addon profiles"`

---

### Task 6: The profile file

**Files:** Create `crates/media-core/src/profile_file.rs`. Modify `registry.rs`. Test in the new file.

**Interfaces — Consumes:** Task 5. **Produces:**
```rust
pub fn write(profile: &str, filters: &Filters, addons: &[InstalledAddon], pinned: Option<&str>, missing: &[MissingAddon], with_links: bool) -> String;
pub fn read(text: &str) -> Result<ProfileFile, ProfileFileError>;
pub struct ProfileFile { pub name: String, pub filters: Filters, pub addons: Vec<(AddonInput, Manifest, AddonChoices)>, pub missing: Vec<MissingAddon> }
pub enum ProfileFileError { TooLarge, NotAProfile, Newer }
```
The file:
```json
{ "kind": "media-client-profile", "version": 1, "name": "Films", "filters": {},
  "addons": [{ "id": "org.example", "name": "Example", "choices": {}, "link": "https://…", "manifest": {} }] }
```
A pasted addon has `snippet` in place of `link`. Without links, `link`, `snippet` and `manifest` are absent.

- [ ] **Step 1: Write failing tests**
  - `comes_back_the_same`: with links, writing, reading, `add_profile` on an empty database and writing again gives the same text. Includes a pasted addon, a disabled one, one still missing, the pin, the order and every filter.
  - `without_links_nothing_private_is_written`: an addon at `https://SECRET1.example/SECRET2/manifest.json`, whose logo holds `SECRET3`, and a snippet holding `SECRET4`: none is in the text. All of them read back as `missing`.
  - `one_bad_addon_becomes_missing`: public `http`, `file:`, `configurationRequired`, an unreadable manifest, a repeated link, a timeout of 60 s. The good ones are kept.
  - `refuses_what_is_no_profile`: `""`, `[]`, an addon manifest, 10 MB plus one byte (`TooLarge`), `version: 2` (`Newer`), more than 500 addons.
  - `names_in_the_file_are_cleaned`: control characters and 10,000 letters give at most 50 clean characters, or "Imported profile" when nothing is left.
  - `sharing_is_never_imported`: `"sharePlayback": true` placed anywhere has no effect.
- [ ] **Step 2: Run** — `cargo test -p media-core profile_file`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** Links go through `parse_input`, manifests through the parser used for addon replies.
- [ ] **Step 4: Run** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Write and read profile files"`

---

### Task 7: Profile commands

**Files:** Create `media-app/src/{profiles,downloads}.rs`, `media-app/tests/profiles.rs`. Modify `api.rs`, `lib.rs`, `addons.rs`, `activity.rs`, client, mock, `window.rs`.

**Interfaces — Consumes:** Tasks 5 and 6. **Produces:**
- Commands `CreateProfile { name }`, `DuplicateProfile { profile_id, name }`, `RenameProfile { profile_id, name }`, `SwitchProfile { profile_id }`, `DeleteProfile { profile_id }`, `ExportProfile { profile_id, with_links }`, `InspectImport { text }`, `ImportProfile { text, name }`, `ForgetMissing { addon_id }`. Profile IDs are text in the API.
- Replies `SavedFile { name }`, `ImportPreview { name, addons: Vec<ImportedAddon> }` with `ImportedAddon { name, included: bool }`.
- `AppSnapshot.profiles` and `AppEvent::ProfilesChanged { profiles: Vec<ProfileItem> }`, with `ProfileItem { id, name, addon_count, active, only_here: Vec<String>, missing: Vec<MissingItem> }` and `MissingItem { addon_id, name }`.
- `Services.downloads: Option<PathBuf>`; `downloads::save(folder: Option<&Path>, name: &str, text: &str) -> Result<String, AppError>`.

- [ ] **Step 1: Write failing tests**
  - `switching_changes_addons_filters_and_catalogs`: events `ProfilesChanged`, `AddonsChanged`, `FiltersChanged`, in that order, and a snapshot that agrees.
  - `a_film_goes_on_when_the_profile_changes`: phase stays `Playing`, no second load. The next episode asks the new profile's addon.
  - `an_addon_told_about_the_start_is_told_about_the_stop`, although the new profile lacks it. An addon that only the new profile has is not told about that film.
  - `an_export_can_be_imported`: preview, import and snapshot; the new profile is active, and an included addon answers a catalog request without being installed first.
  - `a_failed_import_changes_nothing`: name taken; the snapshot is the same as before.
  - `saving_never_replaces_a_file`: two exports of `Films` give `Films.profile.json` and `Films (2).profile.json`. The names `CON`, `a/b\c:d` and `...` give files that Windows accepts, inside the folder. A missing folder is a `Storage` error in a full sentence without a path.
- [ ] **Step 2: Run** — `cargo test -p media-app --test profiles`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** `Activity` remembers which addons were told about a start and sends the rest of that video's events to the same ones. Files are made with `create_new`.
- [ ] **Step 4: Run all checks** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Switch, export and import profiles in the app"`

---

### Task 8: Privacy and the log

**Files:** Create `media-app/src/journal.rs`, `media-app/tests/privacy.rs`. Modify `library.rs`, `history.rs`, `database.rs`, `lib.rs`, `api.rs`, `torrent-engine/src/lib.rs`, client, mock.

**Interfaces — Produces:**
- Commands `ClearHistory`, `ClearTimings`, `DeleteAllData`, `ExportLog`, `GetRecentStarts`.
- `Reply::RecentStarts { starts: Vec<RecentStart> }`, with `RecentStart { addon_name, host, at_ms, first_frame_ms: Option<u32>, attempts }`; `StartRecord` gains `recorded_at`.
- `AppEvent::Reset { snapshot }`; `AppSnapshot.about: About { version, player_version }`, filled from `Services.about`.
- `Library::clear_history()`, `Database::reset(&self)`, `TorrentControl::forget(&self)`: async, leaves the network, deletes the data and the list of nodes.
- `Journal::note(&self, line: String)`, `Journal::text(&self) -> String`.

- [ ] **Step 1: Write failing tests**
  - `clearing_history_keeps_the_library`: a film in the library loses its position; one only watched is gone; `TitleStateChanged` arrives for both; what was playing has stopped and is not saved again within 60 s of simulated time.
  - `clearing_timings_forgets_starts`: the list is empty, and the source order no longer uses them.
  - `deleting_everything_leaves_a_fresh_app`: with two profiles, settings, volume 40, history and a torrent, the snapshot afterwards equals a first start's. The same `App` can install the same addon at once. Raw bytes of `app.db` hold neither a planted title nor a profile name. `forget` was called.
  - `the_log_holds_nothing_private`: plant distinct secrets in an addon link, stream link, header, torrent hash, tracker, title, video ID, search, subtitle link, file name and profile name; play, fail, switch and search. The exported file holds none, but does hold the host, "The connection was lost" and the version.
  - `the_log_keeps_the_newest_lines`: after 1500 notes there are 1000, ending with the last.
- [ ] **Step 2: Run** — `cargo test -p media-app --test privacy`. Expected: FAIL to compile.
- [ ] **Step 3: Implement.** `reset` empties every table except the key that recognises repeated links, adds the "Default" profile, then runs `VACUUM`. The journal is fed only from typed values (phases, `FailReason`, hosts, addon names, durations), never from free text.
- [ ] **Step 4: Run all checks** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Clear history, delete all data and export a log"`

---

### Task 9: `stremio://` links

**Files:** Create `apps/desktop/src-tauri/src/stremio_links.rs`. Modify `Cargo.toml`, `window.rs`, `media-app/src/{api,lib,links,settings}.rs`, client, mock, `InstallDialog.tsx`, `app.tsx`. Test in the new file, `media-app/tests/addons.rs`, `links.spec.ts`.

**Interfaces — Produces:**
- `Settings.open_stremio_links: bool`, default `false`.
- `trait LinkRegistration: Send + Sync { fn set(&self, on: bool) -> Result<(), LinkError>; }` in `media-app`, and `Services.links`.
- `App::receive_link(&self, text: &str)`; `AppSnapshot.received_link: Option<String>`; `AppEvent::LinkReceived { text }`; `Command::DismissLink`.
- `trait Keys { fn get(&self, path, name) -> Option<String>; fn set(..); fn remove(..); }` over `HKEY_CURRENT_USER\Software\Classes`, and `register(keys, exe: &str)`, `unregister(keys, exe: &str)`.

- [ ] **Step 1: Write failing tests**
  - `turning_it_off_gives_the_links_back`: with another app's command present before, `register` then `unregister` restores it exactly; with none, the whole key is gone.
  - `another_app_that_took_over_is_left_alone`: the command changed after `register`; `unregister` changes nothing.
  - `a_moved_app_registers_again`: `register` with a new path keeps the other app's saved command. The command is `"<exe>" "%1"`, also for a path with spaces.
  - `a_failed_registration_leaves_the_setting_off`, with a clear message.
  - `a_link_received_before_the_page_is_ready_is_in_the_snapshot`; `a_link_that_is_no_addon_is_refused`: `stremio:///detail/movie/x` and `--flag` only bring the window forward. A link longer than 8,000 characters is ignored.
  - UI: a received link opens the install dialog with the link filled in and checked, but nothing is installed until **Install**; in the player it waits until the player is left.
- [ ] **Step 2: Run** — Expected: FAIL to compile.
- [ ] **Step 3: Implement.** The link is the first argument that starts with `stremio://`, at start and in the single-instance callback. With the setting on, each start registers again.
- [ ] **Step 4: Run all checks** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Open stremio links from the browser, if wanted"`

---

### Task 10: Settings page

**Files:** Create `screens/Settings.tsx`, `parts/{FilterFields,LanguageList,Confirm}.tsx`, `tests/settings.spec.ts`. Modify `FilterDialog.tsx`, `TorrentSettings.tsx`, `app.tsx`, `router.ts`, `style.css`.

**Interfaces — Consumes:** Tasks 3, 8 and 9. **Produces:** route `/settings`; `FilterFields`, used by the page and by the dialog in the source list.

Sections in the order of the spec: Playback, Languages, Subtitles, Source filters, Torrents, Links, Privacy, Diagnostics, About. The filter section and dialog are titled "Source filters for <profile>". The torrent section moves here; the dialog keeps a link to it.

- [ ] **Step 1: Write failing tests**
  - Every control shows its saved value, and changing it sends the whole settings once. A refused change goes back and says why.
  - Languages: add, remove and move up and down by keyboard alone; focus stays on the moved item; its new place is announced. The tenth hides **Add**.
  - Filters changed here show in the dialog, and the other way round. The existing torrent tests pass on this page.
  - **Clear history** and **Delete all data** ask first. The second lists what is lost: "all profiles, addons and their links, your library, positions and settings". Cancel has the focus. After deletion the app shows Home as on its first start.
  - Recent starts show addon, site, time to picture and attempts, or "No starts yet". **Export log** names the file.
  - Leaving during typing neither loses a complete value nor saves half a one.
  - No sideways scrolling at the four sizes.
- [ ] **Step 2: Run** — `npx playwright test settings --trace off`. Expected: FAIL.
- [ ] **Step 3: Implement.** Look at screenshots of each section at 960×600 and 1920×1080 and fix what is unclear.
- [ ] **Step 4: Run all web checks** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Add the settings page"`

---

### Task 11: Profiles page

**Files:** Create `screens/Profiles.tsx`, `tests/profiles.spec.ts`. Modify `Addons.tsx`, `app.tsx`, `router.ts`, mock scenarios (`profiles-many`, `profiles-missing`, `import-bad`).

**Interfaces — Consumes:** Task 7. **Produces:** route `/profiles`, reached from Addons. With more than one profile, the top bar shows a menu to switch.

- [ ] **Step 1: Write failing tests**
  - Create, duplicate, rename, switch and delete by keyboard; a taken name is explained beside its field. Deleting names the addons used nowhere else, as their links go too. The only profile has no **Delete**.
  - Export: "Include addon links" is off; turning it on shows the warning; the result names the file.
  - Import: choosing a file shows its name, the addons included and those to add again, before anything is saved. A taken name can be changed there. A bad file gives its reason, and another can be chosen. A file over 10 MB is refused unread.
  - Missing addons are listed on Addons. **Add** opens the install dialog; **Dismiss** removes the entry.
  - Switching from the top bar on Home loads the new profile's rows, and late rows of the old one do not appear.
- [ ] **Step 2: Run** — Expected: FAIL.
- [ ] **Step 3: Implement**, with screenshots as in Task 10.
- [ ] **Step 4: Run all web checks** — Expected: PASS.
- [ ] **Step 5: Commit** — `git commit -m "Add the profiles page"`

---

### Task 12: On Windows

**Files:** Modify `smoke-app.mjs`, `test-addon.mjs`, `docs/app/checklist.md`, `README.md`, the roadmap, and the design where a decision above differs from it.

- [ ] **Step 1: Add steps to the Windows test**
  - `starts with settings saved by an older version`: write the stage 6 settings text into the database before the first launch, if the tools on the runner allow it; otherwise rely on Task 4 and say so.
  - `keeps settings after a restart`: default quality 720p, Danish subtitles first. Replaces the step on the remembered subtitle language.
  - `exports a profile, deletes all data and imports it`: the addon answers again. The file without links lacks the addon's key.
  - `opens a stremio link in the running app`: setting on, `Start-Process "stremio://…"`; one window, install dialog filled. Setting off: the registry key is gone.
  - `turns hardware decoding and the subtitle box on and off during a film`: the picture goes on, and the box shows in a screenshot.
  - The last step also searches the exported log and the data folders for planted secrets.
- [ ] **Step 2: Push and wait for both runs, "Windows app" and "CI"** — Expected: both succeed; every new step prints `ok`.
- [ ] **Step 3: Checklist items 26–32**: default quality and languages; a second profile; export and import; YouTube; a web link; a `stremio://` link from a browser; delete all data. Remove "Not in this version yet" for this stage, and warn that an export with links is private.
- [ ] **Step 4: Roadmap**: stage 7 "Built"; stage 8 gains addon lists.
- [ ] **Step 5: Commit** — `git commit -m "Test profiles and settings in the Windows app"`

## Verification

From the repository's root; each must succeed:

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```
```bash
cargo clippy -p desktop --all-targets -- -D warnings && cargo test -p desktop
```
```bash
cargo clippy -p desktop -p video-proof -p torrent-engine --target x86_64-pc-windows-gnu -- -D warnings
```
```bash
npm run typecheck && npm test && npm run build && npm run test:ui -- -- --trace off
```
```bash
git diff --exit-code packages/client/src/generated
```
