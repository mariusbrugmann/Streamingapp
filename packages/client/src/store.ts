import type {
  AddonItem, AppError, AppEvent, AppSnapshot, CatalogInfo, CatalogRow, Filters,
  PlayerSnapshot, StreamSession,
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
  sessions: Record<string, StreamSession>;
  fullscreen: boolean;
};

export const idlePlayer: PlayerSnapshot = {
  sessionId: null, revision: -1, phase: "idle", paused: false, streamId: null, attempt: 0,
  maxAttempts: 4, positionMs: 0, durationMs: null, bufferedMs: 0, bufferingPercent: null,
  volume: 100, muted: false, speed: 1, subtitleDelayMs: 0,
  subtitleSize: 100, quality: "auto", qualities: [], audioTracks: [],
  subtitleTracks: [], title: null, next: null, previous: null, timing: null, failures: [],
  offeredStreamId: null, chosenByUser: false, notice: null, error: null,
};

export const noFilters: Filters = {
  minResolution: null, maxResolution: null, maxSizeBytes: null, minMbps: null, maxMbps: null,
  languages: [], hdr: "any", blockedCodecs: [], blockedReleases: [], blockedWords: [],
};

const KEPT_SESSIONS = 4;

/** The latest state of everything the app reports. Late and outdated news is dropped. */
export class Store {
  #state: State = {
    ready: false, startError: null, addons: [], catalogs: [], player: idlePlayer, rows: {}, sessions: {},
    fullscreen: false,
  };
  #listeners = new Set<() => void>();
  #addonsChanged = false;
  /** The current request of each kind, and rows that arrived before its reply. */
  #requests: Partial<Record<RowSet, { id: string; early: CatalogRow[]; answered: boolean }>> = {};

  state = (): State => this.#state;

  subscribe = (listener: () => void): (() => void) => {
    this.#listeners.add(listener);
    return () => void this.#listeners.delete(listener);
  };

  start({ addons, catalogs, player }: AppSnapshot) {
    const listed = this.#addonsChanged ? {} : { addons, catalogs };
    this.#set({ ready: true, ...listed, player: newer(this.#state.player, player) });
  }

  failToStart(startError: AppError) {
    this.#set({ startError });
  }

  take(event: AppEvent) {
    switch (event.type) {
      case "addonsChanged":
        this.#addonsChanged = true;
        return this.#set({ addons: event.addons, catalogs: event.catalogs });
      case "playerChanged":
        return this.#set({ player: newer(this.#state.player, event.player) });
      case "catalogRowChanged":
        return this.#takeRow("home", event.requestId, event.row);
      case "searchGroupChanged":
        return this.#takeRow("search", event.requestId, event.group);
      case "streamSessionChanged":
        return this.takeSession(event.session);
    }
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
