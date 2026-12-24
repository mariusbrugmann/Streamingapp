# Addon Engine Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A tested Rust core that installs Stremio-protocol addons, queries them in parallel with early exit, and ranks the results, usable from a command-line tool.

**Architecture:** One `media-core` crate with small modules. Parsing, matching and ranking are pure functions. Network, encryption and time sit behind traits or Tokio's paused clock, so behaviour is tested without real services. The router publishes complete snapshots with increasing revisions.

**Tech Stack:** Rust 1.97, Tokio 1.55, reqwest 0.13, serde, rusqlite 0.44 (bundled SQLite), url, regex, thiserror; wiremock and tempfile for tests; clap for the tool.

**Spec:** `docs/superpowers/specs/2026-12-24-media-client-design.md`, sections 4–7, 11. Field names follow section 3 of `2026-12-24-ui-ux-breakdown.md`.

## Global Constraints

- `media-core` has no Tauri, mpv or UI dependency and builds on Linux and Windows.
- Licence `GPL-3.0-or-later`.
- No addon is bundled, suggested or named in code, tests or help text. No debrid-specific calls.
- Manifest fetch: 5 s, 2 MB cap. Other responses: 10 MB cap.
- Stream timeouts: Primary 3 s, Backup 5 s; per-addon range 3–5 s.
- Results reused for at most 2 minutes, less if cache headers say so.
- Full addon addresses never appear in logs, errors, `Debug` output or UI types; only `https://host/…/manifest.json`.
- Unknown parsed values stay `None`.

## Review Focus

1. A link to the addon's `/configure` page, or with stray spaces or line breaks: it becomes the manifest address (Task 1).
2. A `200` reply containing HTML, or `{"streams": null}`: HTML is an error for that addon only; null is an empty list (Task 3).
3. Names such as "Cameron", "Camelot" or "1917": not mistaken for a CAM copy or a resolution (Task 5).
4. One addon installed twice with different settings: both run, and removing one leaves the other (Task 4).
5. A connection failure to an address containing a debrid key: the shown error has no key (Task 3).

## Files

```text
crates/media-core/src/
  lib.rs
  input.rs       Pasted text -> address or JSON snippet
  manifest.rs    Manifest types and request matching
  model.rs       Meta, stream and subtitle types; tolerant parsing
  transport.rs   HTTP and snippet transports
  registry.rs    Installed addons, SQLite, encryption trait
  secrets_windows.rs  DPAPI
  stream_text.rs Reads resolution, size etc. from text
  ranking.rs     Filters, estimates, ordering
  router.rs      Parallel stream session
crates/media-core/tests/router.rs
crates/addon-cli/src/main.rs, crates/addon-cli/tests/cli.rs
```

---

### Task 1: Reading what the user pastes

**Files:** Create `crates/media-core/{Cargo.toml,src/lib.rs,src/input.rs}`

**Interfaces — Produces:**

```rust
pub struct AddonUrl(/* private */);          // Debug and Display are redacted
impl AddonUrl {
    pub fn parse(text: &str) -> Result<AddonUrl, InputError>;
    pub fn expose(&self) -> &str;
    pub fn redacted(&self) -> String;
    pub fn resource_url(&self, resource: &str, kind: &str, id: &str, extra: &[(&str, &str)]) -> url::Url;
    pub fn configure_url(&self) -> url::Url;
    pub fn is_insecure(&self) -> bool;       // plain http
}
pub struct Snippet { pub manifest: serde_json::Value, pub responses: BTreeMap<String, serde_json::Value> }
pub enum AddonInput { Url(AddonUrl), Snippet(Snippet) }
pub enum InputError { Empty, BadAddress, UnsupportedScheme, InsecurePublicAddress, BadJson(String), ManifestHasNoAddress }
pub fn parse_input(text: &str) -> Result<AddonInput, InputError>;
```

- [ ] **Step 1: Write failing tests**

```rust
#[test] fn normalises_addresses() {
    for (input, want) in [
        ("stremio://a.example/x/manifest.json", "https://a.example/x/manifest.json"),
        ("https://a.example",                   "https://a.example/manifest.json"),
        ("https://a.example/key/",              "https://a.example/key/manifest.json"),
        (" https://a.example/key/configure \n", "https://a.example/key/manifest.json"),
        ("https://a.example/manifest.json?k=1", "https://a.example/manifest.json?k=1"),
        ("stremio://127.0.0.1:7000/manifest.json", "http://127.0.0.1:7000/manifest.json"),
        ("http://192.168.1.5:7000",             "http://192.168.1.5:7000/manifest.json"),
    ] { assert_eq!(AddonUrl::parse(input).unwrap().expose(), want); }
}
#[test] fn rejects_bad_addresses() {
    // "" Empty; "ftp://a.example" and "file:///x" UnsupportedScheme;
    // "http://a.example" InsecurePublicAddress; "https://" BadAddress
}
#[test] fn builds_resource_addresses() {
    let u = AddonUrl::parse("https://a.example/key/manifest.json?k=1").unwrap();
    assert_eq!(u.resource_url("stream", "series", "tt1:1:2", &[]).as_str(),
        "https://a.example/key/stream/series/tt1%3A1%3A2.json?k=1");
    assert_eq!(u.resource_url("catalog", "movie", "top", &[("search", "game of thrones"), ("skip", "100")]).as_str(),
        "https://a.example/key/catalog/movie/top/search=game%20of%20thrones&skip=100.json?k=1");
    assert!(u.resource_url("meta", "movie", "a/../b", &[]).as_str().contains("a%2F..%2Fb.json"));
}
#[test] fn never_prints_key() {
    let u = AddonUrl::parse("https://a.example/SECRET/manifest.json?t=SECRET").unwrap();
    assert_eq!(format!("{u}"), "https://a.example/…/manifest.json");
    assert!(!format!("{u:?}").contains("SECRET"));
}
#[test] fn reads_json() {
    // {"manifest":{},"responses":{}}              -> Snippet
    // {"id":"x","transportUrl":"https://a.example"} -> Url
    // {"id":"x"}                                  -> ManifestHasNoAddress
    // {oops                                       -> BadJson
}
```

- [ ] **Step 2: Run** `cargo test -p media-core input`. Expected: compile failure.
- [ ] **Step 3: Implement.** Private means loopback, RFC 1918, link-local, IPv6 unique-local, or `localhost`. Encode path parts like JavaScript's `encodeURIComponent`.
- [ ] **Step 4: Run again.** Expected: 5 passed.
- [ ] **Step 5: Commit** `Parse addon addresses and JSON snippets`

---

### Task 2: Manifests and matching

**Files:** Create `src/manifest.rs`

**Interfaces — Produces:**

```rust
pub struct Manifest { pub id: String, pub name: String, pub version: String, pub description: String,
    pub logo: Option<String>, pub types: Vec<String>, pub id_prefixes: Option<Vec<String>>,
    pub resources: Vec<Resource>, pub catalogs: Vec<Catalog>, pub addon_catalogs: Vec<Catalog>,
    pub behavior_hints: ManifestHints }
pub struct Resource { pub name: String, pub types: Option<Vec<String>>, pub id_prefixes: Option<Vec<String>> }
pub struct Catalog { pub kind: String, pub id: String, pub name: String, pub extra: Vec<Extra> }
pub struct Extra { pub name: String, pub is_required: bool, pub options: Vec<String> }
pub struct ManifestHints { pub adult: bool, pub p2p: bool, pub configurable: bool, pub configuration_required: bool }
pub enum ManifestError { NotJson, NotAManifest(String) }
impl Manifest {
    pub fn parse(bytes: &[u8]) -> Result<Manifest, ManifestError>;
    pub fn handles(&self, resource: &str, kind: &str, id: &str) -> bool;
    pub fn home_catalogs(&self) -> Vec<&Catalog>;    // no required extra
    pub fn search_catalogs(&self) -> Vec<&Catalog>;  // has search; no other required extra
}
```

- [ ] **Step 1: Write failing tests**
  - `string_resource_uses_manifest_rules`: `resources:["stream"]`, `types:["movie"]`, `idPrefixes:["tt"]` handles `stream/movie/tt1`; not `stream/series/tt1`, `stream/movie/kitsu:1` or `meta/movie/tt1`.
  - `object_resource_overrides_manifest_rules`: `{name:"stream",types:["series"],idPrefixes:["kitsu:"]}` beats manifest values.
  - `object_without_prefixes_matches_every_id`: even when the manifest has `idPrefixes:["tt"]`.
  - `search_only_catalog_is_not_on_home`: required `search` is in `search_catalogs`, not `home_catalogs`; required `genre` is in neither.
  - `missing_id_name_or_resources_is_rejected`; missing `version` or `description` becomes an empty string; missing `catalogs` becomes empty; unknown fields and null optional fields are accepted.
- [ ] **Step 2: Run** `cargo test -p media-core manifest`. Expected: compile failure.
- [ ] **Step 3: Implement.** For object resources, absent `types` falls back to the manifest; absent `idPrefixes` means all IDs, as the protocol states.
- [ ] **Step 4: Run again.** Expected: all pass.
- [ ] **Step 5: Commit** `Parse manifests and match requests`

---

### Task 3: Responses and transport

**Files:** Create `src/model.rs`, `src/transport.rs`

**Interfaces — Consumes:** `AddonUrl`, `Snippet`. **Produces:**

```rust
pub enum StreamSource {
    Direct { url: url::Url, headers: Vec<(String, String)> },
    Torrent { info_hash: String, file_idx: Option<u32>, trackers: Vec<String> },
    YouTube { id: String },
    External { url: url::Url },
    Unsupported { reason: &'static str },
}
pub struct RawStream { pub source: StreamSource, pub name: Option<String>, pub description: Option<String>,
    pub filename: Option<String>, pub video_size: Option<u64>, pub video_hash: Option<String>,
    pub binge_group: Option<String>, pub subtitles: Vec<Subtitle> }
pub struct Subtitle { pub id: String, pub url: url::Url, pub lang: String, pub label: Option<String> }
// MetaPreview, Meta and Video mirror the UI breakdown; Video also has `streams: Option<Vec<RawStream>>`.
pub fn parse_streams(v: &Value) -> Result<Vec<RawStream>, TransportError>;
pub fn parse_catalog(v: &Value) -> Result<Vec<MetaPreview>, TransportError>;
pub fn parse_meta(v: &Value) -> Result<Option<Meta>, TransportError>;
pub fn parse_subtitles(v: &Value) -> Result<Vec<Subtitle>, TransportError>;

pub struct Request { pub resource: String, pub kind: String, pub id: String, pub extra: Vec<(String, String)> }
pub struct Reply { pub body: Value, pub max_age: Option<Duration> }
pub enum TransportError { Timeout, Status(u16), TooLarge, BadResponse, Connection }  // carries no address
#[async_trait] pub trait Transport: Send + Sync {
    async fn manifest(&self) -> Result<Manifest, TransportError>;
    async fn get(&self, request: &Request) -> Result<Reply, TransportError>;
}
pub struct HttpTransport { /* new(reqwest::Client, AddonUrl) */ }
pub struct SnippetTransport { /* new(Snippet) */ }
```

- [ ] **Step 1: Write failing parsing tests**
  - Each of `url`, `infoHash`, `ytId`, `externalUrl` maps to its kind; `nzbUrl`, `rarUrls`, `zipUrls`, `7zipUrls`, `tgzUrls`, `tarUrls` and `ftp://`/`rtmp://` URLs map to `Unsupported`.
  - `title` fills `description` when `description` is absent.
  - `proxyHeaders.request` becomes `headers`; entries containing CR or LF are dropped.
  - `infoHash` is lowercased and must be 40 hex characters; `sources` entries beginning `tracker:` lose that prefix.
  - `{"streams":[{"url":5},{"url":"https://a.example/v.mkv"}]}` returns one stream.
  - `{"streams":null}` and `{}` return an empty list; `[]` returns `BadResponse`.
  - The protocol document's own example, `{"meta":[{…}]}`, and the usual `{"meta":{…}}` both parse.
- [ ] **Step 2: Write failing transport tests** with wiremock:
  - `200` HTML → `BadResponse`; `404` → `Status(404)`; body over 10 MB → `TooLarge` without reading the rest.
  - `Cache-Control: max-age=30` → 30 s; `no-store` → 0; missing → `None`.
  - `connection_error_hides_key`: request `http://127.0.0.1:1/SECRET/manifest.json`; neither `{e}` nor `{e:?}` contains `SECRET`.
  - Snippet transport returns the matching path; an absent path → `Status(404)`.
- [ ] **Step 3: Run** `cargo test -p media-core`. Expected: new tests fail to compile.
- [ ] **Step 4: Implement.** Client: rustls, gzip and brotli, connection reuse, at most 5 redirects, user agent `Streamingapp/<version>`. Count bytes while streaming the body. Timeouts belong to the caller, except the 5 s manifest limit.
- [ ] **Step 5: Run again.** Expected: all pass.
- [ ] **Step 6: Commit** `Read addon responses tolerantly`

---

### Task 4: Installed addons

**Files:** Create `src/registry.rs`, `src/secrets_windows.rs`

**Interfaces — Produces:**

```rust
pub trait SecretBox: Send + Sync {
    fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SecretError>;
    fn open(&self, sealed: &[u8]) -> Result<Vec<u8>, SecretError>;
}
pub enum Tier { Primary, Backup }
pub struct InstalledAddon { pub install_id: String, pub input: AddonInput, pub manifest: Manifest,
    pub enabled: bool, pub tier: Tier, pub order: i64, pub timeout: Duration, pub allow_probe: bool,
    pub share_playback: bool, pub share_library: bool }
pub struct AddonPatch { pub enabled: Option<bool>, pub tier: Option<Tier>, pub timeout: Option<Duration>,
    pub allow_probe: Option<bool>, pub share_playback: Option<bool>, pub share_library: Option<bool> }
impl Registry {
    pub fn open(path: &Path, secrets: Arc<dyn SecretBox>) -> Result<Registry, RegistryError>;
    pub fn install(&self, input: AddonInput, manifest: Manifest) -> Result<InstalledAddon, RegistryError>;
    pub fn list(&self) -> Result<Vec<InstalledAddon>, RegistryError>;     // by order
    pub fn update(&self, install_id: &str, patch: AddonPatch) -> Result<(), RegistryError>;
    pub fn reorder(&self, install_ids: &[String]) -> Result<(), RegistryError>;
    pub fn remove(&self, install_id: &str) -> Result<(), RegistryError>;
    pub fn pin_meta(&self, install_id: Option<&str>) -> Result<(), RegistryError>;
    pub fn meta_candidates(&self, kind: &str, id: &str) -> Result<Vec<InstalledAddon>, RegistryError>;
}
// RegistryError: AlreadyInstalled(String), NeedsConfiguration, NotFound, BadTimeout, Secret, Database
```

- [ ] **Step 1: Write failing tests** with a temporary database and a reversible fake `SecretBox`:
  - `new_registry_is_empty`: `list()` is empty. This guards the empty-shelf rule.
  - `install_survives_reopen`: defaults are enabled, Primary, 3 s, probing on, both sharing flags off.
  - `changing_tier_sets_default_timeout`: Backup → 5 s, unless the patch gives a timeout; 2.9 s and 5.1 s → `BadTimeout`.
  - `same_address_twice_is_rejected` with the existing ID.
  - `same_addon_different_settings_are_separate`: same manifest `id`, two addresses; removing one leaves the other.
  - `configuration_required_is_rejected` → `NeedsConfiguration`.
  - `database_file_has_no_address`: raw file bytes (including `-wal`) contain neither `SECRET` nor the path.
  - `pinned_meta_comes_first_when_it_matches`: pinned handles `tt`; for `kitsu:1` only the other addon is returned. Disabled addons are never returned.
  - `removing_pinned_addon_clears_pin`.
- [ ] **Step 2: Run** `cargo test -p media-core registry`. Expected: compile failure.
- [ ] **Step 3: Implement.** Tables: `addons(install_id, sealed_input, address_hash, manifest_json)`, `profiles(id, name, active, pinned_meta)`, `profile_addons(profile_id, install_id, enabled, tier, sort, timeout_ms, allow_probe, share_playback, share_library)`. Create one profile named `Default`; profile management comes in stage 7. `address_hash` is HMAC-SHA-256 with a random key that is itself sealed and stored in `settings`. Use `PRAGMA user_version` for migrations and `foreign_keys=ON`. Install IDs are UUIDs. `DpapiSecretBox` uses `CryptProtectData`/`CryptUnprotectData` for the current user, with a Windows-only round-trip test.
- [ ] **Step 4: Run again.** Expected: all pass.
- [ ] **Step 5: Extend `ci.yml`** with a `windows-latest` job running `cargo test -p media-core`.
- [ ] **Step 6: Commit** `Store installed addons with encrypted addresses`

---

### Task 5: Reading details from stream text

**Files:** Create `src/stream_text.rs`

**Interfaces — Consumes:** `RawStream`. **Produces:**

```rust
pub struct StreamFacts { pub resolution: Option<u16>, pub size_bytes: Option<u64>, pub seeders: Option<u32>,
    pub cached: Option<bool>, pub hdr: Option<String>, pub video_codec: Option<String>, pub audio: Option<String>,
    pub languages: Vec<String>, pub release_type: Option<ReleaseType> }
pub enum ReleaseType { Cam, Telesync, Telecine, Screener, WebRip, WebDl, BluRay, Remux }
pub fn read_facts(stream: &RawStream) -> StreamFacts;
```

- [ ] **Step 1: Write a failing table test**

| Text | Expected |
|---|---|
| `4K HDR10 HEVC` | 2160, HDR10, HEVC |
| `Film.2019.1080p.BluRay.x264.DTS` | 1080, BluRay, H.264, DTS |
| `1440p WEB-DL` / `2K` | 1440, WebDl / 1440 |
| `UHD Remux DV` | 2160, Remux, Dolby Vision |
| `💾 1,4 GB 👤 52` | 1,400,000,000 bytes; 52 seeders |
| `Size: 2.5 GiB` | 2,684,354,560 bytes |
| `[X+] 1080p` or `⚡ 1080p` | cached true, for any 2–3 capital letters followed by `+` |
| `[X download] 1080p` or `⏳ 1080p` | cached false |
| `Movie.2024.HDCAM` / `HDTS` | Cam / Telesync |
| `Cameron.Story.720p`, `Camelot 720p` | 720, no release type |
| `1917 (2019)` | no resolution |
| `Blade Runner 2049 720p` | 720 |
| `ENG / Dutch / 🇫🇷` | `eng`, `nld`, `fra` |
| empty | every field empty |

  Also: `behaviorHints.videoSize` beats text size; where fields disagree on resolution, order is `filename`, `name`, `description`.
- [ ] **Step 2: Run** `cargo test -p media-core stream_text`. Expected: compile failure.
- [ ] **Step 3: Implement** as one static rules table of compiled, word-bounded regexes. Release types need separators on both sides.
- [ ] **Step 4: Run again.** Expected: all pass.
- [ ] **Step 5: Commit** `Read stream details from addon text`

---

### Task 6: Filters and ranking

**Files:** Create `src/ranking.rs`

**Interfaces — Consumes:** `RawStream`, `StreamFacts`, `Tier`. **Produces:**

```rust
pub enum Quality { Auto, Fixed(u16), Lower }            // Lower = below 720
pub struct Filters { pub min_resolution: Option<u16>, pub max_resolution: Option<u16>, pub max_size_bytes: Option<u64>,
    pub min_mbps: Option<f64>, pub max_mbps: Option<f64>, pub languages: Vec<String>, pub hdr: HdrRule,
    pub blocked_codecs: Vec<String>, pub blocked_releases: Vec<ReleaseType>, pub blocked_words: Vec<String>, pub allow_torrents: bool }
pub enum HdrRule { Any, Only, Never }
pub struct RankContext { pub quality: Quality, pub display_height: u16, pub runtime: Option<Duration>,
    pub throughput_mbps: Option<f64>, pub filters: Filters }
pub enum Probe { None, Running, Ok { ms: u32 }, Failed }
pub struct Candidate { pub stream_id: String, pub stream: RawStream, pub facts: StreamFacts, pub install_ids: Vec<String>,
    pub addon_names: Vec<String>, pub tier: Tier, pub addon_order: i64, pub probe: Probe, pub history_ms: Option<u32> }
pub struct Ranked { pub candidate: Candidate, pub playable: bool, pub start_ms: Option<u32>, pub bitrate_mbps: Option<f64>,
    pub hidden_by: Option<String>, pub reasons: Vec<String> }
pub fn rank(candidates: Vec<Candidate>, ctx: &RankContext) -> Vec<Ranked>;   // hidden items last
pub fn estimate_start_ms(c: &Candidate) -> Option<u32>;
```

- [ ] **Step 1: Write failing tests**
  - `fast_1080_beats_slow_4k`: estimates 800 ms and 6000 ms; Auto on a 2160 display.
  - `fast_4k_beats_fast_1080` on a 2160 display; the reverse on a 1080 display.
  - `low_bitrate_4k_loses`: 4K of 3 GB over 2 h (about 3.3 Mbps) loses to 1080p of 8 GB; its reasons include `4K looked low quality`.
  - `too_heavy_for_connection_loses`: 80 Mbps source at 100 Mbps measured loses to 20 Mbps.
  - `unknown_is_kept_but_lower`: with a size limit, unknown size stays, below a known acceptable one.
  - `filtered_is_hidden_with_reason`: CAM blocked → `hidden_by == Some("CAM")`, sorted last.
  - `fixed_quality_prefers_exact_then_lower_then_higher`: target 1080 with 720 and 2160 → 720; with 1080 → 1080.
  - `external_youtube_torrent_rules`: External and Unsupported are not playable; YouTube is playable but after Direct; torrents hidden when `allow_torrents` is false.
  - `order_is_stable`: shuffled input gives the same order.
  - `failed_probe_is_last_among_playable`.
- [ ] **Step 2: Run** `cargo test -p media-core ranking`. Expected: compile failure.
- [ ] **Step 3: Implement.** Bitrate = size × 8 ÷ runtime. Initial constants, kept together at the top:
  - Start estimate, first that applies: probe OK → `ms + 500`; history; cached true → 1200; cached false → 20000; torrent → 8000 with at least 20 seeders, else 20000; Direct with no evidence → 2400.
  - Quick means at most 2500 ms.
  - Low bitrate: under 8 Mbps at 2160, 4 at 1440, 2 at 1080, 1 at 720. Too heavy: over 70% of measured throughput.
  - Sort key: hidden; not playable; failed probe; YouTube; not quick; low or too heavy; distance from target quality; unknown under an active filter; language mismatch; tier; estimate; addon order; `stream_id`.
  - Resolution above target sorts after all at or below it. Unknown resolution sorts after known.
- [ ] **Step 4: Run again.** Expected: all pass.
- [ ] **Step 5: Commit** `Rank sources by quality and start time`

---

### Task 7: Parallel stream session

**Files:** Create `src/router.rs`, `tests/router.rs`

**Interfaces — Consumes:** Tasks 3–6. **Produces:**

```rust
pub struct RouterAddon { pub addon: InstalledAddon, pub transport: Arc<dyn Transport> }
pub enum AddonStatus { Waiting, Done, Empty, Timeout, Error, Skipped, Unsupported }
pub struct AddonProgress { pub install_id: String, pub name: String, pub status: AddonStatus, pub count: usize,
    pub elapsed_ms: Option<u64>, pub message: Option<String> }
pub enum Phase { Fetching, Enough, Complete }
pub struct SessionSnapshot { pub session_id: String, pub revision: u64, pub video_id: String, pub phase: Phase,
    pub addons: Vec<AddonProgress>, pub streams: Vec<Ranked>, pub hidden_count: usize, pub picked: Option<String> }
impl StreamRouter {
    pub fn new() -> StreamRouter;    // owns the reuse cache
    pub fn open(&self, kind: &str, video_id: &str, addons: Vec<RouterAddon>, ctx: RankContext) -> StreamSession;
}
impl StreamSession {
    pub fn updates(&self) -> tokio::sync::watch::Receiver<SessionSnapshot>;
    pub fn load_remaining(&self);
    pub fn retry(&self, install_id: &str);
    pub fn set_context(&self, ctx: RankContext);   // re-ranks, no refetch
}   // Drop cancels all requests
```

  `Unsupported` means the addon does not handle this title; the UI breakdown's `AddonProgress` omits it, so add `"unsupported"` there in this task.

- [ ] **Step 1: Write failing tests** with a fake `Transport` (delay, then reply) under `#[tokio::test(start_paused = true)]`:
  - `runs_in_parallel`: three addons at 1 s each complete at 1 s.
  - `shows_fast_results_before_slow_ones`: 100 ms result visible while a 2 s addon is `Waiting`.
  - `one_failure_is_isolated`: timeout, error and good replies → statuses `Timeout`, `Error`, `Done`, with streams present.
  - `timeouts_follow_tier`: Primary at 3 s, Backup at 5 s.
  - `enough_primary_results_cancel_backup`: three playable at target quality, one quick → Backup `Skipped`, its request dropped, phase `Enough`.
  - `primary_is_not_cancelled`: a second Primary at 2 s still delivers, then phase `Complete`.
  - `not_enough_keeps_backup`: only two good, or three with none quick.
  - `load_remaining_runs_skipped`; `retry_runs_one`.
  - `duplicates_merge`: same URL, or same hash and file index, from two addons → one item with both names; order from the better tier.
  - `drop_cancels_everything`.
  - `revisions_increase`, and `stream_id` is unchanged when other results arrive.
  - `reuses_results_for_two_minutes`: a second open at 119 s makes no request, at 121 s it does; `max_age` 30 s or 0 shortens this; errors are never reused.
  - `no_matching_addons_completes_immediately`.
- [ ] **Step 2: Run** `cargo test -p media-core --test router`. Expected: compile failure.
- [ ] **Step 3: Implement.** One task owns all session state and receives replies and commands over a channel; each request is a child task with its own `CancellationToken`. `stream_id` is a hash of source kind and address or info hash, salted with random session data so it reveals nothing. `picked` is the first playable, visible item. The addon list is copied when the session opens, so later changes to the registry affect only new sessions. `video.streams` handling belongs to stage 3, which holds the meta.
- [ ] **Step 4: Run again.** Expected: all pass.
- [ ] **Step 5: Commit** `Query stream addons in parallel`

---

### Task 8: Command-line tool

**Files:** Create `crates/addon-cli/{Cargo.toml,src/main.rs}`, `crates/addon-cli/tests/cli.rs`; modify `README.md`

**Interfaces — Produces:** `addon-cli`:

```text
addon-cli inspect <address>
addon-cli catalog <address> <type> <id> [--search TEXT]
addon-cli streams <type> <video-id> --primary <address>... [--backup <address>...] [--quality auto|2160|1440|1080|720]
```

- [ ] **Step 1: Write failing tests** running the binary against wiremock addons:
  - `inspect` prints name, version, resources and warnings.
  - `streams` prints each addon's status and time, then ranked sources with reasons.
  - Neither output nor errors contain the `SECRET` part of the address, or any full stream address.
  - A bad address exits with code 2 and one plain sentence.
- [ ] **Step 2: Run** `cargo test -p addon-cli`. Expected: failure.
- [ ] **Step 3: Implement.** Addresses may also come from `ADDON_PRIMARY` and `ADDON_BACKUP`, separated by spaces, to keep keys out of shell history. The tool stores nothing.
- [ ] **Step 4: Run the full check:** `cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test`. Expected: all pass.
- [ ] **Step 5: Update `README.md`:** what the project is, that it ships with no addons or content, licence, build and test commands, and a warning never to post configured addon links in issues.
- [ ] **Step 6: Commit** `Add command-line addon tester`
