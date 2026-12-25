# UI/UX architecture breakdown

For whoever designs the final interface. It lists what the app can show and do. Layout, style and wording are open; the template UI is disposable. Behaviour is defined in the [design](2026-12-24-media-client-design.md).

## 1. Map

```text
Home ----> Discover ----\
  \------> Search -------+--> Title detail --> Player
  \------> Library -----/        (sources)    (overlay)
Addons --> Install / Addon detail / Profiles
Settings
```

App-wide: active profile, offline notice, update bar (not in the player), dialogs.

**Shared rules**
- Data arrives in pieces. New sources must not move the item under the pointer or keyboard focus.
- Any field marked `?` can be missing. Unknown is not the same as "no".
- Posters come in three shapes: `poster` (1:0.675), `square`, `landscape` (1.77:1).
- Everything must work by keyboard, with visible focus and screen-reader labels.
- Addon text is untrusted plain text and may contain emoji, line breaks and very long lines.

## 2. Screens

### Home
- **Data:** Continue Watching (`WatchItem[]`); catalog rows (`addonName`, `catalogName`, `type`, `items[]`, `status`).
- **Actions:** open title, resume, remove from Continue Watching, see all, retry row.

| State | Show |
|---|---|
| No addons | App ships empty; explain that a catalog/details addon is needed; Install Addon. Suggest no addons |
| Stream addons only | Explain that nothing supplies titles to browse |
| Loading | Placeholder per row; finished rows appear at once |
| Row failed | Error and retry in that row only |
| Row empty | Hide the row |
| Offline | Saved library remains; catalogs unavailable |

### Discover
- **Data:** types, catalogs, genres (`options`), items, `hasMore`.
- **Actions:** change type/catalog/genre, load more, open title.
- **States:** no catalogs, loading, loading more, end, empty, error.

### Search
- **Data:** query; **In your lists** (`ListResults`), titles from the addons' lists that the app keeps; result groups by addon catalog, each with status.
- **Actions:** type, clear, open title, retry group.
- Titles from the lists follow every letter, from two letters on, and work offline. Addons are asked when typing pauses for 400 ms. A title in the lists is not repeated in a group.

| State | Show |
|---|---|
| Nothing or one letter typed | What to type |
| No addon with lists or a search | Install Addon |
| Lists being read for the first time | Results so far; more titles will appear |
| Addons still answering | Titles from the lists; how many addons are awaited |
| Some addons failed | Error and retry in that group only |
| All failed, nothing in the lists | Say so; retry each |
| No results | Name the text |

### Library
- **Data:** `LibraryItem[]`, progress, next unwatched episode, counts.
- **Actions:** filter (watchlist, in progress, watched), filter type, sort (recent, name, added), remove, mark watched/unwatched, resume.
- **States:** empty, filter has no matches, supplying addon removed (keep saved title and poster).

### Title detail
- **Data:** `Meta`; seasons and episodes; `WatchState?`; library status; stream session.
- **Actions:** Play, choose quality, choose episode/season, add/remove library, mark episode/season/title watched, open trailer or link.

| State | Show |
|---|---|
| Loading details | Preview data already known from the poster |
| Details failed | Retry; use preview data; sources may still work |
| Known only from a list (`fromList`) | What the list says, and that no addon has details |
| The same, but an addon could not be asked now (`incomplete`) | What the list says; details could not be loaded; retry |
| Episode unreleased | Release date |
| No date | "Date unknown" |
| No episodes | Treat as a single video |

**Play button:** `finding` → `ready` (quality and reason) → `starting`; or `unavailable` (with reason). It can be pressed while `finding`.

#### Source list (part of detail; also opens in the player)
- **Data:** ranked `StreamItem[]`, `AddonProgress[]`, `hiddenCount`, `pickedStreamId?`.
- **Actions:** play this source, test this source, show hidden, load remaining sources, retry addon, sort (recommended, quality, size, addon), filter by addon, copy diagnostics without private links.

| State | Show |
|---|---|
| No stream addons | Install Addon |
| None support this title | Say so; differs from "no results" |
| Streaming in | Results so far, plus each addon's progress |
| Partial timeout | Results plus which addons timed out |
| Early exit | "Enough good sources found" plus Load remaining |
| All hidden by filters | Count, show hidden, edit filters |
| All returned nothing | No sources found |
| All failed | Reason per addon; retry |

**Each source that is a link or torrent has one of six states**, tested in the same way. The app tests up to two links and two torrents by itself, and **Test** asks for any other.

| `status` | Meaning | Test |
|---|---|---|
| `notTested` | Not tried. Torrents stay so until the user accepted them | Yes; for a torrent, the notice comes first |
| `testing` | Runs, for at most 2 s (link) or 4 s (torrent) | Busy |
| `fast` | Expected to start within 2.5 s | Again |
| `slow` | Works, but takes longer, or fewer than 5 people have the torrent | Again |
| `noAnswer` | Nothing came within the limit. It may still play | Again |
| `dead` | Does not work | Again |

A tested torrent also says how many people have it (`peers`). The result of a test asked for by hand is read out.

### Player overlay
- **Data:** `PlayerSnapshot`; title/episode; tracks; quality options; next episode.
- **Actions:** play/pause, seek, ±10 s, volume, mute, speed, fullscreen, choose audio/subtitle, subtitle delay/size, load subtitle file, choose quality, choose source, next/previous episode, show timing, stop.

| State | Show |
|---|---|
| Choosing / opening | Title art; Cancel |
| Trying another | "Trying another source" (attempt n of 4) |
| Torrent connecting | Peers, speed, buffered amount |
| Playing | Controls hide after inactivity |
| Buffering | Indicator with percent, or without one while a jump waits for longer than half a second; keep the current frame |
| Switching quality/source | Old video continues until the new link is checked |
| Reconnecting | Position retained. Also when nothing arrived for 15 s, except while paused |
| Another source took over | Which one failed and why, in the source list; position retained |
| Your chosen source failed | Try next, back to sources |
| All failed | Reason per source; back to sources |
| Next episode soon | Countdown, Play now, Cancel |
| Ended | Next episode or return |
| YouTube source | YouTube's own controls; no custom track, quality or subtitle controls |

Dark, bright and moving video will all appear behind the overlay. Controls must stay readable without relying on background blur, which may not work over native video.

### Addons
- **Data:** `AddonItem[]` for the active profile; pinned details addon.
- **Actions:** install, enable/disable, set Primary/Backup, reorder, pin for details, configure, refresh, remove (confirm).
- **States:** none installed, checking, unreachable, update changed its permissions, needs configuration.

**Install dialog:** one box accepting `https://`, `stremio://` or JSON.

| State | Show |
|---|---|
| Checking | Cancel |
| Invalid | Specific reason: bad address, unreachable, not a manifest, bad JSON, manifest has no address |
| Needs configuration | Open its configuration page, then paste the resulting link |
| Ready | Name, host, version, description, resources, types, warnings (`adult`, `p2p`, not encrypted) |
| Already installed | Open existing |
| Installed | Done, or install another |

**Addon detail:** adds timeout (3–5 s), allow link testing, share playback activity (off), share library activity (off), recent reply times, and any addon list it supplies.

### Profiles
- **Data:** name, addon count, active flag.
- **Actions:** create, duplicate, rename, switch, delete, export, import.
- **States:** only profile (cannot delete), export warning about private links, import preview, import missing links, invalid file. Switching while playing applies to the next title.

### Settings

| Group | Controls |
|---|---|
| Playback | Default quality, autoplay next, link testing, hardware decoding |
| Languages | Audio order, subtitle order, subtitle size and style |
| Source filters | Resolution, size, bitrate, language, HDR, codecs, release types, blocked words |
| Torrents | On/off, upload limit, disk limit, proxy, whether the app is connected |
| Privacy | Clear history, clear timings, delete all data |
| Diagnostics | Recent start timings, export redacted log |
| Updates | Versions (app, player, torrent engine), last check, state, main button, notes, daily check on/off |
| About | Licences, source code |

Filters belong to the active profile; label them so.

**Proxy for torrents** (`TorrentState`). Fields: address, port (1–65535, usually 1080), name?, password?. The saved password never reaches the interface; `hasPassword` says that there is one, and an empty field keeps it. Saving also tests.

| `proxy` | Show | Actions |
|---|---|---|
| `off` | Torrents use the user's own connection | Set up |
| `notTested` | Where it goes; not tested since the start | Change, Test, Remove |
| `checking` | Testing | |
| `works` | It works | Change, Test, Remove |
| `fails` | No answer, or name and password refused. Torrents wait, and never go around it | Change, Test, Remove |
| Set, but `proxyHost` is `null` | The saved one could not be read; torrents wait | Set up, Remove |

`engine` is `off`, `starting` or `running`.

**Updates** (`UpdateState`). One main button leads through it. The bar shows the same outside the player unless `hidden`. The app never restarts by itself.

| `status` | Show | Main button |
|---|---|---|
| `idle` | Not looked since the start | Check for updates |
| `checking` | Busy | |
| `upToDate` | This is the newest version | Check for updates |
| `available` | Version, notes?, What's new | Download |
| `downloading` | Progress; `null` means unknown size | |
| `ready` | Downloaded and verified | Restart and install. If something plays: it stops, and its place is saved |
| `installing` | The app closes and starts again | |
| `error` | `message` says what to do | Try again: the download if a newer version is known, else the check |
| `unsupported` | This copy cannot update itself | None |

**Later** hides the bar (`hidden`), not the section. A check by itself that fails is `hidden`.

### Dialogs
- **First torrent, played or tested, and choosing On in Settings:** uploads to others, exposes IP address, also when a title is only opened; Accept or Keep torrents off.
- **Proxy for torrents**, **What's new**: see Settings.
- **External link:** shows destination before opening.
- **Remove addon / delete profile / clear data:** says exactly what is lost.

## 3. Data

`packages/client/src/generated/api.ts` has the exact types, made from the app itself. This is an overview.

```ts
type LoadStatus = "idle" | "loading" | "ready" | "empty" | "error";

type MetaPreview = {
  id: string; type: string; name: string; poster?: string;
  posterShape: "poster" | "square" | "landscape";
  releaseInfo?: string; imdbRating?: string; genres: string[]; description?: string;
};

type Meta = MetaPreview & {
  background?: string; logo?: string; runtime?: string;
  cast: string[]; directors: string[]; country?: string; language?: string; awards?: string;
  links: { name: string; category: string; url: string }[];
  trailers: { youtubeId: string }[];
  videos: Video[]; sourceAddonId: string;
};

type Video = {
  id: string; title: string; season?: number; episode?: number;
  released?: string; thumbnail?: string; overview?: string; watch?: WatchState;
};

type WatchState = { positionMs: number; durationMs?: number; watched: boolean; updatedAt: string };
type WatchItem = { meta: MetaPreview; videoId: string; label?: string; watch: WatchState };
type LibraryItem = { meta: MetaPreview; addedAt: string; watch?: WatchState; nextVideoId?: string };

type AddonItem = {
  installId: string; name: string; version: string; description: string; logo?: string;
  displayUrl: string;                 // redacted
  resources: string[]; types: string[];
  enabled: boolean; tier: "primary" | "backup"; order: number;
  pinnedForMeta: boolean; configurable: boolean;
  warnings: ("adult" | "p2p" | "insecure")[];
  health: "ok" | "unreachable" | "needsConfiguration" | "changed";
  timeoutMs: number; allowProbe: boolean;
  sharePlayback: boolean; shareLibrary: boolean; medianReplyMs?: number;
};

type AddonProgress = {
  installId: string; name: string;
  status: "waiting" | "done" | "empty" | "timeout" | "error" | "skipped" | "unsupported";
  count: number; elapsedMs?: number; message?: string;
};

type StreamItem = {
  streamId: string; addonNames: string[];
  kind: "direct" | "torrent" | "youtube" | "external" | "unsupported";
  name?: string; description?: string; filename?: string;
  resolution?: 2160 | 1440 | 1080 | 720 | 576 | 480;
  hdr?: string; videoCodec?: string; audio?: string; languages: string[];
  sizeBytes?: number; bitrateMbps?: number; seeders?: number; labelledCached?: boolean;
  status: "notTested" | "testing" | "fast" | "slow" | "noAnswer" | "dead";
  peers?: number; firstPieceMs?: number;                       // of a tested torrent
  reasons: string[]; hiddenBy?: string; unsupportedReason?: string; failure?: string;
};

type StreamSession = {
  sessionId: string; revision: number; videoId: string;
  phase: "fetching" | "enough" | "complete";
  addons: AddonProgress[]; streams: StreamItem[]; hiddenCount: number; pickedStreamId?: string;
};

type Quality = "auto" | 2160 | 1440 | 1080 | 720 | "lower";

type PlayerSnapshot = {
  sessionId: string; revision: number;
  phase: "idle" | "choosing" | "opening" | "fallback" | "playing" | "paused"
       | "buffering" | "switching" | "reconnecting" | "failed" | "ended";
  streamId?: string; attempt: number; maxAttempts: number;
  positionMs: number; durationMs?: number; bufferedMs: number; bufferingPercent?: number;
  volume: number; muted: boolean; speed: number; fullscreen: boolean;
  quality: Quality;
  qualities: { value: Quality; available: boolean; reason?: string }[];
  audioTracks: Track[]; subtitleTracks: Track[];
  torrent?: { peers: number; downloadBps: number; uploadBps: number };
  next?: { videoId: string; label: string; startsInMs?: number };
  error?: AppError;
};

type ListResults = { state: "empty" | "reading" | "ready"; items: MetaPreview[] };

type TorrentState = {
  engine: "off" | "starting" | "running";
  proxy: "off" | "notTested" | "checking" | "works" | "fails";
  proxyHost?: string; proxyPort?: number; proxyUser?: string; hasPassword: boolean;
};

type UpdateState = {
  status: "idle" | "checking" | "upToDate" | "available" | "downloading" | "ready"
        | "installing" | "error" | "unsupported";
  currentVersion: string; latestVersion?: string; downloadPercent?: number;
  lastCheckedMs?: number; notes?: string; message?: string; hidden: boolean;
};

type About = { version: string; playerVersion: string; torrentEngineVersion: string };

type Track = { id: string; label: string; language?: string; selected: boolean; source: string };
type StartTiming = {
  chosenMs: number; loadSentMs: number; openedMs?: number; firstFrameMs?: number; attempts: number;
};                                    // measured from pressing Play
type AppError = { code: string; message: string; retryable: boolean };
```

## 4. Commands

| Area | Commands |
|---|---|
| Browse | `getHome`, `getCatalog`, `search`, `searchLists(text)`, `getMeta`, `retryRequest` |
| Sources | `openStreamSession`, `loadRemaining`, `retryAddon`, `testSource(sessionId, streamId)`, `closeStreamSession` |
| Playback | `playBest(sessionId, quality?)`, `playStream(sessionId, streamId)`, `setQuality`, `cancelStart`, `stop` |
| Player | `setPaused`, `seek`, `setVolume`, `setMuted`, `setSpeed`, `setFullscreen`, `selectAudio`, `selectSubtitle`, `setSubtitleDelay`, `addSubtitleFile`, `playNext`, `playPrevious`, `cancelNext`, `getStartTiming` |
| Addons | `inspectAddon`, `installAddon`, `updateAddon`, `reorderAddons`, `pinMetaAddon`, `openConfiguration`, `refreshAddon`, `removeAddon` |
| Library | `getLibrary`, `setInLibrary`, `setWatched`, `removeFromContinue` |
| Profiles | `listProfiles`, `createProfile`, `duplicateProfile`, `renameProfile`, `switchProfile`, `deleteProfile`, `exportProfile`, `inspectImport`, `importProfile` |
| Settings | `getSettings`, `updateSettings`, `answerTorrentNotice`, `setTorrentProxy`, `testTorrentProxy`, `removeTorrentProxy`, `clearHistory`, `clearTimings`, `deleteAllData`, `exportLog` |
| App | `getSnapshot`, `openExternal`, `checkForUpdate`, `downloadUpdate`, `installUpdate`, `dismissUpdate`, `openLink({type: "releasePage"})` |

Commands return data or an `AppError`.

## 5. Events

| Event | Carries |
|---|---|
| `catalogRowChanged` | One row |
| `searchGroupChanged` | Query ID and one group |
| `streamSessionChanged` | `StreamSession` |
| `playerChanged` | `PlayerSnapshot`; position at most four times a second |
| `addonsChanged`, `libraryChanged`, `profilesChanged`, `settingsChanged` | Updated data |
| `listsChanged` | Nothing: search the lists again, at most once a second |
| `torrentNoticeRequired` | Waiting stream |
| `torrentStateChanged` | `TorrentState` |
| `updateChanged` | `UpdateState` |
| `connectivityChanged` | Status |

## 6. Design handoff

A final design should cover every state table above, at 1280×720, 1920×1080 and 3840×2160, plus a narrow 960×600 window. The mock backend will include a switch for each state, so the new UI can be built without addons or video.
