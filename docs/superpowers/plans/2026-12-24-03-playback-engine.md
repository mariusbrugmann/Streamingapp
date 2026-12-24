# Playback Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Pressing Play starts the best quick source, recovers by itself when a source fails, switches quality without losing the picture, and moves on to the next episode.

**Architecture:** `media-core` gains link testing, start history and a playback engine. The engine is one Tokio task that owns all playback state, like the router, and publishes complete snapshots. mpv and torrents sit behind traits, so every failure is simulated on Tokio's paused clock. `player-mpv` implements the player trait, and a final test runs the engine against real mpv and faulty local servers.

**Tech Stack:** Rust 1.97, Tokio 1.55, reqwest 0.13, rusqlite 0.44, libmpv2 7.0.1. No new dependencies in `media-core`.

**Spec:** `docs/superpowers/specs/2026-12-24-media-client-design.md`, sections 7 (quality menu), 8, 9, 11, 14. Field names follow section 3 of `2026-12-24-ui-ux-breakdown.md`.

**Start condition:** Tasks 2–7 need nothing further. Tasks 1 and 8 change `player-mpv`; if the owner's Windows report shows a playback fault, fix that first. A window-layer fault does not affect this plan.

## Global Constraints

- `media-core` has no Tauri, mpv or UI dependency. `player-mpv` may depend on `media-core`, never the reverse.
- No addon or debrid service is named in code, tests or messages.
- Stream addresses and headers never appear in errors, `Debug`, snapshots, the database or logs. Hosts may.
- Only `http`/`https` reach the player. Header names or values containing CR or LF are dropped.
- Values, exactly: probe after title open 400 ms; probe `GET`, `Range: bytes=0-1024`, 2 s, 5 redirects; at most 2 leader probes per session before Play; resolved address reused 2 minutes; wait on Play up to 1.5 s; next candidate probed at 3 s; give up at 6 s (HTTP) or 20 s (torrent); at most 4 candidates; placeholder is under 3 minutes when the title runs over 15.
- Torrents are never started before Play.
- The player position is published at most four times a second.

## Decisions this plan makes

The spec leaves these open. Each is a proposal the owner can change.

| Topic | Decision |
|---|---|
| Stream that stops early | If the file "ends" with over 30 s left, that is a failure, not the end of the film |
| "Retry the same link once" | The allowance returns after 60 s of good playback, so two hiccups in a long film do not change source |
| New quality fails to start | Return to the previous source at the same position and say why |
| Source chosen by hand | Never silently replaced, before or during playback. It still gets its one retry |
| Next-episode countdown | 10 s, starting when the episode has ended, so credits and closing scenes are not cut |
| YouTube and external links | Never started by this engine; stage 7 adds them |
| Slow server in a probe | Counts as failed, so it is tried last, but it is still tried |

## Review Focus

1. The connection drops mid-film and mpv reports a normal end: playback resumes at that position, and the title is not marked finished (Task 6).
2. Play, Cancel, then Play on another title within a second: nothing from the first start appears or plays (Task 5).
3. An addon's required header contains a comma, and the next file needs no headers: the first arrives intact and the second request carries none of them (Task 1).
4. A link opens a login or error page with status 200: the probe fails it rather than calling it ready (Task 2).
5. Every source fails: the user sees one reason per source, with no private address in any of them (Tasks 1 and 5).

## Files

```text
crates/media-core/src/
  probe.rs            One small request that checks a link
  history.rs          Past start times, stored in SQLite
  database.rs         Opens the shared database and applies schema versions
  prepare.rs          Probes the leader while a title is open
  player.rs           Player and torrent traits, events, failure reasons
  playback/mod.rs     Public engine, snapshots, commands
  playback/worker.rs  The task that owns playback state
  playback/choose.rs  Pure choice rules: candidates, quality menu, next episode
  registry.rs         Modify: use database.rs
  router.rs, ranking.rs  Modify: accept probe results, history, bingeGroup
crates/media-core/tests/playback.rs
crates/player-mpv/src/{lib.rs,reason.rs}   Modify / create
crates/player-mpv/tests/engine.rs          Engine with real mpv
crates/player-mpv/examples/start_times.rs  Benchmark
```

---

### Task 1: Player loads with headers, position and clear failures

**Files:** Create `crates/media-core/src/player.rs`, `crates/player-mpv/src/reason.rs`. Modify `crates/media-core/src/lib.rs`, `crates/player-mpv/{Cargo.toml,src/lib.rs,tests/playback.rs}`, `apps/proof/src-tauri/src/main.rs`.

**Interfaces — Produces** (in `media_core::player`):

```rust
#[derive(Clone)] pub struct LoadRequest { pub url: Url, pub headers: Vec<(String, String)>, pub start_seconds: f64 } // Debug: host only
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum FailReason { HttpStatus(u16), Refused, HostNotFound, TimedOut, NotVideo, Placeholder, ConnectionLost, TorrentUnavailable, Unknown }
impl fmt::Display for FailReason;
pub enum PlayerEvent { /* moved from player-mpv; Failed becomes: */ Failed { load_id: u64, reason: FailReason } }
pub trait Player: Send + Sync {
    fn load(&self, request: &LoadRequest) -> Result<u64, PlayerError>;   // returns load_id
    fn set_paused(&self, paused: bool) -> Result<(), PlayerError>;
    fn seek_to(&self, seconds: f64) -> Result<(), PlayerError>;
    fn stop(&self) -> Result<(), PlayerError>;
}
```

`player-mpv` names its struct `MpvPlayer`, implements the trait, and keeps `decoder` and `mpv_version` as its own methods. Messages: "The server replied with error 403.", "The server refused the connection.", "The server's name was not found.", "The server did not respond in time.", "The link did not contain a video.", "This source is a short placeholder, not the title.", "The connection was lost.", "The torrent could not be opened.", "This source could not be played."

Facts checked against mpv 0.37:
- `loadfile` with named arguments through `mpv_command_node` avoids the argument order that changed in 0.38. `options` is a map of strings and applies to that file only.
- `http-header-fields` is a comma-separated list. A comma in a value must be written `\,`; unescaped, mpv sends a malformed header line.
- The end-of-file error only ever says "loading failed". The cause is in log messages at level `warn`: `HTTP error 403 Forbidden`, `Connection refused`, `Failed to resolve hostname`. Those lines contain addresses, so classify them and discard the text.

- [ ] **Step 1: Write failing tests.** In `tests/playback.rs`, with the test server recording request headers:

```rust
#[test] fn sends_headers_for_that_file_only() {
    // headers X-A: "one, two", X-B: "b\\", then a load with none
    // first request: X-A == "one, two", X-B == "b\\"; second request: neither header
}
#[test] fn drops_headers_with_line_breaks() { /* ("X-A", "a\r\nX-Evil: 1") and ("X\n", "a"): neither arrives, playback works */ }
#[test] fn starts_at_position() { /* start_seconds 1.5: first Position after FirstFrame is within 0.5 s of 1.5 */ }
#[test] fn says_why_it_failed() {
    // 403 -> HttpStatus(403); port 1 -> Refused; no-such.invalid -> HostNotFound; 200 with HTML -> NotVideo
    // a clip that plays after a 403 and then ends early must not report HttpStatus(403)
}
```

In `reason.rs`: a table test of log line → reason, and `no_message_contains_an_address` over every `FailReason`.

- [ ] **Step 2:** Run `cargo test -p player-mpv`. Expected: does not compile, `LoadRequest` not found.
- [ ] **Step 3:** Move the event and error types to `media-core`, add the trait, implement it. Remember the latest classified cause per load and clear it when a file starts. `start` is an option of the file and is left out when zero.
- [ ] **Step 4:** Update the proof app to the new names. Its commands and report stay the same.
- [ ] **Step 5:** Run `cargo test -p player-mpv && cargo clippy --all-targets -- -D warnings`. Expected: PASS. Run clippy for `video-proof` with `--target x86_64-pc-windows-gnu`. Expected: clean.
- [ ] **Step 6:** Commit `Load files with headers and explain failures`.

---

### Task 2: Checking a link

**Files:** Create `crates/media-core/src/probe.rs`.

**Interfaces — Produces:**

```rust
#[derive(Clone)] pub struct ProbeOk { pub ms: u32, pub resolved: Url, pub keeps_headers: bool }   // Debug: host only
#[async_trait] pub trait Prober: Send + Sync {
    async fn probe(&self, url: &Url, headers: &[(String, String)]) -> Result<ProbeOk, FailReason>;
}
pub struct HttpProber(/* private */);
impl HttpProber { pub fn new(client: reqwest::Client) -> HttpProber; }
```

- [ ] **Step 1: Write failing tests** with wiremock:

```rust
range_request_succeeds            // server sees "bytes=0-1024"; 206 -> Ok, resolved == the URL
follows_redirects                 // resolved is the final address; no Referer; given headers reach the first server
custom_headers_stay_on_their_host // redirect to another host: the addon's headers are not sent there and keeps_headers is false
server_ignoring_range_is_ok       // 200 with an endless body returns in under 1 s, reading at most 64 KB
bad_status_fails                  // 403 -> HttpStatus(403), 404, 500
web_page_fails                    // 200 "text/html" -> NotVideo; m3u8, octet-stream and no content type -> Ok
slow_server_fails                 // no reply -> TimedOut between 1.9 and 2.5 s
errors_hide_address
```

`keeps_headers` is true when the final host equals the first. Playing a resolved address on another host must leave the headers out too.

- [ ] **Step 2:** Run `cargo test -p media-core probe`. Expected: does not compile.
- [ ] **Step 3:** Implement. The 2 s limit covers redirects and the first body chunk. To keep headers on their host, follow redirects in the prober with a client whose redirect policy is `none`, at most 5, `http`/`https` only.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Check links before playing them`.

---

### Task 3: Remembering how fast sources start

**Files:** Create `crates/media-core/src/{database.rs,history.rs}`. Modify `registry.rs`, `lib.rs`.

**Interfaces — Produces:**

```rust
pub struct Database(/* private */);                       // Clone; shares one connection
impl Database { pub fn open(path: &Path) -> Result<Database, DatabaseError>; }
impl Registry { pub fn new(db: Database, secrets: Arc<dyn SecretBox>) -> Result<Registry, RegistryError>; } // replaces open
pub struct StartTiming { pub chosen_ms: u32, pub load_sent_ms: u32, pub opened_ms: Option<u32>, pub first_frame_ms: Option<u32>, pub attempts: u32 }
pub struct StartRecord { pub install_id: String, pub host: String, pub timing: StartTiming }
pub struct StartHistory(/* private */);                   // Clone
impl StartHistory {
    pub fn new(db: Database) -> StartHistory;
    pub fn record(&self, record: &StartRecord) -> Result<(), DatabaseError>;
    pub fn expected_ms(&self, install_id: &str, host: &str) -> Option<u32>;
    pub fn recent(&self, limit: u32) -> Result<Vec<StartRecord>, DatabaseError>;
    pub fn clear(&self) -> Result<(), DatabaseError>;
}
```

`expected_ms` is the median of `first_frame_ms − load_sent_ms` over the last 5 successful starts within 14 days, and `None` with fewer than 2. Keep the newest 500 records. Schema version 2 adds `start_timings`; removing an addon removes its rows. The spec's `host_stats` table is not created, because the median is read from `start_timings`.

- [ ] **Step 1: Write failing tests:**

```rust
upgrades_version_1_keeping_addons   // build a v1 file from the current SCHEMA, open, list() unchanged
opening_a_new_file_twice_at_once    // 2 threads, 20 rounds, both succeed (known fault in the current code)
newer_database_is_refused
needs_two_starts                    // 1 record -> None
median_ignores_failures_and_old     // 400, 600, 5000 -> 600; a record without a first frame and a 15-day-old one do not count
other_host_or_addon_is_separate
keeps_newest_500
removing_addon_removes_history
```

- [ ] **Step 2:** Run `cargo test -p media-core`. Expected: does not compile.
- [ ] **Step 3:** Implement. Read `user_version` inside an immediate transaction. Pass "now" into the query so the age test needs no waiting.
- [ ] **Step 4:** Run the same command. Expected: PASS, including every existing registry test.
- [ ] **Step 5:** Commit `Remember start times`.

---

### Task 4: Preparing the best link while a title is open

**Files:** Create `crates/media-core/src/prepare.rs`. Modify `router.rs`, `ranking.rs`, `tests/router.rs`.

**Interfaces:**
- Consumes: `Prober`, `StartHistory`, `StreamSession`.
- Produces:

```rust
impl StreamRouter { pub fn with_history(history: StartHistory) -> StreamRouter; }
impl StreamSession {
    pub fn set_probe(&self, stream_id: &str, probe: Probe);
    pub fn allows_probe(&self, stream_id: &str) -> bool;      // true if any addon offering it allows testing
}
pub struct RankContext { /* + */ pub preferred_binge_group: Option<String> }
pub struct Prepared { pub url: Url, pub headers: Vec<(String, String)>, pub from_probe: bool }
pub struct Preparer(/* private */);                            // dropping it stops testing
impl Preparer {
    pub fn start(session: Arc<StreamSession>, prober: Arc<dyn Prober>, enabled: bool) -> Preparer;
    pub async fn test(&self, stream_id: &str) -> Result<(), FailReason>;   // used later by the engine
    pub fn address(&self, stream_id: &str) -> Option<Prepared>;            // resolved if tested under 2 minutes ago, else original
    pub fn forget(&self, stream_id: &str);                                 // next address() is the original
}
```

A matching `bingeGroup` sorts directly after resolution distance, before language.

- [ ] **Step 1: Write failing tests** (paused clock, counting fake prober):

```rust
waits_400_ms_then_probes_leader     // 0 calls at 399 ms, 1 at 401 ms, candidate shows Running then Ok
late_leader_is_probed_when_it_arrives
at_most_two_leader_probes           // three successive leaders -> 2 calls
failed_probe_drops_the_leader       // the next candidate becomes picked
only_direct_links_are_probed        // torrent or YouTube leader -> 0 calls
probing_can_be_off                  // globally, and per addon through allow_probe
closing_the_title_stops_the_probe   // request future dropped
address_expires_after_two_minutes   // resolved at 119 s, original at 121 s
simultaneous_tests_share_one_request
history_sets_the_estimate           // known-fast host outranks an unknown one
binge_group_breaks_ties
probe_result_survives_later_addon_replies
```

- [ ] **Step 2:** Run `cargo test -p media-core`. Expected: does not compile.
- [ ] **Step 3:** Implement. The router worker keeps a map of probe results by stream ID and applies it in `candidates()`, and looks history up once per addon and host.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Test the best link while a title is open`.

---

### Task 5: Play, watchdog and fallback

**Files:** Create `crates/media-core/src/playback/{mod.rs,worker.rs,choose.rs}`, `crates/media-core/tests/playback.rs`. Modify `player.rs`, `lib.rs`.

**Interfaces:**
- Consumes: `Player`, `Preparer`, `StreamSession`, `StartHistory`.
- Produces:

```rust
#[async_trait] pub trait TorrentSource: Send + Sync {       // in player.rs; implemented in stage 6
    async fn open(&self, info_hash: &str, file_idx: Option<u32>, trackers: &[String]) -> Result<Url, FailReason>;
}
pub struct OpenTitle { pub kind: String, pub video_id: String, pub session: Arc<StreamSession>, pub preparer: Preparer,
                       pub runtime: Option<Duration>, pub context: RankContext }
pub struct Engine(/* private */);                            // dropping it stops the player
impl Engine {
    pub fn new(player: Arc<dyn Player>, events: mpsc::UnboundedReceiver<PlayerEvent>,
               torrents: Option<Arc<dyn TorrentSource>>, history: StartHistory) -> Engine;
    pub fn updates(&self) -> watch::Receiver<PlaybackSnapshot>;
    pub fn play_best(&self, title: OpenTitle, start_seconds: f64);
    pub fn play_stream(&self, title: OpenTitle, stream_id: &str, start_seconds: f64);
    pub fn try_next(&self);                                  // accepts the offered replacement
    pub fn stop(&self);                                      // also cancels a start
    pub fn set_paused(&self, paused: bool);
    pub fn seek_to(&self, seconds: f64);
}
pub enum PlaybackPhase { Idle, Choosing, Opening, Fallback, Playing, Paused, Buffering, Switching, Reconnecting, Failed, Ended }
pub struct StreamFailure { pub stream_id: String, pub message: String }
pub struct PlaybackSnapshot { pub session_id: Option<String>, pub revision: u64, pub phase: PlaybackPhase,
    pub stream_id: Option<String>, pub attempt: u32, pub max_attempts: u32, pub position_ms: u64, pub duration_ms: Option<u64>,
    pub failures: Vec<StreamFailure>, pub offered_stream_id: Option<String>, pub timing: Option<StartTiming>,
    pub notice: Option<String> }
// choose.rs, pure:
pub fn acceptable(r: &Ranked, ctx: &RankContext) -> bool;    // is_candidate, is_fast, meets the wanted quality, not YouTube
pub fn next_candidate<'a>(ranked: &'a [Ranked], tried: &HashSet<String>, torrents: bool) -> Option<&'a Ranked>;
```

Rules that the tests pin:
- On Play, start an acceptable leader at once. If no addon is still waiting, start the best at once. Otherwise wait until one becomes acceptable or 1.5 s pass, then take the best. With no candidate at all, wait for addons to settle.
- A failure using a resolved address calls `forget` and loads the original once, in the same attempt and under the same 6 s limit.
- `Opened` does not satisfy the watchdog; only `FirstFrame` does.
- A placeholder is detected from `Duration` as soon as it is known, even after a first frame. It requires a known title runtime over 15 minutes.
- Events with another `load_id` are ignored.
- A successful first frame writes a `StartRecord` off the worker's thread.

- [ ] **Step 1: Write failing tests** with a scripted `FakePlayer` (records loads; tests send events) on the paused clock:

```rust
prepared_title_loads_immediately        // acceptable leader: load recorded with 0 ms of clock time
waits_for_a_better_source_up_to_1500_ms // 720p at 100 ms, 1080p at 900 ms -> 1080p loads at 900; without it, 720p loads at 1500
takes_best_when_no_addon_is_waiting
play_before_any_source_waits            // the first source arrives at 2.8 s -> it plays; none at all -> Failed, no failures listed
error_moves_on_at_once                  // phase Fallback, attempt 2
no_first_frame_moves_on_at_6_s          // Opened arrives, FirstFrame does not
torrent_gets_20_s                       // and is skipped when TorrentSource is None
next_candidate_is_probed_at_3_s         // prober call for #2 at 3 s; a failed probe means #3 is loaded at 6 s
stale_resolved_address_retries_original // same attempt number, no entry in failures
four_failures_then_stops                // 5 sources: 4 loads, Failed, 4 reasons, no address in the snapshot's Debug
chosen_source_is_not_replaced           // Failed with offered_stream_id; try_next loads it
chosen_source_may_be_hidden_or_failed   // playable even when a filter hides it
youtube_is_never_auto_started
placeholder_is_rejected                 // 60 s video for a 100-minute title; accepted when the runtime is unknown or 10 minutes
cancel_then_play_another                // late events and replies from the first start change nothing
player_refusing_to_load_counts_as_failure
timing_is_recorded                      // chosen, load sent, opened, first frame, attempts; and stored in history
position_updates_at_most_four_per_second
dropping_engine_stops_player
```

- [ ] **Step 2:** Run `cargo test -p media-core --test playback`. Expected: does not compile.
- [ ] **Step 3:** Implement `choose.rs`, then the worker: one `select!` over commands, player events, session updates, the current deadline and running tests.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Start the best source and fall back when it fails`.

---

### Task 6: Recovering and switching during playback

**Files:** Modify `playback/{mod.rs,worker.rs,choose.rs}`, `tests/playback.rs`.

**Interfaces — Produces:**

```rust
impl Engine {
    pub fn set_quality(&self, quality: Quality);              // this title only
    pub fn switch_stream(&self, stream_id: &str);
}
pub struct QualityOption { pub value: Quality, pub available: bool, pub reason: Option<String> }
pub fn quality_options(ranked: &[Ranked], ctx: &RankContext) -> Vec<QualityOption>;   // Auto, 2160, 1440, 1080, 720, Lower
// PlaybackSnapshot gains: pub quality: Quality, pub qualities: Vec<QualityOption>
```

Unavailable reasons: "No source at this quality", or "Hidden by your filters" when only hidden ones exist. Switching tests the new link first when testing is allowed, trying up to 4 at that quality, while the old source keeps playing. A torrent or untestable link loads directly.

- [ ] **Step 1: Write failing tests:**

```rust
lost_connection_reloads_same_link       // Failed at 600 s -> phase Reconnecting, same stream, start_seconds 600
second_loss_moves_to_next_source        // same position
allowance_returns_after_60_s_playing
early_end_is_a_lost_connection          // Ended at 600 s of 6000 -> reload; at 5980 -> phase Ended; unknown duration -> Ended
loss_after_a_seek_uses_the_new_position
chosen_source_lost_twice_is_offered     // no silent replacement
paused_playback_stays_paused_after_reload
quality_switch_keeps_old_until_tested   // no load before the probe returns, phase Switching
quality_switch_resumes_position         // position at the moment of loading, not of pressing
failed_quality_switch_keeps_playing     // every probe fails: old source untouched, notice set
new_source_never_starts_returns_to_old  // load, 6 s, reload the old one at the same position, notice set
quality_choice_waits_for_skipped_addons // the only 4K source comes from a Backup addon that was skipped
choosing_twice_uses_the_last_choice
quality_options_say_why_unavailable
quality_lasts_for_this_title_only
```

- [ ] **Step 2:** Run `cargo test -p media-core --test playback`. Expected: FAIL to compile on `set_quality`.
- [ ] **Step 3:** Implement. A switch calls `StreamSession::set_context`, which already asks skipped addons again.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Recover during playback and switch quality`.

---

### Task 7: Next episode

**Files:** Modify `playback/{mod.rs,worker.rs,choose.rs}`, `tests/playback.rs`.

**Interfaces — Produces:**

```rust
pub fn next_video<'a>(videos: &'a [Video], current_id: &str, today: &str) -> Option<&'a Video>;
pub trait TitleOpener: Send + Sync {                          // the app opens sources for an episode
    fn open(&self, kind: &str, video_id: &str, context: RankContext) -> OpenTitle;
}
pub struct NextEpisode { pub video_id: String, pub label: String, pub starts_in_ms: Option<u64> }
impl Engine {
    pub fn set_series(&self, videos: Vec<Video>, opener: Arc<dyn TitleOpener>, autoplay: bool);
    pub fn play_next(&self);
    pub fn cancel_next(&self);
}
// PlaybackSnapshot gains: pub next: Option<NextEpisode>
```

`next_video` orders by season then episode, never moves from a normal season into season 0, and skips episodes released after `today` (`YYYY-MM-DD`). Without season and episode numbers it uses list order. Label: `S2 E4 · Title`.

- [ ] **Step 1: Write failing tests:**

```rust
next_video_rules                        // season end -> next season; specials; unreleased; unsorted list; last -> None
prepares_with_five_minutes_left         // opener called once at 300 s left, not at 301; again after seeking back: still once
prefers_same_binge_group                // context carries the current bingeGroup and quality
probes_with_one_minute_left             // no probe before that
counts_down_after_the_end               // Ended, starts_in_ms 10_000 falling, plays at 0 with start_seconds 0
cancel_stays_ended
play_next_skips_the_countdown           // also works mid-episode, before anything was prepared
autoplay_off_offers_without_countdown
early_connection_loss_does_not_advance  // the Task 6 rule wins
short_episode_prepares_at_start         // a 4-minute episode prepares once playing
```

- [ ] **Step 2:** Run `cargo test -p media-core --test playback`. Expected: FAIL to compile on `next_video`.
- [ ] **Step 3:** Implement. `Preparer::start` gains a `not_before: Option<Instant>` argument so an episode's sources can load without a test until one minute is left.
- [ ] **Step 4:** Run the same command. Expected: PASS.
- [ ] **Step 5:** Commit `Prepare and play the next episode`.

---

### Task 8: The engine with real mpv

**Files:** Create `crates/player-mpv/tests/engine.rs`, `crates/player-mpv/examples/start_times.rs`. Modify `docs/superpowers/plans/2026-12-24-roadmap.md`, `README.md`.

**Interfaces — Consumes:** everything above. A local server offers a manifest, a stream list and paths `/good`, `/dead` (403), `/hang`, `/page` (HTML), `/short` (3 s clip) and `/cut` (closes the connection part-way).

- [ ] **Step 1: Write the tests,** using a generated clip and `SnippetTransport` addons:

```rust
plays_through_fallback     // sources dead, page, good -> FirstFrame on good, attempt 3, two reasons
hanging_source_is_replaced // hang, good -> playing between 6 and 8 s
cut_connection_resumes     // reaches Playing again within 2 s of the position where it was cut
switches_quality           // 720p to 1080p at about the same position
```

- [ ] **Step 2:** Run `cargo test -p player-mpv --test engine`. Expected: PASS. These combine tested parts, so a failure here is a real defect: add the case to `tests/playback.rs`, then fix it.
- [ ] **Step 3: Write `start_times`:** 30 starts of a prepared link from a server adding 100 ms latency and limited to 50 Mbps. Print median and 95th percentile of Play → `loadfile` and Play → first frame, and exit 1 if the targets are missed (95% under 100 ms; median under 1 s). It must finish in about a minute.
- [ ] **Step 4:** Run `cargo run --release -p player-mpv --example start_times`. Expected: both targets met. Record the numbers in the README, stating that they come from a test server on Linux, not from real links. If a target is missed, report the number; do not change the target.
- [ ] **Step 5:** Mark stage 3 in the roadmap. Run `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`. Expected: PASS.
- [ ] **Step 6:** Commit `Prove playback against faulty servers`.

---

## Left for later stages

- Volume, speed, tracks and fullscreen controls: stage 4. Saved positions, watched marks and subtitles: stage 5. The torrent engine behind `TorrentSource`: stage 6.
- Smaller faults deferred from the addon engine review: unusual size formats, 360p/540p labels, `addon-cli` time limits and output cleaning, and simultaneous edits to one addon. Fix them in stage 4, when the interface first shows these values.
