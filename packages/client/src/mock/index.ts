import type { Transport } from "../client.ts";
import type {
  AddonItem, AddonTarget, AppError, AppEvent, AppSnapshot, CatalogRow, Command, ErrorCode,
  Filters, Inspection, ListedItem, MetaPreview, PlayerSnapshot, ProfileItem, Quality, Reply,
  ListsState, Settings, StreamSession, TorrentState, TorrentUse, Track, UpdateState, Warning,
} from "../generated/api.ts";
import { idlePlayer, newSettings, noFilters, noNetwork, noUpdate } from "../store.ts";
import { ADDONS, ALL_TITLES, EPISODES, SOURCES, addon, details, fromList, notices, series, title, titles } from "./data.ts";
import { Shelf } from "./shelf.ts";
import {
  CATALOGS, NORMAL_ROWS, NORMAL_SOURCES, REOPENING, scenarios, type MockProfile, type RowPlan, type ScenarioName,
  type SourcePlan,
} from "./scenarios.ts";

const VERSION = "0.1.0";
const ALSO = "Also offered by another addon under a much longer name than usual";
/** A start that worked. */
const STARTED = { chosenMs: 200, loadSentMs: 210, openedMs: 450, firstFrameMs: 700, attempts: 1 };

export { film } from "./art.ts";
export { scenarios, type Scenario, type ScenarioName } from "./scenarios.ts";

/** Hosts the install box treats specially; any other address works. */
export const installHosts = {
  slow: "https://slow.example/manifest.json",
  offline: "https://offline.example/manifest.json",
  notAddon: "https://website.example/manifest.json",
  needsSettings: "https://settings.example/manifest.json",
};

const FILM_MS = 6_720_000;
const TORRENTS_OFF = "Torrents are turned off.";
const TICK_MS = 250;

/** What the addon's list holds. The page never sees these. */
const LISTED = [
  "https://harbour.example/manifest.json", "https://quick.example/manifest.json",
  "https://sunken.example/manifest.json",
];

function fail(code: ErrorCode, message: string, retryable = false): AppError {
  return { code, message, retryable };
}

const wait = (ms: number) =>
  new Promise<void>((done) => {
    // Without an end there is no timer either.
    if (ms !== Infinity) setTimeout(done, ms);
  });

const track = (id: number, label: string, language: string | null, selected = false): Track => ({
  id: `file-${id}`, label, language, selected, source: "file", state: "ready",
});

const QUALITIES: Quality[] = ["auto", 2160, 1440, 1080, 720, "lower"];

/** Behaves like the app, without addons, network or video. Its steps take real time. */
export function mockTransport(name: ScenarioName): Transport {
  const scenario = scenarios[name];
  const listeners = new Set<(event: AppEvent) => void>();
  const fullscreenListeners = new Set<(on: boolean) => void>();
  const emit = (event: AppEvent) => listeners.forEach((listener) => listener(event));

  const shelf = new Shelf(scenario.saved?.() ?? []);
  let filters: Filters = { ...noFilters, ...scenario.filters };
  let settings: Settings = {
    ...newSettings, ...scenario.settings, torrents: { ...newSettings.torrents, ...scenario.torrents },
  };
  let addons: AddonItem[] = scenario.addons ?? ADDONS;
  const plans = scenario.plans ?? NORMAL_ROWS;
  const catalogs = () => {
    const usable = new Set(addons.filter((a) => a.enabled).map((a) => a.installId));
    return (scenario.catalogs ?? CATALOGS).filter((c) => usable.has(c.installId));
  };
  // Profiles. What the active one holds is in `addons` and `filters`.

  type Profile = Required<MockProfile> & { id: string };
  const setups: MockProfile[] = scenario.profiles ?? [{ name: "Default", addons }];
  let profiles = setups.map((profile, at): Profile => ({
    missing: [], ...profile, id: String(at + 1), filters: { ...noFilters, ...profile.filters },
  }));
  let active = profiles[0]!;
  let profileCount = profiles.length;
  /** Its content, also while it is the active one. */
  const content = (profile: Profile): Profile =>
    profile === active ? { ...profile, addons, filters } : profile;

  function profileItems(): ProfileItem[] {
    const items = profiles.map((profile): ProfileItem => {
      const own = content(profile).addons;
      const elsewhere = new Set(profiles.filter((other) => other !== profile)
        .flatMap((other) => content(other).addons.map((a) => a.installId)));
      return {
        id: profile.id, name: profile.name, addonCount: own.length, active: profile === active,
        onlyHere: own.filter((a) => !elsewhere.has(a.installId)).map((a) => a.name),
        missing: profile.missing,
      };
    });
    return items.sort((a, b) => a.name.toLowerCase().localeCompare(b.name.toLowerCase()));
  }

  const profilesChanged = () => emit({ type: "profilesChanged", profiles: profileItems() });
  const addonsChanged = () => {
    profilesChanged();
    emit({ type: "addonsChanged", addons, catalogs: catalogs() });
  };

  function findProfile(id: string): Profile {
    const found = profiles.find((profile) => profile.id === id);
    if (!found) throw fail("notFound", "That profile no longer exists.");
    return found;
  }

  function freeName(text: string, own?: Profile): string {
    const name = text.trim();
    if (!name || name.length > 50) {
      throw fail("invalidValue", "Give the profile a name of 1 to 50 characters.");
    }
    const taken = profiles.some((p) => p !== own && p.name.toLowerCase() === name.toLowerCase());
    if (taken) throw fail("invalidValue", "Another profile already has this name.");
    return name;
  }

  function activate(profile: Profile) {
    Object.assign(active, content(active));
    active = profile;
    ({ addons } = profile);
    filters = { ...noFilters, ...profile.filters };
    addonsChanged();
    filtersChanged();
  }

  function filtersChanged() {
    emit({ type: "filtersChanged", filters });
    for (const id of sessions.keys()) change(id, () => ({}));
  }

  function addProfile(name: string, from: Partial<MockProfile> = {}) {
    const added: Profile = {
      addons: [], missing: [], ...from, filters: from.filters ?? noFilters,
      name: freeName(name), id: String(++profileCount),
    };
    profiles = [...profiles, added];
    activate(added);
  }

  function readProfile(text: string) {
    let file: { kind?: string; name: string; addons: { id: string; name: string; link?: string }[] };
    try {
      file = JSON.parse(text);
    } catch {
      file = { name: "", addons: [] };
    }
    if (scenario.refuseImport) throw fail("invalidValue", scenario.refuseImport);
    if (file?.kind !== "media-client-profile") {
      throw fail("invalidValue", "This file is not a profile from this app.");
    }
    return file;
  }

  const savedFiles = new Map<string, number>();
  function savedName(name: string, extension: string): string {
    const count = (savedFiles.get(name) ?? 0) + 1;
    savedFiles.set(name, count);
    return `${name}${count > 1 ? ` (${count})` : ""}.${extension}`;
  }
  let starts = scenario.starts ?? [];
  let receivedLink = scenario.receivedLink ?? null;

  const { newVersion } = scenario;
  const latest = (): Partial<UpdateState> => newVersion
    ? { status: "available", latestVersion: newVersion.version, notes: newVersion.notes || null }
    : { status: "upToDate", latestVersion: VERSION };
  let update: UpdateState = {
    ...noUpdate, currentVersion: VERSION, ...(newVersion && { ...latest(), lastCheckedMs: Date.now() }),
    ...scenario.update,
  };
  let refusal = newVersion?.fails;
  function setUpdate(state: Partial<UpdateState>) {
    update = { ...update, ...state };
    emit({ type: "updateChanged", state: update });
  }
  async function checkForUpdate() {
    if (!["idle", "upToDate", "available", "error"].includes(update.status)) return;
    setUpdate({ status: "checking", message: null });
    await wait(300);
    setUpdate({ ...latest(), lastCheckedMs: Date.now(), hidden: false });
  }
  async function downloadUpdate() {
    const { latestVersion, status } = update;
    if (!latestVersion || latestVersion === VERSION) return;
    if (status !== "available" && status !== "error") return;
    setUpdate({ status: "downloading", message: null, hidden: false });
    for (const downloadPercent of [null, 20, 60, 100]) {
      setUpdate({ downloadPercent });
      await wait(400);
    }
    setUpdate(refusal
      ? { status: "error", message: refusal, downloadPercent: null }
      : { status: "ready", downloadPercent: null });
    refusal = undefined;
  }

  let network: TorrentState = { ...noNetwork, ...scenario.network };
  function setNetwork(change: Partial<TorrentState>) {
    network = { ...network, ...change };
    emit({ type: "torrentStateChanged", state: network });
  }
  /** A proxy whose name begins with "dead" never answers. */
  async function checkProxy() {
    setNetwork({ proxy: "checking" });
    await wait(300);
    if (network.proxy !== "checking") return;
    setNetwork({ proxy: network.proxyHost?.startsWith("dead") ? "fails" : "works" });
  }

  // The lists, as far as they were read

  const readLists = scenario.lists ?? { titles: ALL_TITLES };
  let listTitles = readLists.titles;
  let listsState: ListsState = readLists.state ?? "ready";
  if (readLists.later) {
    const { afterMs, titles: all } = readLists.later;
    void wait(afterMs).then(() => {
      [listTitles, listsState] = [all, "ready"];
      emit({ type: "listsChanged" });
    });
  }

  function inLists(text: string): MetaPreview[] {
    const words = text.toLowerCase().split(/\s+/).filter(Boolean);
    if (text.trim().length < 2) return [];
    return listTitles.filter(({ name }) => {
      const parts = name.toLowerCase().split(" ");
      return words.every((word) => parts.some((part) => part.startsWith(word)));
    });
  }

  let searchText = "";
  const isShown = ({ kind, id }: MetaPreview) =>
    inLists(searchText).some((other) => other.kind === kind && other.id === id);

  // Rows

  const current: Record<"home" | "search", string> = { home: "", search: "" };

  function rows(page: "home" | "search", requestId: string): CatalogRow[] {
    current[page] = requestId;
    return catalogs().map((catalog, index) => {
      const row: CatalogRow = {
        rowId: `${catalog.installId}:${index}`, installId: catalog.installId,
        addonName: catalog.addonName, catalogName: catalog.name, kind: catalog.kind,
        catalogId: catalog.id, status: "loading", items: [], message: null,
      };
      const plan = plans[index];
      if (plan) void fill(page, requestId, row, plan);
      return row;
    });
  }

  async function fill(
    page: "home" | "search", requestId: string, row: CatalogRow, plan: RowPlan,
  ) {
    await wait(plan.afterMs);
    if (current[page] !== requestId) return;
    const all = plan.items ?? [];
    const items = page === "search" ? all.filter((item) => !isShown(item)) : all;
    const status = plan.error ? "error" : all.length ? "ready" : "empty";
    const filled: CatalogRow = { ...row, status, items, message: plan.error ?? null };
    emit(page === "home"
      ? { type: "catalogRowChanged", requestId, row: filled }
      : { type: "searchGroupChanged", requestId, group: filled });
  }

  function retryRow(requestId: string, rowId: string) {
    const page = current.home === requestId ? "home" : "search";
    const index = Number(rowId.split(":")[1]);
    const catalog = catalogs()[index];
    if (current[page] !== requestId || !catalog) throw fail("notFound", "That row is gone.");
    const row: CatalogRow = {
      rowId, installId: catalog.installId, addonName: catalog.addonName,
      catalogName: catalog.name, kind: catalog.kind, catalogId: catalog.id, status: "loading",
      items: [], message: null,
    };
    emit(page === "home"
      ? { type: "catalogRowChanged", requestId, row }
      : { type: "searchGroupChanged", requestId, group: row });
    void fill(page, requestId, row, { afterMs: 400, items: titles(index * 10, 12) });
  }

  let listFailed = false;
  async function getCatalog(skip: number, kind: string): Promise<Reply> {
    const mode = scenario.discover ?? "endless";
    const size = 24;
    const page = (count: number, hasMore: boolean): Reply => ({
      type: "catalog", hasMore, nextSkip: skip + count,
      items: Array.from({ length: count }, (_, n) =>
        kind === "series" ? series(skip + n) : title(skip + n)),
    });
    if (mode === "never" || (mode === "stuckOnMore" && skip > 0)) await wait(Infinity);
    await wait(300);
    if (mode === "error" && !listFailed) {
      listFailed = true;
      throw fail("unreachable", "The addon replied with error 503.", true);
    }
    if (mode === "empty") return page(0, false);
    return mode === "ends" ? page(9, false) : page(size, true);
  }

  // Titles

  function preview(kind: string, id: string): MetaPreview {
    const number = Number(id.slice(1)) || 1;
    const found = scenario.title ?? (kind === "series" ? series(number) : title(number));
    return scenario.shown ? { ...found, imdbRating: null } : found;
  }

  /** Without details, only the name is known. */
  const saving = ({ metaKind, metaId, name }: { metaKind: string; metaId: string; name: string }) =>
    scenario.meta ? { ...preview(metaKind, metaId), name, poster: null } : preview(metaKind, metaId);

  function shelfChanged(kind: string, id: string) {
    emit({ type: "titleStateChanged", state: shelf.state(kind, id) });
    emit({
      type: "libraryChanged", library: shelf.library(), continueWatching: shelf.continueWatching(),
    });
  }

  /** Saves how far the video was watched. */
  function record() {
    const { title: playing, positionMs, durationMs } = player;
    if (!playing || !durationMs || player.phase === "failed") return;
    const { metaKind, metaId, videoId } = playing;
    shelf.record(preview(metaKind, metaId), videoId, positionMs, durationMs);
    shelfChanged(metaKind, metaId);
  }

  let detailsFailed = false;
  async function getMeta(kind: string, id: string): Promise<Reply> {
    if (scenario.meta === "never") await wait(Infinity);
    await wait(250);
    if (scenario.meta === "gone" || (scenario.meta === "error" && !detailsFailed)) {
      detailsFailed = true;
      noDetails = true;
      throw fail("notFound", "Details about this title were not found.", true);
    }
    noDetails = false;
    if (scenario.meta === "fromList" || scenario.meta === "incomplete") {
      const incomplete = scenario.meta === "incomplete";
      return { type: "meta", meta: { ...fromList(preview(kind, id)), incomplete } };
    }
    return { type: "meta", meta: { ...details(preview(kind, id)), ...scenario.more } };
  }

  const use = (): TorrentUse => settings.torrents.useTorrents;
  /** Whether Play may start it without a question. */
  const startable = (source: Source) =>
    playable(source) && !source.youtubeId && !source.destination && (source.kind !== "torrent" || use() === "on");

  const sessions = new Map<string, StreamSession & { metaId: string; metaKind: string }>();
  let sessionCount = 0;
  /** Without details nobody knows the first episode, and the series itself has no sources. */
  let noDetails = false;
  let asked: SourcePlan[] = [];

  function change(sessionId: string, update: (session: StreamSession) => Partial<StreamSession>) {
    const known = sessions.get(sessionId);
    if (!known) return;
    const next = { ...known, ...update(known), revision: known.revision + 1 };
    next.streams = next.streams.map((s) => ({ ...s, hiddenBy: hiddenBy(s, filters, use()) }));
    const { addons, streams } = next;
    const enough = addons.some((a) => a.status === "skipped");
    next.phase = addons.some((a) => a.status === "waiting")
      ? "fetching" : enough ? "enough" : "complete";
    next.hiddenCount = streams.filter((s) => s.hiddenBy).length;
    next.pickedStreamId = streams.find(startable)?.streamId ?? null;
    sessions.set(sessionId, next);
    emit({ type: "streamSessionChanged", session: view(next) });
  }

  function open(metaKind: string, metaId: string, videoId: string | null): StreamSession {
    const sessionId = `session-${++sessionCount}`;
    asked = scenario.asked ?? NORMAL_SOURCES();
    const unknown = metaKind === "series" && noDetails && !videoId;
    if (unknown) asked = asked.map((plan) => ({ ...plan, status: "empty" }));
    const first = metaKind === "series" && !unknown ? shelf.toOpen(metaKind, metaId) : metaId;
    sessions.set(sessionId, {
      sessionId, metaId, metaKind, revision: 0, videoId: videoId ?? first,
      phase: asked.some((plan) => plan.status !== "unsupported") ? "fetching" : "complete",
      streams: [], hiddenCount: 0, pickedStreamId: null,
      addons: asked.map(({ installId, name, status }) => ({
        installId, name, count: 0, elapsedMs: null, message: null,
        status: status === "unsupported" ? "unsupported" : "waiting",
      })),
    });
    for (const plan of asked) if (plan.status !== "unsupported") void answer(sessionId, plan);
    return view(sessions.get(sessionId)!);
  }

  async function answer(sessionId: string, plan: SourcePlan) {
    if (plan.status === "waiting") return;
    await wait(plan.afterMs);
    const streams = plan.status === "done" ? (plan.streams ?? []) : [];
    change(sessionId, (session) => ({
      // Like the app: playable sources first, the more lines the better.
      streams: [...session.streams.map((s) => s.name !== plan.also ? s : {
        ...s, addonNames: [...s.addonNames, plan.name], reasons: [...s.reasons, ALSO],
      }), ...streams].sort((a, b) => rank(a) - rank(b)),
      addons: session.addons.map((a) => a.installId === plan.installId
        ? { ...a, status: plan.status, count: streams.length, elapsedMs: plan.afterMs,
          message: plan.message ?? null }
        : a),
    }));
  }

  /** What an addon that failed or was skipped finds when asked again. */
  function askAgain(sessionId: string, wanted: (status: string) => boolean, only?: string) {
    if (!sessions.has(sessionId)) throw fail("notFound", "This title is no longer open.");
    for (const plan of asked) {
      const known = sessions.get(sessionId)?.addons.find((a) => a.installId === plan.installId);
      if (!known || !wanted(known.status) || (only && only !== plan.installId)) continue;
      change(sessionId, (session) => ({
        addons: session.addons.map((a) => a === known ? { ...a, status: "waiting" } : a),
      }));
      const streams = plan.streams?.length ? plan.streams : SOURCES.slow();
      void answer(sessionId, { ...plan, afterMs: 500, status: "done", streams, message: "" });
    }
  }

  // Player

  let player: PlayerSnapshot = { ...idlePlayer, revision: 0 };
  /** Changes with every new start, so that steps of an older one do nothing. */
  let start = 0;
  let clock: ReturnType<typeof setInterval> | undefined;

  function setPlayer(update: Partial<PlayerSnapshot>) {
    player = { ...player, ...update, revision: player.revision + 1 };
    const runs = player.phase === "playing" || player.phase === "switching";
    if (runs && !clock) clock = setInterval(tick, TICK_MS);
    if (!runs && clock) {
      clearInterval(clock);
      clock = undefined;
    }
    emit({ type: "playerChanged", player });
  }

  function tick() {
    if (player.paused) return;
    const positionMs = Math.min(player.positionMs + TICK_MS * player.speed, FILM_MS);
    const update: Partial<PlayerSnapshot> = {
      positionMs, bufferedMs: Math.min(positionMs + 90_000, FILM_MS),
    };
    const next = player.next;
    if (next?.startsInMs != null) {
      const startsInMs = Math.max(0, next.startsInMs - TICK_MS);
      update.next = { ...next, startsInMs };
      if (startsInMs === 0) return void playEpisode(1);
    }
    if (positionMs === FILM_MS) update.phase = "ended";
    setPlayer(update);
    if (update.phase) record();
  }

  function describe(sessionId: string): Partial<PlayerSnapshot> {
    const session = sessions.get(sessionId);
    if (!session) throw fail("notFound", "This title is no longer open.");
    const { metaId, metaKind, videoId } = session;
    const meta = details(preview(metaKind, metaId));
    const index = meta.videos.findIndex((video) => video.id === videoId);
    const label = (at: number) => {
      const video = meta.videos[at];
      return video && `S${video.season} E${video.episode} · ${video.title}`;
    };
    const episode = (at: number) => {
      const video = meta.videos[at];
      return video?.season === 1
        ? { videoId: video.id, label: label(at) ?? "", offered: false, startsInMs: null } : null;
    };
    return {
      sessionId,
      title: { metaId, metaKind, videoId, name: meta.name, label: label(index) ?? null,
        artwork: meta.background },
      next: index < 0 ? null : episode(index + 1),
      previous: index < 0 ? null : episode(index - 1),
      durationMs: FILM_MS,
      qualities: QUALITIES.map((value) => {
        const available = session.streams.some((s) => startable(s) && meets(s.resolution, value));
        return { value, available, reason: available ? null : "No source at this quality" };
      }),
      audioTracks: [track(1, "English 5.1", "eng", true), track(2, "Deutsch", "ger")],
      subtitleTracks: [track(1, "English", "eng"), track(2, "English (forced)", "eng"),
        track(3, "Nederlands", "dut")],
    };
  }

  /** What waits for the user's answer about torrents. */
  let waiting: ((accepted: boolean) => void) | null = null;

  /** Never returns when something else was asked for instead of an answer. */
  function mayUseTorrents(streamId: string | null): Promise<boolean> {
    setPlayer({ torrentNotice: { streamId } });
    return new Promise((done) => (waiting = done));
  }

  function forgetQuestion() {
    waiting = null;
    if (player.torrentNotice) player = { ...player, torrentNotice: null };
  }

  function changeSettings(next: Settings) {
    const { uploadLimitKb: upload, diskLimitGb: disk } = next.torrents;
    if (upload !== null && (upload < 64 || upload > 100_000)) {
      throw fail("invalidValue", "The upload limit must be from 64 to 100000 kB/s.");
    }
    if (disk < 1 || disk > 500) {
      throw fail("invalidValue", "The disk space must be from 1 to 500 GB.");
    }
    if ([next.languages.audio, next.languages.subtitles].some((list) => list.length > 10)) {
      throw fail("invalidValue", "Choose at most 10 languages.");
    }
    settings = next;
    emit({ type: "settingsChanged", settings });
    for (const id of sessions.keys()) change(id, () => ({}));
    if (use() === "ask") return;
    const answered = waiting;
    if (player.torrentNotice) setPlayer({ torrentNotice: null });
    waiting = null;
    if (answered) return answered(use() === "on");
    if (use() === "off" && player.torrent) {
      start++;
      giveUp(null, TORRENTS_OFF);
    }
  }

  /** People who have it are found after a while. */
  async function findPeers(mine: number) {
    setPlayer({ torrent: { peers: 0, downloadBps: 0, uploadBps: 0 } });
    await wait(700);
    if (mine === start) {
      setPlayer({ torrent: { peers: 3, downloadBps: 1_200_000, uploadBps: 40_000 } });
    }
  }

  /** Goes through the same phases as the engine. */
  async function play(
    sessionId: string, streamId: string | null, quality: Quality, fromStart = false,
  ) {
    const about = describe(sessionId);
    const { metaKind = "", metaId = "", videoId = "" } = about.title ?? {};
    const watch = shelf.state(metaKind, metaId).videos[videoId];
    const mine = ++start;
    forgetQuestion();
    setPlayer({
      ...idlePlayer, revision: player.revision, volume: player.volume, muted: player.muted,
      ...about, phase: "choosing", quality, attempt: 1,
      positionMs: fromStart ? 0 : watch?.positionMs ?? 0,
      chosenByUser: streamId !== null,
    });
    const tried = new Set<string>();
    for (let attempt = 1; ; attempt++) {
      await wait(200);
      while (mine === start && sessions.get(sessionId)?.phase === "fetching"
        && !choose(sessionId, quality, tried)) await wait(100);
      if (mine !== start) return;
      const { streams } = sessions.get(sessionId) ?? { streams: [] };
      const find = () => streamId
        ? streams.find((s) => s.streamId === streamId) : choose(sessionId, quality, tried);
      let source = find();
      const torrent = source ? source.kind === "torrent" : streams.some(
        (s) => s.kind === "torrent" && playable(s));
      if (torrent && use() === "ask") {
        const accepted = await mayUseTorrents(streamId);
        if (mine !== start) return;
        if (!accepted) return giveUp(offered(sessionId, quality, tried), TORRENTS_OFF);
        source = find();
      }
      if (!source) return giveUp(offered(sessionId, quality, tried));
      setPlayer({ phase: attempt > 1 ? "fallback" : "opening", streamId: source.streamId, attempt });
      if (source.kind === "torrent") await findPeers(mine);
      await wait(500);
      if (mine !== start) return;
      if (!source.name?.includes("dead")) {
        return setPlayer({
          phase: "playing", bufferedMs: 60_000,
          timing: { ...STARTED, attempts: attempt },
        });
      }
      tried.add(source.streamId);
      const failure = { streamId: source.streamId, message: "The server replied with error 404." };
      setPlayer({ failures: [...player.failures, failure] });
      if (streamId) return giveUp(offered(sessionId, quality, tried));
    }
  }

  function giveUp(offeredStreamId: string | null, message = "No source could be played.") {
    setPlayer({
      phase: "failed", offeredStreamId, streamId: null, torrent: null,
      error: fail("nothingToPlay", message),
    });
  }

  /** Once everything has failed, the best one again. */
  const offered = (sessionId: string, quality: Quality, tried: Set<string>) =>
    (choose(sessionId, quality, tried) ?? choose(sessionId, quality, new Set()))?.streamId ?? null;

  function choose(sessionId: string, quality: Quality, tried: Set<string>) {
    const left = sessions.get(sessionId)?.streams.filter(
      (s) => startable(s) && !tried.has(s.streamId)) ?? [];
    return left.find((s) => meets(s.resolution, quality)) ?? left[0];
  }

  async function switchTo(streamId: string | undefined, quality: Quality) {
    const mine = ++start;
    forgetQuestion();
    if (player.phase === "failed" || player.phase === "ended" || player.phase === "choosing") {
      return play(player.sessionId ?? "", streamId ?? null, quality);
    }
    const source = sessions.get(player.sessionId ?? "")?.streams
      .find((s) => s.streamId === streamId);
    const torrent = source?.kind === "torrent";
    if (torrent && use() === "ask") {
      if (!(await mayUseTorrents(source.streamId)) || mine !== start) return;
    }
    setPlayer({ phase: "switching", quality, notice: null });
    await wait(600);
    if (mine !== start) return;
    if (streamId) {
      const { durationMs, timing } = player;
      setPlayer({ streamId, durationMs: null, timing: REOPENING, chosenByUser: true });
      await wait(400);
      if (mine !== start) return;
      return setPlayer({
        phase: "playing", durationMs, timing,
        torrent: torrent ? { peers: 3, downloadBps: 1_200_000, uploadBps: 40_000 } : null,
      });
    }
    setPlayer({ phase: "playing", notice: "No source at this quality." });
  }

  /** Those of an addon have to be fetched first. */
  async function showSubtitles(id: string | null) {
    const state = (to: Track["state"]) =>
      player.subtitleTracks.map((t) => (t.id === id ? { ...t, state: to } : t));
    if (id?.startsWith("offer-")) {
      const broken = player.subtitleTracks.find((t) => t.id === id)?.label.includes("broken");
      setPlayer({ subtitleTracks: state("loading") });
      await wait(400);
      if (broken) return setPlayer({ subtitleTracks: state("failed") });
      setPlayer({ subtitleTracks: state("ready") });
    }
    setPlayer({ subtitleTracks: select(player.subtitleTracks, id) });
  }

  /** Real players also need a moment, and report the old position until then. */
  async function seek(wanted: number) {
    const mine = start;
    await wait(250);
    if (mine !== start) return;
    setPlayer({
      positionMs: Math.min(wanted, FILM_MS),
      phase: player.phase === "ended" ? "playing" : player.phase,
    });
  }

  async function playEpisode(step: 1 | -1) {
    const session = sessions.get(player.sessionId ?? "");
    const index = EPISODES.findIndex((video) => video.id === session?.videoId);
    const video = EPISODES[index + step];
    if (!session || index < 0 || !video) throw fail("notFound", "There is no such episode.");
    record();
    const next = open(session.metaKind, session.metaId, video.id);
    await play(next.sessionId, null, player.quality);
  }

  if (scenario.phase) seedPlayer();
  function seedPlayer() {
    const { sessionId } = scenario.film === undefined
      ? open("series", "s2", null) : open("movie", `m${scenario.film}`, null);
    const failed = scenario.phase === "failed";
    const failure = { streamId: "gone", message: "The server replied with error 404." };
    player = {
      ...player, ...describe(sessionId), positionMs: 754_000, bufferedMs: 1_100_000, attempt: 1,
      phase: scenario.phase!,
      qualities: QUALITIES.map((value) => ({
        value, available: value !== 1440,
        reason: value === 1440 ? "No source at this quality" : null,
      })),
      timing: ["choosing", "opening", "fallback", "failed"].includes(scenario.phase!) ? null
        : STARTED,
      failures: failed ? [failure] : [],
      error: failed ? fail("nothingToPlay", "No source could be played.") : null,
      ...(scenario.phase === "choosing" || scenario.phase === "opening"
        ? { positionMs: 0, bufferedMs: 0, durationMs: null } : {}),
      ...scenario.player,
    };
    // Only a playing one moves by itself.
    if (scenario.phase === "playing") clock = setInterval(tick, TICK_MS);
  }

  // Addons

  let brokenOnce = false;
  const linkOf = (target: AddonTarget) =>
    target.type === "text" ? target.text : LISTED[target.index]!;
  function listed(link: string): ListedItem {
    const host = new URL(link).hostname.split(".")[0]!;
    const { displayUrl, name, version, description, resources, types, warnings } =
      addons.find((a) => a.displayUrl?.includes(`//${host}.`))
        ?? addon(host, host[0]!.toUpperCase() + host.slice(1));
    const installedAs = addons.find((a) => a.displayUrl === displayUrl)?.installId ?? null;
    return {
      displayUrl: displayUrl!, name, version, description, resources, types, warnings,
      installedAs,
    };
  }

  function read(text: string): Inspection & { slow: boolean } {
    const trimmed = text.trim();
    if (trimmed.startsWith("{")) {
      try {
        JSON.parse(trimmed);
      } catch {
        throw fail("badJson", "That JSON could not be read: there is a mistake at line 1, column 2.");
      }
      throw fail("manifestHasNoAddress",
        "This manifest does not say where the addon is. Paste the addon's link instead.");
    }
    let url: URL;
    try {
      url = new URL(trimmed.replace(/^stremio:/, "https:"));
    } catch {
      throw fail("badAddress", "That is not a valid address.");
    }
    if (url.href === installHosts.offline || url.hostname === "sunken.example") {
      throw fail("unreachable", "The addon could not be reached.", true);
    }
    if (url.href === installHosts.notAddon) {
      throw fail("notAManifest", "That is not an addon manifest: it has no resources.");
    }
    const displayUrl = `${url.protocol}//${url.hostname}/…/manifest.json`;
    const known = addons.find((a) => a.displayUrl === displayUrl);
    const host = url.hostname.split(".")[0] ?? "addon";
    const warnings: Warning[] = url.protocol === "http:" ? ["insecure"] : [];
    return {
      name: `${host[0]?.toUpperCase()}${host.slice(1)} Addon`, version: "2.0.1",
      description: "An addon that exists only here.", logo: null, displayUrl,
      resources: ["catalog", "stream"], types: ["movie"], warnings: scenario.shown ? warnings : [...warnings, "p2p"],
      needsConfiguration: url.href === installHosts.needsSettings,
      installedAs: known?.installId ?? null, slow: url.href === installHosts.slow,
    };
  }

  function edit(installId: string, update: Partial<AddonItem>): Reply {
    const known = addons.find((a) => a.installId === installId);
    if (!known) throw fail("notFound", "That addon is not installed.");
    const next = { ...known, ...update };
    addons = addons.map((a) => (a === known ? next : a));
    addonsChanged();
    return { type: "addon", addon: next };
  }

  function install(text: string): Reply {
    const { slow: _, needsConfiguration, installedAs, ...about } = read(text);
    if (installedAs) throw fail("alreadyInstalled", "This addon is already installed.");
    if (needsConfiguration) {
      throw fail("needsConfiguration",
        "This addon must be configured on its own page before it can be installed.");
    }
    const installId = `installed-${addons.length + 1}`;
    const added = addon(installId, about.name, { ...about, order: addons.length + 1 });
    addons = [...addons, added];
    addonsChanged();
    return { type: "addon", addon: added };
  }

  const snapshot = (): AppSnapshot => ({
    addons, catalogs: catalogs(), player, library: shelf.library(),
    continueWatching: shelf.continueWatching(), filters, settings, profiles: profileItems(),
    about: { version: VERSION, playerVersion: "preview", torrentEngineVersion: "preview" }, receivedLink, update,
    torrents: network,
  });

  async function handle(command: Command): Promise<Reply> {
    const done: Reply = { type: "done" };
    if (scenario.startError) throw fail("storage", scenario.startError);
    switch (command.type) {
      case "getSnapshot":
        return { type: "snapshot", snapshot: snapshot() };
      case "getHome":
        return { type: "home", rows: rows("home", command.requestId) };
      case "searchLists":
        await wait(readLists.answersAfterMs?.(command.text) ?? 5);
        return {
          type: "searchLists", result: { state: listsState, items: inLists(command.text) },
        };
      case "search":
        searchText = command.text;
        return {
          type: "search",
          groups: command.text.trim() ? rows("search", command.requestId) : [],
        };
      case "retryRow":
        retryRow(command.requestId, command.rowId);
        return done;
      case "getCatalog":
        return getCatalog(command.skip, command.kind);
      case "getMeta":
        return getMeta(command.kind, command.id);
      case "getTitleState": {
        const { metaKind, metaId } = command;
        return { type: "titleState", state: shelf.state(metaKind, metaId) };
      }
      case "setInLibrary":
        shelf.setInLibrary(saving(command), command.inLibrary);
        shelfChanged(command.metaKind, command.metaId);
        return done;
      case "setWatched":
        shelf.setWatched(saving(command), command.videoIds, command.watched);
        shelfChanged(command.metaKind, command.metaId);
        return done;
      case "removeFromContinue":
        shelf.hide(command.metaKind, command.metaId);
        shelfChanged(command.metaKind, command.metaId);
        return done;
      case "setFilters":
        filters = command.filters;
        filtersChanged();
        return done;
      case "createProfile":
        addProfile(command.name);
        return done;
      case "duplicateProfile":
        addProfile(command.name, content(findProfile(command.profileId)));
        return done;
      case "switchProfile":
        activate(findProfile(command.profileId));
        return done;
      case "renameProfile": {
        const profile = findProfile(command.profileId);
        profile.name = freeName(command.name, profile);
        profilesChanged();
        return done;
      }
      case "deleteProfile": {
        const gone = findProfile(command.profileId);
        if (profiles.length === 1) {
          throw fail("invalidValue", "The last profile cannot be deleted.");
        }
        profiles = profiles.filter((profile) => profile !== gone);
        const first = profileItems()[0]!;
        activate(gone === active ? findProfile(first.id) : active);
        return done;
      }
      case "exportProfile": {
        const { name } = findProfile(command.profileId);
        await wait(200);
        return { type: "savedFile", name: savedName(name, "profile.json") };
      }
      case "inspectImport": {
        const { name, addons: found } = readProfile(command.text);
        await wait(200);
        return {
          type: "importPreview", name,
          addons: found.map((a) => ({ name: a.name, included: Boolean(a.link) })),
        };
      }
      case "importProfile": {
        const { addons: found } = readProfile(command.text);
        const included = found.filter((a) => a.link);
        addProfile(command.name, {
          addons: included.map((a, at) => addon(`imported-${a.id}`, a.name, { order: at + 1 })),
          missing: found.filter((a) => !a.link).map((a) => ({ addonId: a.id, name: a.name })),
        });
        return done;
      }
      case "forgetMissing":
        active.missing = active.missing.filter((a) => a.addonId !== command.addonId);
        profilesChanged();
        return done;
      case "updateSettings":
        if (scenario.refuse) throw fail("internal", scenario.refuse);
        changeSettings(command.settings);
        return done;
      case "answerTorrentNotice":
        changeSettings({
          ...settings, torrents: { ...settings.torrents, useTorrents: command.accept ? "on" : "off" },
        });
        return done;
      case "dismissTorrentNotice": {
        if (!player.torrentNotice) return done;
        waiting = null;
        setPlayer({ torrentNotice: null });
        return player.phase === "choosing" ? handle({ type: "stop" }) : done;
      }
      case "clearHistory": {
        await handle({ type: "stop" });
        const known = [...shelf.keys()];
        shelf.clearHistory();
        for (const [kind, id] of known) shelfChanged(kind, id);
        return done;
      }
      case "clearTimings":
        starts = [];
        return done;
      case "getRecentStarts":
        return { type: "recentStarts", starts };
      case "deleteAllData":
        await handle({ type: "stop" });
        await wait(300);
        shelf.clear();
        sessions.clear();
        starts = [];
        settings = newSettings;
        network = noNetwork;
        filters = noFilters;
        addons = [];
        active = { id: "1", name: "Default", addons, filters, missing: [] };
        profiles = [active];
        setPlayer({ ...idlePlayer, revision: player.revision });
        emit({ type: "reset", snapshot: snapshot() });
        return done;
      case "setTorrentProxy": {
        const { host, port, user, password } = command;
        if (/[^\w.-]/.test(host)) {
          throw fail("invalidValue",
            "Type the proxy's address without a port, such as proxy.example or 10.0.0.2.");
        }
        if (user && !password && !network.hasPassword) {
          throw fail("invalidValue", "Type the password too.");
        }
        setNetwork({ proxyHost: host, proxyPort: port, proxyUser: user, hasPassword: !!user });
        void checkProxy();
        return done;
      }
      case "removeTorrentProxy":
        setNetwork({ ...noNetwork, engine: network.engine });
        return done;
      case "testTorrentProxy":
        await checkProxy();
        return done;
      case "dismissLink":
        receivedLink = null;
        return done;
      case "checkForUpdate":
        await checkForUpdate();
        return done;
      case "downloadUpdate":
        await downloadUpdate();
        return done;
      case "installUpdate":
        if (update.status === "ready") setUpdate({ status: "installing", hidden: false });
        return done;
      case "dismissUpdate":
        setUpdate({ hidden: true });
        return done;
      case "getNotices":
        if (scenario.noticesMissing) {
          throw fail("notFound",
            "The licences could not be read. They are also on the project's page.");
        }
        return { type: "notices", items: notices };
      case "exportLog":
        await wait(200);
        return { type: "savedFile", name: savedName("Player log", "txt") };
      case "openStreamSession":
        await wait(scenario.meta === "never" ? Infinity : 100);
        return {
          type: "session", session: open(command.metaKind, command.metaId, command.videoId),
        };
      case "loadRemaining":
        askAgain(command.sessionId, (status) => status === "skipped");
        return done;
      case "retryAddon":
        askAgain(command.sessionId, () => true, command.installId);
        return done;
      case "closeStreamSession":
        if (player.sessionId !== command.sessionId) sessions.delete(command.sessionId);
        return done;
      case "playBest":
        void play(command.sessionId, null, command.quality ?? settings.playback.quality, command.fromStart);
        return done;
      case "playStream":
        if (player.sessionId === command.sessionId) void switchTo(command.streamId, player.quality);
        else void play(command.sessionId, command.streamId, settings.playback.quality);
        return done;
      case "testSource": {
        const { sessionId, streamId } = command;
        const source = sessions.get(sessionId)?.streams.find((s) => s.streamId === streamId);
        if (!source || source.status === "testing") return done;
        const torrent = source.kind === "torrent";
        if (torrent && use() !== "on") throw fail("invalidValue", "Torrents are turned off.");
        const set = (found: Partial<Source>) => change(sessionId, ({ streams }) => ({
          streams: streams.map((s) => (s.streamId === streamId ? { ...s, ...found } : s)),
        }));
        set({ status: "testing" });
        void wait(300).then(() => set(torrent
          ? { status: "fast", peers: 8, firstPieceMs: 700 } : { status: "fast" }));
        return done;
      }
      case "setQuality": {
        const source = choose(player.sessionId ?? "", command.quality, new Set());
        const fits = source && meets(source.resolution, command.quality);
        void switchTo(fits ? source.streamId : undefined, command.quality);
        return done;
      }
      case "tryNext":
        if (player.sessionId) void play(player.sessionId, null, player.quality);
        return done;
      case "stop": {
        record();
        start++;
        waiting = null;
        const { volume, muted, revision } = player;
        setPlayer({ ...idlePlayer, volume, muted, revision });
        return done;
      }
      case "playNext":
        void playEpisode(1);
        return done;
      case "playPrevious":
        if (!player.previous) throw fail("notFound", "There is no earlier episode.");
        void playEpisode(-1);
        return done;
      case "cancelNext":
        if (player.next) setPlayer({ next: { ...player.next, offered: false, startsInMs: null } });
        return done;
      case "setPaused": {
        const { paused } = command;
        const { phase } = player;
        const plays = phase === "playing" || phase === "paused";
        setPlayer({ paused, phase: plays ? (paused ? "paused" : "playing") : phase });
        return done;
      }
      case "seek":
        void seek(command.positionMs);
        return done;
      case "setVolume":
        // Real players report it a moment later.
        void wait(100).then(() => setPlayer({ volume: command.percent }));
        return done;
      case "setMuted":
        setPlayer({ muted: command.muted });
        return done;
      case "setSpeed":
        setPlayer({ speed: command.speed });
        return done;
      case "selectAudio":
        setPlayer({ audioTracks: select(player.audioTracks, command.trackId) });
        return done;
      case "selectSubtitle":
        void showSubtitles(command.trackId);
        return done;
      case "setSubtitleDelay":
        setPlayer({ subtitleDelayMs: command.delayMs });
        return done;
      case "setSubtitleSize":
        setPlayer({ subtitleSize: command.percent });
        return done;
      case "addSubtitleFile": {
        const { name } = command;
        const id = `offer-own-${player.subtitleTracks.length}`;
        const own: Track = {
          id, label: name, language: null, selected: false, source: "yours", state: "ready",
        };
        setPlayer({ subtitleTracks: select([...player.subtitleTracks, own], id) });
        return done;
      }
      case "inspectAddon": {
        const { slow, ...inspection } = read(linkOf(command.target));
        await wait(slow ? 3000 : 400);
        return { type: "inspection", inspection };
      }
      case "installAddon":
        await wait(300);
        return install(linkOf(command.target));
      case "getAddonList": {
        await wait(400);
        if (command.id === "broken" && !brokenOnce) {
          brokenOnce = true;
          throw fail("unreachable", "The addon replied with error 500.", true);
        }
        const items = command.id === "empty" ? [] : LISTED.map(listed);
        return { type: "addonList", listId: "1", items };
      }
      case "updateAddon": {
        const { patch, installId } = command;
        const tier = patch.tier && { timeoutMs: patch.tier === "backup" ? 5000 : 3000 };
        const health = addons.find((a) => a.installId === installId)?.health;
        return edit(installId, {
          ...tier, ...patch, ...(health === "changed" ? { health: "ok" as const } : {}),
        });
      }
      case "reorderAddons": {
        const place = (a: AddonItem) => {
          const index = command.installIds.indexOf(a.installId);
          return index < 0 ? addons.length : index;
        };
        addons = [...addons].sort((a, b) => place(a) - place(b))
          .map((a, index) => ({ ...a, order: index + 1 }));
        addonsChanged();
        return done;
      }
      case "pinMetaAddon":
        addons = addons.map((a) => ({ ...a, pinnedForMeta: a.installId === command.installId }));
        addonsChanged();
        return done;
      case "openConfiguration":
      case "openLink":
        return done;
      case "refreshAddon":
        await wait(600);
        return edit(command.installId, {
          health: addons.find((a) => a.installId === command.installId)?.health ?? "ok",
        });
      case "removeAddon":
        addons = addons.filter((a) => a.installId !== command.installId);
        addonsChanged();
        return done;
    }
  }

  return {
    send: handle,
    listen(onEvent) {
      listeners.add(onEvent);
      return () => void listeners.delete(onEvent);
    },
    async setFullscreen(on) {
      fullscreenListeners.forEach((listener) => listener(on));
    },
    onFullscreen(listener) {
      fullscreenListeners.add(listener);
      return () => void fullscreenListeners.delete(listener);
    },
  };
}

function view({ metaId: _, metaKind: __, ...session }: StreamSession & {
  metaId: string; metaKind: string;
}): StreamSession {
  return session;
}

type Source = StreamSession["streams"][number];

function playable(source: Source): boolean {
  return !source.unsupportedReason && !source.hiddenBy;
}

function rank(source: Source): number {
  const elsewhere = source.youtubeId || source.destination;
  const last = !playable(source) ? 10 : elsewhere ? 8 : 0;
  return last + (source.status === "dead" ? 5 : 0) - (source.resolution === 1080 ? 1 : 0);
}

/** Only as strict as trying out the interface needs. */
function hiddenBy(source: Source, filters: Filters, torrents: TorrentUse): string | null {
  if (source.kind === "torrent" && torrents === "off") return "Torrents are off";
  const { resolution, sizeBytes, bitrateMbps, name } = source;
  const {
    minResolution, maxResolution, maxSizeBytes, minMbps, maxMbps, blockedCodecs, blockedWords,
  } = filters;
  const lines = resolution === 2160 ? "4K" : `${resolution}p`;
  if (resolution && resolution < (minResolution ?? 0)) return lines;
  if (resolution && resolution > (maxResolution ?? Infinity)) return lines;
  if (sizeBytes && sizeBytes > (maxSizeBytes ?? Infinity)) return "File size";
  if (bitrateMbps && (bitrateMbps < (minMbps ?? 0) || bitrateMbps > (maxMbps ?? Infinity))) {
    return "Bitrate";
  }
  if (blockedCodecs.includes(source.videoCodec ?? "")) return source.videoCodec;
  const word = blockedWords.find((w) => name?.toLowerCase().includes(w.toLowerCase()));
  return word ? `Blocked word: ${word}` : null;
}

function meets(resolution: number | null, quality: Quality): boolean {
  if (quality === "auto") return true;
  return quality === "lower" ? (resolution ?? 720) < 720 : resolution === quality;
}

function select(tracks: Track[], id: string | null): Track[] {
  return tracks.map((t) => ({ ...t, selected: t.id === id }));
}


