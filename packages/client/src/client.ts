import type {
  AddonChange, AddonItem, AddonTarget, AppError, AppEvent, Command, ConfigTarget, Filters,
  ImportedAddon, Inspection, LinkTarget, ListedItem, Meta, Notice, Quality, RecentStart, Reply,
  Settings, StreamSession,
} from "./generated/api.ts";
import { Store, titleKey, type RowSet, type State } from "./store.ts";

/** How the interface reaches the app. */
export interface Transport {
  /** Rejects with an `AppError`. */
  send(command: Command): Promise<Reply>;
  /** Returns a function that stops listening. */
  listen(onEvent: (event: AppEvent) => void): () => void;
  setFullscreen(on: boolean): Promise<void>;
  onFullscreen(listener: (on: boolean) => void): () => void;
}

type Page = Extract<Reply, { type: "catalog" }>;
type PageRequest = Omit<Extract<Command, { type: "getCatalog" }>, "type">;

/** The name is what gets saved when no addon can describe the title. */
export type TitleName = { metaKind: string; metaId: string; name: string };

/** Everything the interface can do. Every promise rejects with an `AppError`. */
export type TorrentProxy = {
  host: string; port: number; user: string | null; password: string | null;
};

export interface Client {
  state(): State;
  subscribe(listener: () => void): () => void;
  close(): void;

  getHome(): Promise<void>;
  /** Asks the addons that can search. Results arrive in `state().rows.search`. */
  search(text: string): Promise<void>;
  /**
   * Searches what the app has read of the addons' lists, into `state().listSearch`. Asks nobody.
   * To be called again when `state().listsVersion` changes.
   */
  searchLists(text: string): Promise<void>;
  retryRow(set: RowSet, rowId: string): Promise<void>;
  getCatalog(page: PageRequest): Promise<Page>;
  getMeta(kind: string, id: string): Promise<Meta>;

  /** Asks what is saved about a title. The answer arrives in the state. */
  getTitleState(kind: string, id: string): Promise<void>;
  setInLibrary(title: TitleName, inLibrary: boolean): Promise<void>;
  setWatched(title: TitleName, videoIds: string[], watched: boolean): Promise<void>;
  removeFromContinue(kind: string, id: string): Promise<void>;

  openStreamSession(
    metaKind: string, metaId: string, videoId: string | null, name: string,
  ): Promise<StreamSession>;
  loadRemaining(sessionId: string): Promise<void>;
  retryAddon(sessionId: string, installId: string): Promise<void>;
  closeStreamSession(sessionId: string): Promise<void>;

  /** Goes on where the video was left, unless it should start from the beginning. */
  playBest(sessionId: string, quality: Quality | null, fromStart?: boolean): Promise<void>;
  playStream(sessionId: string, streamId: string): Promise<void>;
  /** Ends at once. What comes of it is the source's `status`. */
  testSource(sessionId: string, streamId: string): Promise<void>;
  tryNext(): Promise<void>;
  stop(): Promise<void>;
  playNext(): Promise<void>;
  playPrevious(): Promise<void>;
  cancelNext(): Promise<void>;
  setPaused(paused: boolean): Promise<void>;
  seek(positionMs: number): Promise<void>;
  setQuality(quality: Quality): Promise<void>;
  setVolume(percent: number): Promise<void>;
  setMuted(muted: boolean): Promise<void>;
  setSpeed(speed: number): Promise<void>;
  setFullscreen(on: boolean): Promise<void>;
  selectAudio(trackId: string): Promise<void>;
  selectSubtitle(trackId: string | null): Promise<void>;
  /** Shows the user's own file. */
  addSubtitleFile(file: File): Promise<void>;
  /** Subtitles come later when it is above zero. */
  setSubtitleDelay(delayMs: number): Promise<void>;
  setSubtitleSize(percent: number): Promise<void>;

  /** Applies at once, but never stops what plays. */
  setFilters(filters: Filters): Promise<void>;
  updateSettings(settings: Settings): Promise<void>;
  answerTorrentNotice(accept: boolean): Promise<void>;
  /** Closes the notice without an answer. */
  dismissTorrentNotice(): Promise<void>;

  /** Forgets positions and watched marks. The library stays. */
  clearHistory(): Promise<void>;
  /** Forgets how long sources took to start. */
  /** Without a password, the saved one is kept. `state().torrents` tells whether it works. */
  setTorrentProxy(proxy: TorrentProxy): Promise<void>;
  removeTorrentProxy(): Promise<void>;
  testTorrentProxy(): Promise<void>;
  clearTimings(): Promise<void>;
  /** Newest first. */
  getRecentStarts(): Promise<RecentStart[]>;
  /** Leaves the app as it was at its first start. */
  deleteAllData(): Promise<void>;
  /** Saves it in the Downloads folder. Resolves to the file's name. */
  exportLog(): Promise<string>;
  /** The user has seen the link that came from the browser. */
  dismissLink(): Promise<void>;
  /** The answer, also a failure, is in `state().update` once this resolves. */
  checkForUpdate(): Promise<void>;
  /** Installs nothing. A failure is in the state. */
  downloadUpdate(): Promise<void>;
  /** Stops what plays, saves its place, and closes the app, which starts again when it is new. */
  installUpdate(): Promise<void>;
  /** Hides the bar. Settings still has everything. */
  dismissUpdate(): Promise<void>;
  /** The licences of everything the app contains. */
  getNotices(): Promise<Notice[]>;

  /** Shows what an addon offers without saving anything. */
  inspectAddon(target: AddonTarget): Promise<Inspection>;
  installAddon(target: AddonTarget): Promise<AddonItem>;
  /** One of the lists of other addons that an addon supplies. */
  getAddonList(
    installId: string, kind: string, id: string,
  ): Promise<{ listId: string; items: ListedItem[] }>;
  updateAddon(installId: string, patch: AddonChange): Promise<AddonItem>;
  reorderAddons(installIds: string[]): Promise<void>;
  pinMetaAddon(installId: string | null): Promise<void>;
  openConfiguration(target: ConfigTarget): Promise<void>;
  /** In the browser. */
  openLink(target: LinkTarget): Promise<void>;
  refreshAddon(installId: string): Promise<AddonItem>;
  removeAddon(installId: string): Promise<void>;

  /** These four also switch to the profile. */
  createProfile(name: string): Promise<void>;
  duplicateProfile(profileId: string, name: string): Promise<void>;
  importProfile(text: string, name: string): Promise<void>;
  switchProfile(profileId: string): Promise<void>;
  renameProfile(profileId: string, name: string): Promise<void>;
  deleteProfile(profileId: string): Promise<void>;
  /** Saves it in the Downloads folder. Resolves to the file's name. */
  exportProfile(profileId: string, withLinks: boolean): Promise<string>;
  /** Shows what a profile file holds without saving anything. */
  inspectImport(text: string): Promise<{ name: string; addons: ImportedAddon[] }>;
  /** Stops the active profile from waiting for an addon. */
  forgetMissing(addonId: string): Promise<void>;
}

export function createClient(transport: Transport): Client {
  const store = new Store();
  const stop = [
    transport.listen((event) => store.take(event)),
    transport.onFullscreen((on) => store.setFullscreen(on)),
  ];

  async function send<T extends Reply["type"]>(command: Command, want: T) {
    let reply: Reply;
    try {
      reply = await transport.send(command);
    } catch (error) {
      throw toAppError(error);
    }
    if (reply.type !== want) throw toAppError(reply);
    return reply as Extract<Reply, { type: T }>;
  }
  const done = async (command: Command) => void (await send(command, "done"));
  /** Two commands under way at once could overtake each other, so the player's take turns. */
  let turn: Promise<unknown> = Promise.resolve();
  const control = (command: Command) => {
    const mine = turn.then(() => done(command));
    turn = mine.catch(() => {});
    return mine;
  };
  const addon = async (command: Command) => (await send(command, "addon")).addon;

  let requests = 0;
  let listSearches = 0;
  const nextRequest = (set: RowSet) => {
    const id = `${set}-${++requests}`;
    store.startRows(set, id);
    return id;
  };

  send({ type: "getSnapshot" }, "snapshot").then(
    ({ snapshot }) => store.start(snapshot),
    (error: unknown) => store.failToStart(toAppError(error)),
  );

  return {
    state: store.state,
    subscribe: store.subscribe,
    close: () => stop.forEach((end) => end()),

    async getHome() {
      const requestId = nextRequest("home");
      const { rows } = await send({ type: "getHome", requestId }, "home");
      store.takeRows("home", requestId, rows);
    },
    async searchLists(text) {
      const asked = ++listSearches;
      const { result } = await send({ type: "searchLists", text }, "searchLists");
      if (asked === listSearches) store.takeListSearch({ text, ...result });
    },
    async search(text) {
      const requestId = nextRequest("search");
      const { groups } = await send({ type: "search", requestId, text }, "search");
      store.takeRows("search", requestId, groups);
    },
    retryRow: (set, rowId) =>
      done({ type: "retryRow", requestId: store.requestId(set) ?? "", rowId }),
    getCatalog: (page) => send({ type: "getCatalog", ...page }, "catalog"),
    getMeta: async (kind, id) => (await send({ type: "getMeta", kind, id }, "meta")).meta,

    async getTitleState(metaKind, metaId) {
      const known = () => store.state().titles[titleKey(metaKind, metaId)];
      const before = known();
      const { state } = await send({ type: "getTitleState", metaKind, metaId }, "titleState");
      // News that came in the meantime is newer than the answer.
      if (known() === before) store.takeTitle(state);
    },
    setInLibrary: (title, inLibrary) => done({ type: "setInLibrary", ...title, inLibrary }),
    setWatched: (title, videoIds, watched) =>
      done({ type: "setWatched", ...title, videoIds, watched }),
    removeFromContinue: (metaKind, metaId) =>
      done({ type: "removeFromContinue", metaKind, metaId }),

    async openStreamSession(metaKind, metaId, videoId, name) {
      const command = { type: "openStreamSession", metaKind, metaId, videoId, name } as const;
      const { session } = await send(command, "session");
      store.takeSession(session);
      return session;
    },
    loadRemaining: (sessionId) => done({ type: "loadRemaining", sessionId }),
    retryAddon: (sessionId, installId) => done({ type: "retryAddon", sessionId, installId }),
    closeStreamSession: (sessionId) => done({ type: "closeStreamSession", sessionId }),

    playBest: (sessionId, quality, fromStart = false) =>
      control({ type: "playBest", sessionId, quality, fromStart }),
    playStream: (sessionId, streamId) => control({ type: "playStream", sessionId, streamId }),
    testSource: (sessionId, streamId) => done({ type: "testSource", sessionId, streamId }),
    tryNext: () => control({ type: "tryNext" }),
    stop: () => control({ type: "stop" }),
    playNext: () => control({ type: "playNext" }),
    playPrevious: () => control({ type: "playPrevious" }),
    cancelNext: () => control({ type: "cancelNext" }),
    setPaused: (paused) => control({ type: "setPaused", paused }),
    seek: (positionMs) => control({ type: "seek", positionMs: Math.max(0, Math.round(positionMs)) }),
    setQuality: (quality) => control({ type: "setQuality", quality }),
    setVolume: (percent) =>
      control({ type: "setVolume", percent: Math.round(Math.min(100, Math.max(0, percent))) }),
    setMuted: (muted) => control({ type: "setMuted", muted }),
    setSpeed: (speed) => control({ type: "setSpeed", speed }),
    setFullscreen: async (on) => {
      try {
        await transport.setFullscreen(on);
      } catch (error) {
        throw toAppError(error);
      }
    },
    selectAudio: (trackId) => control({ type: "selectAudio", trackId }),
    selectSubtitle: (trackId) => control({ type: "selectSubtitle", trackId }),
    async addSubtitleFile(file) {
      if (file.size > LARGEST_SUBTITLES) {
        const message = "That file is larger than 5 MB, so it cannot be a subtitle file.";
        throw { code: "invalidValue", message, retryable: false } satisfies AppError;
      }
      await control({ type: "addSubtitleFile", name: file.name, content: await base64(file) });
    },
    setSubtitleDelay: (delayMs) => control({ type: "setSubtitleDelay", delayMs }),
    setSubtitleSize: (percent) => control({ type: "setSubtitleSize", percent }),
    setFilters: (filters) => done({ type: "setFilters", filters }),
    updateSettings: (settings) => done({ type: "updateSettings", settings }),
    answerTorrentNotice: (accept) => done({ type: "answerTorrentNotice", accept }),
    dismissTorrentNotice: () => done({ type: "dismissTorrentNotice" }),
    clearHistory: () => done({ type: "clearHistory" }),
    setTorrentProxy: (proxy) => done({ type: "setTorrentProxy", ...proxy }),
    removeTorrentProxy: () => done({ type: "removeTorrentProxy" }),
    testTorrentProxy: () => done({ type: "testTorrentProxy" }),
    clearTimings: () => done({ type: "clearTimings" }),
    getRecentStarts: async () => (await send({ type: "getRecentStarts" }, "recentStarts")).starts,
    deleteAllData: () => done({ type: "deleteAllData" }),
    dismissLink: () => {
      store.dismissLink();
      return done({ type: "dismissLink" });
    },
    checkForUpdate: () => done({ type: "checkForUpdate" }),
    downloadUpdate: () => done({ type: "downloadUpdate" }),
    installUpdate: () => done({ type: "installUpdate" }),
    dismissUpdate: () => done({ type: "dismissUpdate" }),
    getNotices: async () => (await send({ type: "getNotices" }, "notices")).items,
    exportLog: async () => (await send({ type: "exportLog" }, "savedFile")).name,

    inspectAddon: async (target) =>
      (await send({ type: "inspectAddon", target }, "inspection")).inspection,
    installAddon: (target) => addon({ type: "installAddon", target }),
    getAddonList: async (installId, kind, id) => {
      const { listId, items } = await send({ type: "getAddonList", installId, kind, id }, "addonList");
      return { listId, items };
    },
    updateAddon: (installId, patch) => addon({ type: "updateAddon", installId, patch }),
    reorderAddons: (installIds) => done({ type: "reorderAddons", installIds }),
    pinMetaAddon: (installId) => done({ type: "pinMetaAddon", installId }),
    openConfiguration: (target) => done({ type: "openConfiguration", target }),
    openLink: (target) => done({ type: "openLink", target }),
    refreshAddon: (installId) => addon({ type: "refreshAddon", installId }),
    removeAddon: (installId) => done({ type: "removeAddon", installId }),

    createProfile: (name) => done({ type: "createProfile", name }),
    duplicateProfile: (profileId, name) => done({ type: "duplicateProfile", profileId, name }),
    importProfile: (text, name) => done({ type: "importProfile", text, name }),
    switchProfile: (profileId) => done({ type: "switchProfile", profileId }),
    renameProfile: (profileId, name) => done({ type: "renameProfile", profileId, name }),
    deleteProfile: (profileId) => done({ type: "deleteProfile", profileId }),
    exportProfile: async (profileId, withLinks) =>
      (await send({ type: "exportProfile", profileId, withLinks }, "savedFile")).name,
    inspectImport: async (text) => {
      const { name, addons } = await send({ type: "inspectImport", text }, "importPreview");
      return { name, addons };
    },
    forgetMissing: (addonId) => done({ type: "forgetMissing", addonId }),
  };
}

const LARGEST_SUBTITLES = 5 * 1024 * 1024;

function base64(file: File): Promise<string> {
  return new Promise((done, fail) => {
    const reader = new FileReader();
    // The result starts with "data:…;base64,".
    reader.onload = () => done(String(reader.result).split(",")[1] ?? "");
    reader.onerror = () => fail({
      code: "invalidValue", message: "That file could not be read.", retryable: true,
    } satisfies AppError);
    reader.readAsDataURL(file);
  });
}

/** Whatever went wrong, as something that can be shown. */
export function toAppError(error: unknown): AppError {
  if (typeof error === "object" && error !== null && "code" in error && "message" in error) {
    return error as AppError;
  }
  console.error(error);
  return { code: "internal", message: "Something went wrong inside the app.", retryable: false };
}
