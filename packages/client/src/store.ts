import type {
  About, AddonItem, AppError, AppEvent, AppSnapshot, CatalogInfo, CatalogRow, Filters,
  LibraryItem, ListResults, PlayerSnapshot, ProfileItem, Settings, StreamSession, TitleState, TorrentState,
  UpdateState, WatchItem,
} from "./generated/api.ts";

/** Which rows a request fills. Each new request of a kind replaces the one before it. */
export type RowSet = "home" | "search";

export type State = {
  /** False until the first snapshot has arrived. */
  ready: boolean;
  /** Set when the app could not start. No command works then. */
  startError: AppError | null;
  addons: AddonItem[];
  catalogs: CatalogInfo[];
  player: PlayerSnapshot;
  /** Absent until the first request has been answered. */
  rows: Partial<Record<RowSet, CatalogRow[]>>;
  /** Titles in the lists of the user's addons, and the text they were searched for. */
  listSearch: ({ text: string } & ListResults) | null;
  /** Changes when searching the lists again can find something else. */
  listsVersion: number;
  sessions: Record<string, StreamSession>;
  library: LibraryItem[];
  continueWatching: WatchItem[];
  filters: Filters;
  settings: Settings;
  /** By name. */
  profiles: ProfileItem[];
  about: About;
  /** A link to an addon that was opened in the browser, until it is dismissed. */
  receivedLink: string | null;
  /** A newer version of the app. */
  update: UpdateState;
  /** How the app takes part in torrents, and through which proxy. */
  torrents: TorrentState;
  /** What is known about titles that were opened, by `titleKey`. */
  titles: Record<string, TitleState>;
  fullscreen: boolean;
};

export const idlePlayer: PlayerSnapshot = {
  sessionId: null, revision: -1, phase: "idle", paused: false, streamId: null, attempt: 0,
  maxAttempts: 4, positionMs: 0, durationMs: null, bufferedMs: 0, bufferingPercent: null,
  volume: 100, muted: false, speed: 1, subtitleDelayMs: 0,
  subtitleSize: 100, quality: "auto", qualities: [], audioTracks: [],
  subtitleTracks: [], title: null, next: null, previous: null, timing: null, failures: [],
  offeredStreamId: null, chosenByUser: false, notice: null, torrent: null, torrentNotice: null, error: null,
};

export const noFilters: Filters = {
  minResolution: null, maxResolution: null, maxSizeBytes: null, minMbps: null, maxMbps: null,
  languages: [], hdr: "any", blockedCodecs: [], blockedReleases: [], blockedWords: [],
};

export const newSettings: Settings = {
  playback: {
    quality: "auto", autoplayNext: true, nextDuringCredits: true, testLinks: true,
    hardwareDecoding: true,
  },
  languages: { audio: [], showSubtitles: true, subtitles: [] },
  subtitleStyle: { yellow: false, boxed: false },
  torrents: { useTorrents: "ask", uploadLimitKb: 1000, diskLimitGb: 10 },
  openStremioLinks: false, lookForUpdates: true,
};

export const noUpdate: UpdateState = {
  status: "idle", currentVersion: "", latestVersion: null, downloadPercent: null,
  lastCheckedMs: null, notes: null, message: null, hidden: false,
};

export const noNetwork: TorrentState = {
  engine: "off", proxy: "off", proxyHost: null, proxyPort: null, proxyUser: null,
  hasPassword: false,
};

export const titleKey = (kind: string, id: string) => `${kind}/${id}`;

const KEPT_SESSIONS = 4;

/** The latest state of everything the app reports. Late and outdated news is dropped. */
export class Store {
  #state: State = {
    ready: false, startError: null, addons: [], catalogs: [], player: idlePlayer, rows: {}, sessions: {},
    listSearch: null, listsVersion: 0, library: [], continueWatching: [], filters: noFilters, settings: newSettings, profiles: [],
    about: { version: "", playerVersion: "", torrentEngineVersion: "" }, receivedLink: null,
    update: noUpdate,
    torrents: noNetwork, titles: {}, fullscreen: false,
  };
  #listeners = new Set<() => void>();
  /** Kinds of news that came before the snapshot, which is older. */
  #news = new Set<AppEvent["type"]>();
  /** The current request of each kind, and rows that arrived before its reply. */
  #requests: Partial<Record<RowSet, { id: string; early: CatalogRow[]; answered: boolean }>> = {};

  state = (): State => this.#state;

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => void this.#listeners.delete(listener);
  };

  start(snapshot: AppSnapshot) {
    // What was there before the reset must not come back.
    if (this.#news.has("reset")) return;
    const {
      addons, catalogs, player, library, continueWatching, filters, settings, profiles, about,
      receivedLink, update, torrents,
    } = snapshot;
    this.#set({
      ready: true, about, player: newer(this.#state.player, player),
      ...(this.#news.has("addonsChanged") ? {} : { addons, catalogs }),
      ...(this.#news.has("libraryChanged") ? {} : { library, continueWatching }),
      ...(this.#news.has("filtersChanged") ? {} : { filters }),
      ...(this.#news.has("settingsChanged") ? {} : { settings }),
      ...(this.#news.has("profilesChanged") ? {} : { profiles }),
      ...(this.#news.has("linkReceived") ? {} : { receivedLink }),
      ...(this.#news.has("updateChanged") ? {} : { update }),
      ...(this.#news.has("torrentStateChanged") ? {} : { torrents }),
    });
  }

  takeListSearch(listSearch: State["listSearch"]) {
    this.#set({ listSearch });
  }

  failToStart(startError: AppError) {
    this.#set({ startError });
  }

  take(event: AppEvent) {
    this.#news.add(event.type);
    switch (event.type) {
      case "reset": {
        const { player, ...rest } = event.snapshot;
        this.#requests = {};
        return this.#set({
          ...rest, ready: true, player: newer(this.#state.player, player),
          rows: {}, sessions: {}, titles: {}, listSearch: null,
          listsVersion: this.#state.listsVersion + 1,
        });
      }
      case "addonsChanged":
        return this.#set({ addons: event.addons, catalogs: event.catalogs });
      case "playerChanged":
        return this.#set({ player: newer(this.#state.player, event.player) });
      case "catalogRowChanged":
        return this.#takeRow("home", event.requestId, event.row);
      case "searchGroupChanged":
        return this.#takeRow("search", event.requestId, event.group);
      case "listsChanged":
        return this.#set({ listsVersion: this.#state.listsVersion + 1 });
      case "streamSessionChanged":
        return this.takeSession(event.session);
      case "libraryChanged":
        return this.#set({ library: event.library, continueWatching: event.continueWatching });
      case "torrentStateChanged":
        return this.#set({ torrents: event.state });
      case "filtersChanged":
        return this.#set({ filters: event.filters });
      case "settingsChanged":
        return this.#set({ settings: event.settings });
      case "updateChanged":
        return this.#set({ update: event.state });
      case "linkReceived":
        return this.#set({ receivedLink: event.text });
      case "profilesChanged":
        return this.#set({ profiles: event.profiles });
      case "titleStateChanged":
        return this.takeTitle(event.state);
    }
  }

  dismissLink() {
    this.#set({ receivedLink: null });
  }

  setFullscreen(fullscreen: boolean) {
    this.#set({ fullscreen });
  }

  /** Must be called before the request is sent, because events can overtake the reply. */
  startRows(set: RowSet, id: string) {
    this.#requests[set] = { id, early: [], answered: false };
  }

  takeRows(set: RowSet, id: string, rows: CatalogRow[]) {
    const request = this.#requests[set];
    if (request?.id !== id) return;
    request.answered = true;
    this.#setRows(set, request.early.reduce(replaceRow, rows));
  }

  #takeRow(set: RowSet, id: string, row: CatalogRow) {
    const request = this.#requests[set];
    if (request?.id !== id) return;
    if (!request.answered) request.early.push(row);
    else this.#setRows(set, replaceRow(this.#state.rows[set] ?? [], row));
  }

  #setRows(set: RowSet, rows: CatalogRow[]) {
    this.#set({ rows: { ...this.#state.rows, [set]: rows } });
  }

  requestId(set: RowSet): string | undefined {
    return this.#requests[set]?.id;
  }

  takeSession(session: StreamSession) {
    const { sessionId } = session;
    const { [sessionId]: known, ...others } = this.#state.sessions;
    if (known && known.revision >= session.revision) return;
    // Object keys keep their order, so the longest unchanged session comes first.
    const sessions = { ...others, [sessionId]: session };
    const playing = this.#state.player.sessionId;
    const idle = Object.keys(sessions).filter((id) => id !== playing);
    for (const id of idle.slice(0, -KEPT_SESSIONS)) delete sessions[id];
    this.#set({ sessions });
  }

  takeTitle(state: TitleState) {
    const { metaKind, metaId } = state;
    this.#set({ titles: { ...this.#state.titles, [titleKey(metaKind, metaId)]: state } });
  }

  #set(change: Partial<State>) {
    this.#state = { ...this.#state, ...change };
    for (const listener of this.#listeners) listener();
  }
}

function newer(known: PlayerSnapshot, next: PlayerSnapshot): PlayerSnapshot {
  return next.revision > known.revision ? next : known;
}

function replaceRow(rows: CatalogRow[], row: CatalogRow): CatalogRow[] {
  return rows.map((old) => (old.rowId === row.rowId ? row : old));
}
