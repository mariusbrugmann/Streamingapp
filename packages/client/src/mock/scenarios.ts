import type {
  RecentStart, Settings, AddonItem, AddonStatus, CatalogInfo, ListsState, LoadStatus, Meta, MissingItem, MetaPreview, PlayerPhase, PlayerSnapshot,
  Filters, StreamItem, StreamPhase, TorrentSettings, TorrentState, Track, UpdateState,
} from "../generated/api.ts";
import { ADDONS, ALL_TITLES, CATALOGS, SOURCES, addon, series, stream, title, titles } from "./data.ts";
import type { Saved } from "./shelf.ts";

/** What one catalog answers. Without an outcome it never does. */
export type RowPlan = {
  afterMs: number;
  items?: MetaPreview[];
  error?: string;
};

/** What one addon answers when asked for sources. */
export type SourcePlan = {
  installId: string;
  name: string;
  afterMs: number;
  /** `waiting` never ends. */
  status: AddonStatus;
  streams?: StreamItem[];
  message?: string;
  /** The name of a source that another addon also has. */
  also?: string;
};

export type MockProfile = {
  name: string;
  addons: AddonItem[];
  filters?: Partial<Filters>;
  missing?: MissingItem[];
};

export type Scenario = {
  about: string;
  /** Every command fails with this. */
  startError?: string;
  /** Where in the interface to see it. */
  route: string;
  addons?: AddonItem[];
  catalogs?: CatalogInfo[];
  /** One entry per catalog, for the home page and for search. */
  plans?: RowPlan[];
  /** How Discover's list answers. */
  discover?: "endless" | "never" | "stuckOnMore" | "empty" | "error" | "ends";
  /** An `error` goes away when tried again; `gone` does not. */
  meta?: "never" | "error" | "gone" | "fromList" | "incomplete";
  /** What the app has read of the addons' lists. Otherwise everything. */
  lists?: {
    titles: MetaPreview[];
    state?: ListsState;
    later?: { afterMs: number; titles: MetaPreview[] };
    answersAfterMs?: (text: string) => number;
  };
  /** The title's own text, when it matters. */
  title?: MetaPreview;
  /** On the website: without ratings, which name a real site, and without warnings about addons. */
  shown?: true;
  /** Trailers, and pages about the title. */
  more?: Pick<Meta, "trailers" | "links">;
  asked?: SourcePlan[];
  player?: Partial<PlayerSnapshot>;
  /** Titles in the library or watched before. */
  saved?: () => Saved[];
  filters?: Partial<Filters>;
  torrents?: Partial<TorrentSettings>;
  network?: Partial<TorrentState>;
  /** The active one has `addons`. */
  profiles?: MockProfile[];
  /** Said to every profile file. */
  refuseImport?: string;
  /** Newest first. */
  starts?: RecentStart[];
  /** Opened in the browser. */
  receivedLink?: string;
  settings?: Partial<Settings>;
  noticesMissing?: true;
  /** The newest version of the app. `fails` is said to the first download. */
  newVersion?: { version: string; notes: string; fails?: string };
  /** What is known about new versions at the start. */
  update?: Partial<UpdateState>;
  /** Said to every change of the settings. */
  refuse?: string;

  /** What the state must become, for tests. */
  rows?: { page: "home" | "search"; statuses: LoadStatus[] };
  sources?: { phase: StreamPhase; addons: AddonStatus[] };
  phase?: PlayerPhase;
  /** The number of the film that plays then, instead of a series. */
  film?: number;
};

const MOVIE = "/title/movie/m1";
const SERIES = "/title/series/s2";
const SEARCH = "/search/harbour";
const streamsOnly = ADDONS.slice(1);
const shown = (from: number, afterMs = 100): RowPlan => ({ afterMs, items: titles(from, 12) });
const failed: RowPlan = { afterMs: 300, error: "The addon could not be reached." };
const empty: RowPlan = { afterMs: 100, items: [] };
const never: RowPlan = { afterMs: Infinity };

const NEW_VERSION = {
  version: "0.2.0", notes: "Films start faster.\n\n<b>Fixed</b>: subtitles stay after a jump.",
};

export const NORMAL_ROWS: RowPlan[] = [
  shown(0),
  { afterMs: 700, items: titles(12, 12) },
  { afterMs: 300, items: [2, 5, 8, 11, 14].map(series) },
  { afterMs: 1100, items: titles(30, 12, "landscape") },
];

export function ask(
  installId: string, status: AddonStatus, streams: StreamItem[] = [], change: Partial<SourcePlan> = {},
): SourcePlan {
  const name = ADDONS.find((a) => a.installId === installId)?.name ?? installId;
  return { installId, name, afterMs: installId === "quick" ? 200 : 900, status, streams, ...change };
}

export const NORMAL_SOURCES = (): SourcePlan[] => [
  ask("quick", "done", SOURCES.quick()),
  { ...ask("slow", "done", SOURCES.slow()), also: "1080p" },
];

const late = { message: "The addon did not reply in time." };
const broken = { message: "The addon replied with error 500." };

const ODD = {
  ...title(1),
  name: `<img src=x onerror="window.hacked=true"> <b>Bold</b> 🎬👨‍👩‍👧 مدينة الملح`,
  description: `${"Unbreakable".repeat(40)}\n<script>window.hacked=true</script>\nשלום עולם`,
};

/** What is known about the start while a video is opened again. */
export const REOPENING = {
  chosenMs: 0, loadSentMs: 1, openedMs: null, firstFrameMs: null, attempts: 1,
};

const HOUR_MS = 3_600_000;
const FILM_MS = 6_720_000;
let hours = 0;
/** Each is a little older than the one before it. */
const past = () => Date.now() - ++hours * HOUR_MS;
const saved = (meta: MetaPreview, watch: Saved["watch"] = {}, added = true): Saved => ({
  meta, watch, hidden: false, addedAt: added ? past() : null,
});
const left = (positionMs: number) => ({
  positionMs, durationMs: FILM_MS, watched: false, updatedAt: past(),
});
const seen = () => ({ positionMs: 0, durationMs: FILM_MS, watched: true, updatedAt: past() });
const seasonOne = () => Object.fromEntries(
  Array.from({ length: 8 }, (_, n) => [`e1-${8 - n}`, seen()]));
const seasonTwo = () => Object.fromEntries(
  // The last one has no date, and counts as released.
  [7, 5, 4, 3, 2, 1].map((n) => [`e2-${n}`, seen()]));

const SAVED = (): Saved[] => [
  saved(title(1), { m1: left(2_592_000) }),
  saved(series(2), { "e1-3": left(6_000_000), "e1-2": seen(), "e1-1": seen() }),
  saved(title(7), { m7: left(4_000_000) }, false),
  saved(title(3)),
  saved(series(5), { ...seasonTwo(), ...seasonOne() }),
  saved(title(4), { m4: seen() }),
  saved(series(8)),
  saved({ ...title(9), poster: null, name: "Een Titel Met Een Buitengewoon Lange Naam" }),
];

const LANGUAGES: [string, string][] = [
  ["ara", "Arabic"], ["dan", "Danish"], ["nld", "Dutch"], ["fin", "Finnish"], ["fra", "French"],
  ["heb", "Hebrew"], ["ita", "Italian"], ["pol", "Polish"], ["spa", "Spanish"], ["swe", "Swedish"],
];

/** Two in the video and 300 from addons. */
const SUBTITLES: Track[] = [
  { id: "file-1", label: "English", language: "eng", selected: false, source: "file", state: "ready" },
  { id: "file-2", label: "Deutsch", language: "ger", selected: true, source: "file", state: "ready" },
  ...LANGUAGES.flatMap(([language, name], at): Track[] => Array.from({ length: 30 }, (_, n) => {
    const broken = n === 9;
    return {
      id: `offer-${at * 30 + n}`, label: `${name} ${broken ? "broken" : n + 1}`, language,
      selected: false, source: n % 2 ? "Line by Line" : "Caption Corner",
      state: language === "dan" && broken ? "failed"
        : language === "dan" && n === 0 ? "loading" : "ready",
    };
  })),
];

const about = "Invented for this preview.";
/** Every address becomes this one, so that the lists have something to show. */
const SHOWN_ADDONS: AddonItem[] = [
  addon("details", "Example Films", {
    description: about, resources: ["catalog", "meta", "stream"], pinnedForMeta: true,
  }),
  addon("second", "Example Backup", { description: about, order: 2, tier: "backup" }),
];
const shownCatalogs = (installId: string, addonName = "Example Films") =>
  CATALOGS.map((c) => ({ ...c, installId, addonName }));
const SHOWN_ROWS: RowPlan[] = [
  shown(1),
  { afterMs: 400, items: titles(12, 12) },
  { afterMs: 250, items: [5, 8, 2, 11, 14, 17, 20, 21].map(series) },
  { afterMs: 600, items: [6, 0, 9, 15, 3, 23].map((n) => title(n, "landscape")) },
];
const SHOWN_SAVED = (): Saved[] => [
  saved(title(1), { m1: left(2_592_000) }),
  saved(series(8), { "e1-3": left(6_000_000), "e1-2": seen(), "e1-1": seen() }),
  saved(title(5), { m5: left(4_000_000) }, false),
  saved(title(3), { m3: left(1_200_000) }, false),
  ...[0, 2, 4, 6, 9, 13, 17, 19, 22].map((n) => saved(title(n))),
];
/** Every name once. */
const SHOWN_LISTS = { titles: titles(0, 24) };
const SHOWN_SOURCES = (): SourcePlan[] => {
  const from = (name: string, change: Partial<StreamItem>) =>
    stream(name, { description: "English, with subtitles", ...change });
  return [
    { installId: "details", name: "Example Films", afterMs: 250, status: "done", streams: [
      from("Paper Lanterns 1080p, dead link", { addonNames: ["Example Films"], status: "fast" }),
      from("Paper Lanterns 1080p", { addonNames: ["Example Films"], status: "fast", videoCodec: "H.264" }),
      from("Paper Lanterns 720p", { addonNames: ["Example Films"], status: "slow" }),
    ] },
    { installId: "second", name: "Example Backup", afterMs: 700, status: "done", streams: [
      from("Paper Lanterns 2160p", {
        addonNames: ["Example Backup"], hdr: "HDR10", reasons: ["4K", "Too heavy for this connection"],
      }),
      from("Paper Lanterns 480p", { addonNames: ["Example Backup"] }),
    ] },
  ];
};

const all = {
  "start-failed": {
    about: "The saved data cannot be used", route: "/",
    startError: "This app is older than its saved data. Install the latest version.",
  },
  home: {
    about: "A usual start page", route: "/", plans: NORMAL_ROWS,
    rows: { page: "home", statuses: ["ready", "ready", "ready", "ready"] },
  },
  "home-no-addons": {
    about: "First start", route: "/", addons: [], catalogs: [], plans: [],
    rows: { page: "home", statuses: [] },
  },
  "home-streams-only": {
    about: "Nothing supplies titles", route: "/", addons: streamsOnly, catalogs: [], plans: [],
    rows: { page: "home", statuses: [] },
  },
  "home-loading": {
    about: "One row is there, the others are not", route: "/",
    plans: [shown(0), never, never, never],
    rows: { page: "home", statuses: ["ready", "loading", "loading", "loading"] },
  },
  "home-row-failed": {
    about: "One row failed. Trying again works", route: "/",
    plans: [failed, shown(12), shown(0), shown(24)],
    rows: { page: "home", statuses: ["error", "ready", "ready", "ready"] },
  },
  "home-row-empty": {
    about: "An empty row is hidden", route: "/", plans: [shown(0), empty, shown(12), empty],
    rows: { page: "home", statuses: ["ready", "empty", "ready", "empty"] },
  },
  "home-all-failed": {
    about: "Offline", route: "/", plans: [failed, failed, failed, failed],
    rows: { page: "home", statuses: ["error", "error", "error", "error"] },
  },
  "home-odd-text": {
    about: "Hostile names, and a picture that cannot be loaded", route: "/",
    plans: [
      { afterMs: 50, items: [ODD, { ...title(3), poster: "https://nowhere.invalid/x.jpg" },
        { ...title(4), poster: null }] },
      shown(12), empty, empty,
    ],
    rows: { page: "home", statuses: ["ready", "ready", "empty", "empty"] },
  },

  "home-continue": {
    about: "Titles to go on with", route: "/", saved: SAVED,
    rows: { page: "home", statuses: ["ready", "ready", "ready", "ready"] },
  },
  "home-continue-odd": {
    about: "A hostile name first, without a picture", route: "/",
    saved: () => [{
      ...SAVED()[0]!,
      meta: { ...ODD, name: `${ODD.name} ${"Endless ".repeat(30)}`, poster: null },
    }],
    rows: { page: "home", statuses: ["ready", "ready", "ready", "ready"] },
  },
  "home-offline": {
    about: "Offline, with titles to go on with", route: "/", saved: SAVED,
    plans: [failed, failed, failed, failed],
    rows: { page: "home", statuses: ["error", "error", "error", "error"] },
  },

  library: { about: "Saved titles in every state", route: "/library", saved: SAVED },
  "library-empty": { about: "Nothing saved yet", route: "/library" },
  "library-no-matches": {
    about: "Nothing watched yet, so that filter finds nothing", route: "/library",
    saved: () => [saved(title(3)), saved(title(6))],
  },
  "library-pictures": {
    about: "Pictures from the web, which may not load", route: "/library",
    saved: () => [
      saved({ ...title(3), poster: "https://img.example/slow.svg" }),
      saved({
        ...title(6), poster: "https://img.example/gone.svg",
        otherPoster: "https://img.example/list.svg",
      }),
    ],
  },
  "library-addon-gone": {
    about: "The addon that supplied a saved title was removed", route: "/library",
    saved: SAVED, addons: [], catalogs: [], plans: [], asked: [], meta: "gone",
  },

  discover: { about: "Browsing one list", route: "/discover/details/movie/popular" },
  "discover-no-catalogs": {
    about: "No list to browse", route: "/discover", addons: streamsOnly, catalogs: [],
  },
  "discover-loading": { about: "Loading", route: "/discover", discover: "never" },
  "discover-loading-more": {
    about: "The second page takes forever", route: "/discover", discover: "stuckOnMore",
  },
  "discover-end": { about: "A short list", route: "/discover", discover: "ends" },
  "discover-empty": { about: "An empty list", route: "/discover", discover: "empty" },
  "discover-error": { about: "The list failed", route: "/discover", discover: "error" },

  "search-before": { about: "Nothing typed yet", route: "/search" },
  "search-no-addon": {
    about: "No addon has lists or can search", route: SEARCH, catalogs: [], plans: [],
    lists: { titles: [], state: "empty" },
    rows: { page: "search", statuses: [] },
  },
  "search-lists-only": {
    about: "Titles from the lists, and no addon that searches", route: SEARCH, catalogs: [],
    plans: [], rows: { page: "search", statuses: [] },
  },
  "search-reading": {
    about: "The lists are being read for the first time", route: SEARCH,
    plans: [empty, empty, empty, empty],
    lists: {
      titles: titles(0, 12), state: "reading", later: { afterMs: 2000, titles: ALL_TITLES },
    },
  },
  "search-slow-answer": {
    about: "The first answer comes after the second", route: "/",
    lists: { titles: ALL_TITLES, answersAfterMs: (text) => (text === "sm" ? 600 : 5) },
  },
  "search-partial": {
    about: "Some results, others on the way", route: SEARCH,
    plans: [shown(0), never, empty, never],
    rows: { page: "search", statuses: ["ready", "loading", "empty", "loading"] },
  },
  "search-none": {
    about: "Nothing found", route: SEARCH, lists: { titles: [] }, plans: [empty, empty, empty, empty],
    rows: { page: "search", statuses: ["empty", "empty", "empty", "empty"] },
  },
  "search-some-failed": {
    about: "Results, and an addon that failed", route: SEARCH,
    plans: [shown(0), failed, empty, empty],
    rows: { page: "search", statuses: ["ready", "error", "empty", "empty"] },
  },
  "search-all-failed": {
    about: "Every addon failed", route: SEARCH, lists: { titles: [] },
    plans: [failed, failed, failed, failed],
    rows: { page: "search", statuses: ["error", "error", "error", "error"] },
  },

  detail: {
    about: "A film, ready to play", route: MOVIE,
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "detail-from-list": {
    about: "A film that only a list knows", route: MOVIE, meta: "fromList",
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "detail-incomplete": {
    about: "A film whose details could not be loaded now", route: MOVIE, meta: "incomplete",
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "detail-series": {
    about: "A series", route: SERIES,
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "detail-loading": { about: "Details take forever", route: MOVIE, meta: "never" },
  "detail-failed": {
    about: "No details, but sources", route: MOVIE, meta: "error",
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "detail-unreleased": {
    about: "An episode that is not out", route: `${SERIES}/e2-6`,
    asked: [ask("quick", "empty"), ask("slow", "empty")],
    sources: { phase: "complete", addons: ["empty", "empty"] },
  },
  "detail-no-date": { about: "An episode without a date", route: `${SERIES}/e2-7` },
  "detail-odd-text": {
    about: "Hostile text", route: MOVIE, title: ODD,
    asked: [ask("quick", "done", [
      stream(ODD.name, { description: ODD.description }), stream("720p"),
    ])],
  },

  "detail-resume": {
    about: "A film that was partly watched", route: MOVIE, saved: SAVED,
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "detail-watched": {
    about: "A series with watched episodes", route: SERIES, saved: SAVED,
    sources: { phase: "complete", addons: ["done", "done"] },
  },

  "sources-no-addons": {
    about: "No addon offers sources", route: MOVIE, addons: ADDONS.slice(0, 1), asked: [],
    sources: { phase: "complete", addons: [] },
  },
  "sources-unsupported": {
    about: "No addon covers this title", route: MOVIE,
    asked: [ask("quick", "unsupported"), ask("slow", "unsupported")],
    sources: { phase: "complete", addons: ["unsupported", "unsupported"] },
  },
  "sources-finding": {
    about: "Nothing yet", route: MOVIE, asked: [ask("quick", "waiting"), ask("slow", "waiting")],
    sources: { phase: "fetching", addons: ["waiting", "waiting"] },
  },
  "sources-streaming": {
    about: "First results, others on the way", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.quick()), ask("slow", "waiting")],
    sources: { phase: "fetching", addons: ["done", "waiting"] },
  },
  "sources-timeout": {
    about: "One addon was too slow", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.quick()), ask("slow", "timeout", [], late)],
    sources: { phase: "complete", addons: ["done", "timeout"] },
  },
  "sources-enough": {
    about: "Enough found, so a slow addon was skipped", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.quick()), ask("slow", "skipped", SOURCES.slow())],
    sources: { phase: "enough", addons: ["done", "skipped"] },
  },
  "sources-hidden": {
    about: "Filters hide everything", route: MOVIE,
    filters: { maxSizeBytes: 1e9 }, asked: [ask("quick", "done", SOURCES.quick())],
    sources: { phase: "complete", addons: ["done"] },
  },
  "filters-set": {
    about: "Filters hide some of the sources", route: MOVIE,
    filters: { maxResolution: 1080, blockedCodecs: ["H.264"] },
    sources: { phase: "complete", addons: ["done", "done"] },
  },
  "sources-none": {
    about: "Every addon answered with nothing", route: MOVIE,
    asked: [ask("quick", "empty"), ask("slow", "empty")],
    sources: { phase: "complete", addons: ["empty", "empty"] },
  },
  "sources-all-failed": {
    about: "Every addon failed", route: MOVIE,
    asked: [ask("quick", "error", [], broken), ask("slow", "timeout", [], late)],
    sources: { phase: "complete", addons: ["error", "timeout"] },
  },
  "sources-unplayable": {
    about: "Only sources this version cannot play", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.unplayable())],
    sources: { phase: "complete", addons: ["done"] },
  },

  "sources-links": {
    about: "Sources on YouTube and on web pages", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.links())],
    more: {
      trailers: [{ youtubeId: "bbbbbbbbbbb" }, { youtubeId: "ccccccccccc" }],
      links: [
        { name: "Ada Winterbourne link", category: "Cast", destination: null },
        { name: "Official site", category: "share", destination: "film.example" },
      ],
    },
    sources: { phase: "complete", addons: ["done"] },
  },
  "youtube-only": {
    about: "Only found on YouTube", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.youtube())],
    sources: { phase: "complete", addons: ["done"] },
  },

  "sources-torrents": {
    about: "Only torrents, before the first one", route: MOVIE,
    asked: [ask("quick", "done", SOURCES.torrents())],
    sources: { phase: "complete", addons: ["done"] },
  },
  "torrents-on": {
    about: "Only torrents, which are accepted", route: MOVIE, torrents: { useTorrents: "on" },
    asked: [ask("quick", "done", SOURCES.torrents())],
    sources: { phase: "complete", addons: ["done"] },
  },
  "sources-status": {
    about: "One source for every result of a test", route: MOVIE, torrents: { useTorrents: "on" },
    asked: [ask("quick", "done", SOURCES.status())],
    sources: { phase: "complete", addons: ["done"] },
  },
  "torrents-off": {
    about: "Torrents are turned off", route: MOVIE, torrents: { useTorrents: "off" },
    sources: { phase: "complete", addons: ["done", "done"] },
  },

  "torrents-proxy": {
    about: "Torrents go through a proxy", route: "/settings", torrents: { useTorrents: "on" },
    network: { engine: "running", proxy: "works", proxyHost: "proxy.example", proxyPort: 1080,
      proxyUser: "me", hasPassword: true },
  },
  "torrents-proxy-fails": {
    about: "The proxy does not answer", route: "/settings", torrents: { useTorrents: "on" },
    network: { proxy: "fails", proxyHost: "dead.example", proxyPort: 1080 },
  },
  "torrents-proxy-unreadable": {
    about: "The saved proxy cannot be read", route: "/settings", torrents: { useTorrents: "on" },
    network: { proxy: "fails" },
  },

  "player-choosing": { about: "Looking for the best source", route: "/player", phase: "choosing" },
  "player-opening": { about: "Opening it", route: "/player", phase: "opening" },
  "player-fallback": {
    about: "The first source failed", route: "/player", phase: "fallback", player: { attempt: 2 },
  },
  "player-playing": { about: "Playing", route: "/player", phase: "playing" },
  "player-paused": {
    about: "Paused", route: "/player", phase: "paused", player: { paused: true },
  },
  "player-buffering": {
    about: "Waiting for data", route: "/player", phase: "buffering",
    player: { bufferingPercent: 40 },
  },
  "player-switching": {
    about: "Changing quality while the old video plays", route: "/player", phase: "switching",
  },
  "player-switching-now": {
    about: "The new source is being opened", route: "/player", phase: "switching",
    player: { durationMs: null, timing: REOPENING },
  },
  "player-reconnecting": {
    about: "The connection was lost", route: "/player", phase: "reconnecting",
    // The app opens the video again, so what it knew about it is gone.
    player: { durationMs: null, timing: REOPENING },
  },
  "player-notice": {
    about: "A switch did not work", route: "/player", phase: "playing",
    player: { notice: "The server did not respond in time." },
  },
  "player-chosen-failed": {
    about: "The chosen source failed", route: "/player", phase: "failed",
    player: { offeredStreamId: "offered", chosenByUser: true },
  },
  "player-all-failed": {
    about: "Every source failed", route: "/player", phase: "failed",
    player: { offeredStreamId: "offered" },
  },
  "player-subtitles": {
    about: "Hundreds of subtitles", route: "/player", phase: "playing",
    player: { subtitleTracks: SUBTITLES },
  },
  "player-next-soon": {
    about: "The next episode is about to start", route: "/player", phase: "playing",
    player: {
      positionMs: 6_700_000,
      next: { videoId: "e1-2", label: "S1 E2 · Weather Permitting", offered: true, startsInMs: 8000 },
    },
  },
  "player-next-offered": {
    about: "The credits, when nothing starts by itself", route: "/player", phase: "playing",
    player: {
      positionMs: 6_700_000,
      next: { videoId: "e1-2", label: "S1 E2 · Weather Permitting", offered: true, startsInMs: null },
    },
  },
  "player-asked": {
    about: "The first torrent waits for an answer", route: "/player", phase: "choosing",
    player: { torrentNotice: { streamId: null }, chosenByUser: true },
  },
  "player-asked-meanwhile": {
    about: "A torrent was picked during playback", route: "/player", phase: "playing",
    player: { torrentNotice: { streamId: "offered" } },
  },
  "player-peers": {
    about: "A torrent looks for others who have it", route: "/player", phase: "opening",
    torrents: { useTorrents: "on" },
    player: { torrent: { peers: 0, downloadBps: 0, uploadBps: 0 } },
  },
  "player-torrent": {
    about: "A torrent plays", route: "/player", phase: "playing",
    torrents: { useTorrents: "on" },
    player: { torrent: { peers: 3, downloadBps: 1_200_000, uploadBps: 40_000 } },
  },
  "player-ended": { about: "The end", route: "/player", phase: "ended" },
  "player-ended-next": {
    about: "The end, with another episode", route: "/player", phase: "ended",
    player: {
      next: { videoId: "e1-2", label: "S1 E2 · Weather Permitting", offered: false, startsInMs: null },
    },
  },

  "link-received": {
    about: "An addon’s link was opened in the browser", route: "/",
    receivedLink: "stremio://new.example/manifest.json",
  },
  "link-while-watching": {
    about: "The same during a film", route: "/player", phase: "playing",
    receivedLink: "stremio://new.example/manifest.json",
  },

  settings: {
    about: "Everything the app decides", route: "/settings",
    settings: {
      playback: {
        quality: 1080, autoplayNext: false, nextDuringCredits: true, testLinks: true,
        hardwareDecoding: true,
      },
      languages: { audio: ["jpn", "eng"], showSubtitles: true, subtitles: ["eng", "deu", "fra"] },
      subtitleStyle: { yellow: true, boxed: false },
    },
    starts: [
      {
        addonName: "Quick Streams", host: "cdn.example", atMs: Date.UTC(2026, 10, 3, 19, 30),
        firstFrameMs: 812, attempts: 1,
      },
      {
        addonName: "Slow Streams", host: "far-away-server.example",
        atMs: Date.UTC(2026, 10, 2, 20, 5), firstFrameMs: null, attempts: 4,
      },
    ],
    saved: SAVED,
  },
  update: {
    about: "A new version of the app", route: "/", plans: NORMAL_ROWS, saved: SAVED,
    newVersion: NEW_VERSION,
  },
  "addon-lists": {
    about: "An addon that lists other addons", route: "/addons", plans: NORMAL_ROWS,
    addons: ADDONS.map((a) => a.installId !== "details" ? a : {
      ...a,
      lists: [
        { kind: "all", id: "everyone", name: "Everyone’s" },
        { kind: "all", id: "empty", name: "Empty" },
        { kind: "all", id: "broken", name: "Broken" },
      ],
    }),
  },
  "notices-missing": {
    about: "The list of licences is missing", route: "/notices", noticesMissing: true,
  },
  "update-refused": {
    about: "A new version that cannot be verified", route: "/", plans: NORMAL_ROWS,
    newVersion: {
      version: "0.2.0", notes: "",
      fails: "The update could not be verified, so it was not installed.",
    },
  },
  "update-checking": {
    about: "Looking for a new version", route: "/settings", update: { status: "checking" },
  },
  "update-up-to-date": {
    about: "The newest version", route: "/settings",
    update: { status: "upToDate", latestVersion: "0.1.0", lastCheckedMs: Date.UTC(2026, 10, 2, 20, 5) },
  },
  "update-downloading": {
    about: "A new version on its way", route: "/settings", newVersion: NEW_VERSION,
    update: { status: "downloading", downloadPercent: 40 },
  },
  "update-ready": {
    about: "A new version waits to be installed", route: "/settings", newVersion: NEW_VERSION,
    saved: SAVED, update: { status: "ready" },
  },
  "update-offline": {
    about: "New versions could not be asked for", route: "/settings",
    update: {
      status: "error", hidden: true,
      message: "The app could not ask for new versions. Check your internet connection.",
    },
  },
  "update-unsupported": {
    about: "A copy that cannot update", route: "/settings", update: { status: "unsupported" },
  },
  "settings-refused": {
    about: "Windows refuses a change", route: "/settings",
    refuse: "Windows did not let the app open these links.",
  },

  "profiles-many": {
    about: "Several profiles", route: "/profiles", plans: NORMAL_ROWS,
    profiles: [
      { name: "Default", addons: ADDONS },
      { name: "Kids", addons: ADDONS.filter((a) => a.installId === "quick") },
      { name: "A profile with a rather long name for the weekend", addons: [] },
    ],
  },
  "profiles-missing": {
    about: "Addons whose links did not come along", route: "/addons", addons: [], catalogs: [],
    plans: [],
    profiles: [{
      name: "Travel", addons: [],
      missing: [
        { addonId: "lost", name: "Lost Addon" }, { addonId: "other", name: "Other Addon" },
      ],
    }],
  },
  "import-bad": {
    about: "Profile files are refused", route: "/profiles",
    refuseImport: "This profile comes from a newer version of the app.",
  },

  addons: { about: "Some addons", route: "/addons" },
  "addons-none": { about: "None installed", route: "/addons", addons: [], catalogs: [], plans: [] },
  "addons-activity": {
    about: "Addons that can be told what is played", route: "/addons",
    addons: [
      addon("details", "Test Library", { resources: ["catalog", "meta"] }),
      addon("diary", "Diary", { resources: ["player", "library"], order: 2 }),
      addon("scores", "Scores", {
        resources: ["stream", "player"], order: 3, sharePlayback: true,
      }),
    ],
  },
  "addons-health": {
    about: "Unreachable, changed and waiting for its settings", route: "/addons",
    addons: [
      addon("a", "Gone Quiet", { health: "unreachable" }),
      addon("b", "Grown", { health: "changed", resources: ["stream", "subtitles"], order: 2 }),
      addon("c", "Undecided", { health: "needsConfiguration", configurable: true, order: 3 }),
    ],
  },

  // For the website. These use words that everyone can see, not those that try the layout.
  demo: {
    about: "The website: with addons", route: "/", shown: true, addons: SHOWN_ADDONS, lists: SHOWN_LISTS,
    saved: SHOWN_SAVED, catalogs: shownCatalogs("details"),
    plans: SHOWN_ROWS, asked: SHOWN_SOURCES(),
  },
  "demo-empty": {
    about: "The website: as installed", route: "/", shown: true, addons: [], lists: SHOWN_LISTS,
    // The first addon that is installed, whatever its address, supplies them.
    catalogs: shownCatalogs("installed-1", "your addon"), plans: SHOWN_ROWS,
    asked: SHOWN_SOURCES(),
  },
  "demo-title": {
    about: "The website: a film whose best source is dead", route: MOVIE, shown: true, addons: SHOWN_ADDONS,
    catalogs: shownCatalogs("details"), plans: SHOWN_ROWS, asked: SHOWN_SOURCES(),
  },
  "demo-playing": {
    about: "The website: while it plays", route: "/player", phase: "playing", film: 1,
    addons: SHOWN_ADDONS, catalogs: shownCatalogs("details"), plans: SHOWN_ROWS, asked: SHOWN_SOURCES(),
  },
} satisfies Record<string, Scenario>;

export type ScenarioName = keyof typeof all;
export const scenarios: Record<ScenarioName, Scenario> = all;
export { CATALOGS };
