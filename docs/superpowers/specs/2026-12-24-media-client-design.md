# Media client design

Status: approved 2026-12-24; then changed from closed to open source at the owner's request (sections 1, 2, 12, 13). Companion: [UI/UX breakdown](2026-12-24-ui-ux-breakdown.md).

Items marked **[call]** were not decided by the owner. They are proposals and can be changed.

## 1. Intent

A Windows media client that speaks the Stremio addon protocol. It ships empty, runs many user-installed addons at once, and cuts the time from pressing Play to the first video frame. The owner's complaint about Stremio is that wait.

**Goals**
- Full addon support, including configured debrid addons, HTTPS links and torrents.
- Measurably faster starts than Stremio on the same PC, link and network.
- Core logic that knows nothing about the UI, so a new design can replace the template.
- Public, open-source release.

**Not in v1:** accounts, cloud sync, downloads, casting, TV programme guide, Mac/Linux builds.

**Failure even if it works**
- Bundled or suggested addons, scrapers, or debrid prompts.
- Automatic choices the user cannot see or override.
- Addon links, which often contain debrid keys, leaking into logs or exports.
- Replacing the UI requiring changes to the core.

## 2. Decisions

| Topic | Decision |
|---|---|
| Platform | Windows 10/11 first; core stays portable |
| Stack | Tauri: Rust core, web UI, libmpv |
| Torrents | Bundled engine, as Stremio does |
| Play | Best quality that starts fast, plus a quality menu |
| Preparation | Fetch sources when a title opens; test only the top link |
| Extras | Library/watchlist, source filters, addon profiles |
| Basics | Resume, next episode, track choice, source switching, startup timing |
| Audience | Public, open source, GPL-3.0-or-later **[call]** |

## 3. Approaches considered

| Approach | For | Against |
|---|---|---|
| **Tauri (picked)** | Small app, fast concurrent core, future design is HTML/CSS | Rust; layering UI over video needs early proof |
| Electron | One language, HTML/CSS design | Ships a browser; still needs custom mpv work |
| C#/.NET | Strong Windows tooling | Design must be rebuilt in XAML; new screens for other systems |

## 4. Architecture

```text
apps/desktop/ui        Template web UI. Replaceable. Imports only packages/client.
packages/client        Typed commands, events and a mock backend for design work.
------------------------------ Tauri IPC boundary ------------------------------
apps/desktop/src-tauri Window, IPC adapter, updater. No business rules.
crates/core            Sessions and orchestration. No Tauri dependency.
  addon-protocol       URL handling, manifest/response parsing, HTTP transport
  addon-registry       Installed addons, profiles, priorities, meta pin
  stream-router        Parallel requests, timeouts, early exit
  stream-ranking       Text parsing, filters, scoring (pure functions)
  playback             Probing, startup watchdog, fallback, next episode
  player-mpv           libmpv bindings and window (implements Player)
  torrent-engine       librqbit adapter (implements TorrentSource)
  storage              SQLite, secret encryption
```

`Player`, `TorrentSource`, `Clock` and `HttpTransport` are traits, so routing, ranking and fallback run in tests with fakes. TypeScript types are generated from the Rust types; they are never written twice.

**Rules of the boundary**
- UI sends commands and renders snapshots. It never calls addons, scores streams or controls mpv directly.
- Every session event carries `sessionId` and an increasing `revision`. The UI drops events for old sessions or older revisions, and can request a full snapshot at any time.
- Addon URLs reach the UI only in redacted form (`https://host/…/manifest.json`).

## 5. Addon support

### Installing
1. Input starting with `{` is JSON. `stremio://` becomes `https://`. A bare `https://` base gets `/manifest.json`.
2. Plain `http://` is accepted only for localhost, private-network addresses and names that exist only at home (without a dot, or ending in `.local`, `.lan`, `.home.arpa` or `.internal`), with a warning. **[call]**
3. Fetch (5 s, 2 MB cap), validate, then show name, host, resources, and the `adult`/`p2p` flags. Nothing is saved until the user confirms.
4. `configurationRequired` shows Configure instead of Install. It opens the addon's `/configure` page in the user's browser. The app registers as a `stremio://` handler **only if the user opts in**; otherwise they paste the link.

This is how debrid works: the user configures it on the addon's own page and the addon returns HTTPS links. The app has no debrid-specific code.

An installation is identified by its full URL, not its manifest `id`, so one addon can be installed twice with different settings.

**Pasted JSON [call].** A manifest alone has no address to query, so it is rejected with that explanation unless it contains `transportUrl`. A self-contained snippet is accepted in this form:

```json
{ "manifest": { }, "responses": { "/catalog/movie/top.json": { "metas": [] } } }
```

### Resources

| Resource | Behaviour |
|---|---|
| `catalog` | Home rows, discovery, search; `search`, `genre`, `skip`; catalogs with other required extras are offered only when those can be supplied |
| `meta` | Pinned addon first if its `types` and `idPrefixes` match; otherwise, or on failure, other matching addons in priority order |
| `stream` | All matching enabled addons in parallel; `video.streams` in the meta is exclusive, per protocol |
| `subtitles` | All matching addons in parallel, passing `videoHash`, `videoSize`, `filename` when known; never delays playback |
| `addon_catalog` | Shown only inside the addon that supplies it; each entry goes through normal install |
| `player`, `library` | Send watch activity to the addon. Off by default, switched on per addon |

Matching follows the protocol: a resource object's `types`/`idPrefixes` override the manifest's, and no `idPrefixes` means all IDs. Unknown fields are ignored. One malformed item is skipped without discarding the response. HTTP cache headers are respected.

### Stream types

| Type | v1 |
|---|---|
| `url` (HTTP/HTTPS, incl. debrid) | mpv, with `proxyHeaders` applied to that file only |
| `infoHash` | Bundled engine; `fileIdx`, else the largest video file; `sources` used for trackers/DHT |
| `ytId` | YouTube's official embedded player, else open in browser. No extraction tool is bundled **[call]** |
| `externalUrl` | Opens in the browser after a click; never auto-picked |
| `nzbUrl`, rar/zip/7z/tar/tgz | Listed as unsupported with a reason **[call]** |
| `ftp`, `rtmp` links | Listed as unsupported **[call]** |

Legacy v1/v2 and IPFS addon transports are out of v1 **[call]**.

## 6. Parallel routing

Opening a title starts a **stream session** for its video. For a series this is the resume episode, else the next unwatched, else the first; choosing another episode replaces the session.

1. All matching addons are requested at once. Primary times out at 3 s, Backup at 5 s (adjustable per addon, 3–5 s).
2. Each response is parsed, filtered, scored and sent to the UI as it arrives.
3. **Early exit:** outstanding Backup requests are cancelled once Primary addons have supplied three playable candidates at the target quality, at least one with a good start estimate. Primary addons always run to completion or timeout.
4. Cancelled addons show as `skipped`, with **Load remaining sources** to run them.
5. A timeout, HTTP error or bad response affects only that addon.
6. Leaving the page cancels its requests. Results are reused for 2 minutes, or less if cache headers say so.

Identical links are merged and list every addon that supplied them. Duplicate torrents match on `infoHash` + `fileIdx`. Hovering does not fetch.

## 7. Choosing a source

The protocol has no fields for resolution, seeders or "cached". The parser reads them from `name`, `title`, `description` and `filename`, using a tested rules table. Every parsed value is either known or **unknown**; unknown is never treated as a pass or presented as fact.

**Filters:** resolution range, file size, minimum/maximum bitrate, languages, HDR, codecs, blocked release types (CAM, TS and similar), blocked words, torrents on/off. Items with an unknown value stay but rank lower. Filtered items are counted and can be revealed.

**Ranking, in order**
1. Remove unplayable and filtered items.
2. Prefer items with a start estimate within 2.5 s.
3. Prefer the highest resolution up to the user's target. In Auto the ceiling is the display's resolution.
4. Break ties by quality sanity, language match, addon tier, then stable order.

**Start estimate** starts from: probe result; recent first-frame times for that addon and host; a "cached" label; seeders for torrents. Measured data outranks labels.

**Quality sanity** avoids the bad-4K problem. Bitrate is file size ÷ runtime. Implausibly low bitrate for the resolution (initially under 8 Mbps for 4K, 2 Mbps for 1080p) or bitrate above 70% of measured throughput loses to a sound lower-resolution source.

**Quality menu:** Auto, 4K, 1440p, 1080p, 720p, lower. Options with no source are disabled and show why. A choice during playback picks the best source at that quality and resumes at the same position. The old source keeps playing until the new link passes its probe. The default is saved; a mid-playback choice applies to that title only.

Every pick exposes short reasons, such as "1080p · fast on this host · 4K looked low quality".

## 8. Fast start and fallback

**Before Play**
- mpv is created at app launch, not on Play.
- After a title has been open 400 ms and a leading candidate exists, that one link gets a `GET` with `Range: bytes=0-1024`: 2 s limit, up to 5 redirects, body dropped if the server ignores the range. A new leader may trigger at most one more probe per session.
- `GET` is used because `HEAD` often behaves differently. Torrents are never started before Play.
- The resolved address is reused for 2 minutes. If it fails, the original is tried once.
- Probing can be turned off globally or per addon.

**On Play**
- Start the leader at once if one is acceptable. Otherwise wait up to 1.5 s for one, then take the best available. If nothing has arrived, keep waiting until every addon settles.

**If it fails before the first frame**
- An error moves on immediately; no first frame moves on after 6 s (HTTP) or 20 s (torrent).
- At 3 s without a first frame, the next candidate is probed so it is ready.
- Up to four candidates are tried, then the source list opens with a reason beside each failure.
- An explicitly chosen source is not silently replaced: the app offers the next one instead. **[call]**
- **Placeholder clips:** some debrid addons return a short "downloading" video for uncached files. If duration is under 3 minutes when the title should run over 15, it counts as a failure.

**If it fails during playback**, retry the same link once, then the next candidate, at the same position.

**Next episode:** with 5 minutes left, fetch its sources, preferring the same `bingeGroup`, then the same quality and addon. Probe the leader at 60 seconds left. A cancellable countdown precedes autoplay.

### Timing
Each start records: Play pressed → source chosen → `loadfile` sent → file opened → first frame, plus addon times and fallbacks. It stays on the PC.

**Targets [call]**, using a local test server with 100 ms latency and 50 Mbps:

| Measure | Target |
|---|---|
| App overhead, Play to `loadfile`, prepared title | 95% under 100 ms |
| First frame, prepared direct link | median under 1 s |
| First source visible after an addon replies | under 50 ms |

Before release, run 30 starts against Stremio with the same PC, addon and links.

## 9. Player

Baseline options, checked against mpv's manual and to be checked again with the bundled build:

```text
cache=yes               cache-pause-initial=no     cache-pause-wait=1
demuxer-max-bytes=150MiB demuxer-max-back-bytes=50MiB
hwdec=auto-safe         network-timeout=10         ytdl=no
config=no               load-scripts=no
```

`cache-secs` stays at its default because the byte limit governs. Reducing `demuxer-lavf-probesize` and `demuxer-lavf-analyzeduration` can speed starts but may miss tracks, so it needs benchmark evidence first.

mpv renders into its own native child window, with a transparent WebView2 above it. This is the main technical risk: resizing, fullscreen, HDR and multiple monitors must work. **It is tested before anything else is built.** If it fails, the controls move to a separate transparent top-level window tied to the player; the core is unaffected.

## 10. Torrents

- **Engine:** `librqbit`, in-process, loaded on first use. It serves mpv from `127.0.0.1` on a random port with an unguessable path.
- **First play:** a one-time notice says torrents upload to others and expose the user's IP address. Declining hides torrents. **[call]**
- Auto-pick skips torrents until that notice is accepted.
- Settings: on/off, upload limit, cache size (default 10 GB). Seeding stops when playback ends. Router port mapping is off.
- The app adds no tracker list and offers no torrent search.

## 11. Storage and privacy

SQLite in the user's app-data folder: `addons`, `profiles`, `profile_addons`, `library`, `watch_state`, `settings`, `host_stats`, `start_timings`, `response_cache`.

- Addon URLs are encrypted with Windows DPAPI. Logs show only the host.
- Profiles hold addon choices, tiers, meta pin and filters. Library and watch history are shared across profiles. **[call]**
- Export asks whether to include private addon links, defaulting to no. Without them, the import lists what must be added again.
- A title counts as watched at 90%.
- No analytics or automatic crash upload.

**Security:** addon data is untrusted. It is rendered as text, never HTML. Response sizes are capped. Only `http`/`https` reach mpv, passed as arguments, never as option strings. The web UI has a strict content policy and a minimal command list.

## 12. Licences and legal

The app is licensed **GPL-3.0-or-later [call]**. That matches the media components it builds on, and anyone distributing a changed version must share their source. A permissive licence such as MIT would allow closed forks, but would rule out the GPL parts below.

| Component | Licence | Consequence |
|---|---|---|
| libmpv + FFmpeg | GPL or LGPL, by build | Either works. The Windows build is one `libmpv-2.dll` with FFmpeg inside; publish the matching source with each release |
| `libmpv2` Rust crate | LGPL-2.1 | Usable; no need to write bindings |
| `librqbit` | Apache-2.0 | Compatible with GPLv3 |
| `stremio-shell-ng` | GPL-3.0 | Code may be reused with attribution; the combined work is then GPL-3.0 |
| Stremio addon SDK, `stremio-core` | MIT | Reuse allowed with notices |

- The project builds libmpv itself, because ready-made builds do not say exactly what is inside. Every source is pinned by SHA-256 in `third-party/mpv/sources.txt`, and the same sources are published with each release.
- CI checks dependency licences.
- Use an original name and logo. "Compatible with Stremio addons" is a description, not a brand.
- Matching Stremio's structure does not guarantee the same legal position. Being open source does not settle it either: bundled torrents, codec patents and local law need a lawyer's review before public release. This document is not legal advice.

## 13. Release

Installer for one user, WebView2 check, signed updates with user approval, third-party notices page. Updates are hosted on GitHub Releases. The first release has no code-signing certificate, so Windows warns about an unknown publisher; avoiding that needs one, bought or from a programme for open-source projects. Updates are signed with a key of the project's own either way. Workflows only make drafts, and the owner publishes. The repository also gets a README, contribution guide, and issue templates that ask people not to post private addon links.

## 14. Testing

- **Unit:** URL handling, protocol matching, stream-text parsing, ranking, filters.
- **Simulated time:** timeouts, early exit, cancellation, fallback, stale events.
- **Integration:** local addons that are fast, slow, broken, malformed or redirecting. Media is openly licensed (Blender films).
- **Boundary check:** UI builds and runs with the mock backend alone; `crates/core` builds without Tauri.
- **Real Windows PC:** video layering, hardware decoding, HDR, AC3/DTS, ASS subtitles, timing. The cloud environment can build and test the core but not this.

## 15. Build order

1. Windows proof: UI over mpv, resize, fullscreen, first-frame timing
2. Protocol and addon registry
3. Router, ranking and filters
4. Playback, probing and fallback
5. Template UI: home, search, detail, player
6. Library, resume, next episode, subtitles
7. Torrent engine
8. Profiles, export, settings
9. Benchmarks, licences, installer, updates

The builder decides internal module layout, SQL detail, UI framework, and weights within the ranking order above.
