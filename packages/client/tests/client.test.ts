import { expect, test, vi } from "vitest";
import { createClient, type Transport } from "../src/index.ts";
import type {
  AppEvent, CatalogRow, Command, PlayerSnapshot, Reply, StreamSession,
} from "../src/index.ts";
import { idlePlayer, newSettings, noFilters, noNetwork, noUpdate } from "../src/store.ts";

type Answer = (command: Command) => Reply | Promise<Reply>;

/** A connection whose replies and events the test controls. */
function wire(answer: Answer) {
  const sent: Command[] = [];
  let listener: (event: AppEvent) => void = () => {};
  const transport: Transport = {
    send: async (command) => {
      sent.push(command);
      if (command.type === "getSnapshot") {
        return { type: "snapshot", snapshot: {
          addons: [], catalogs: [], player: idlePlayer, library: [], continueWatching: [],
          filters: noFilters, settings: newSettings, profiles: [],
          about: { version: "1", playerVersion: "2", torrentEngineVersion: "3" }, receivedLink: null, update: noUpdate,
          torrents: noNetwork,
        } };
      }
      return answer(command);
    },
    listen: (onEvent) => {
      listener = onEvent;
      return () => {};
    },
    setFullscreen: async () => {},
    onFullscreen: () => () => {},
  };
  const client = createClient(transport);
  return { client, sent, say: (event: AppEvent) => listener(event) };
}

function session(sessionId: string, revision: number): StreamSession {
  return {
    sessionId, revision, videoId: "v", phase: "fetching", addons: [], streams: [],
    hiddenCount: 0, pickedStreamId: null,
  };
}

function player(sessionId: string | null, revision: number): PlayerSnapshot {
  return { ...idlePlayer, sessionId, revision };
}

function row(rowId: string, status: CatalogRow["status"]): CatalogRow {
  return {
    rowId, status, installId: "i", addonName: "A", catalogName: "C", kind: "movie",
    catalogId: "c", items: [], message: null,
  };
}

test("the player gets commands one after the other", async () => {
  const waiting: (() => void)[] = [];
  const { client, sent } = wire((command) => new Promise((resolve, reject) => {
    const fails = command.type === "setPaused";
    waiting.push(() => fails ? reject(new Error("no")) : resolve({ type: "done" }));
  }));
  const types = () => sent.map((c) => c.type).filter((type) => type !== "getSnapshot");
  const all = [client.setPaused(true), client.setVolume(90), client.stop()];
  const failed = expect(all[0]).rejects.toMatchObject({ code: "internal" });
  await vi.waitFor(() => expect(types()).toEqual(["setPaused"]));
  // One that fails does not hold up the rest.
  waiting.shift()!();
  await vi.waitFor(() => expect(types()).toEqual(["setPaused", "setVolume"]));
  // Others do not wait for the player.
  void client.refreshAddon("a");
  await vi.waitFor(() => expect(types()).toContain("refreshAddon"));
  expect(types()).not.toContain("stop");
  waiting.shift()!();
  await vi.waitFor(() => expect(types()).toContain("stop"));
  waiting.pop()!();
  await failed;
  await all[2];
});

test("keeps the newest revision whichever arrives first", async () => {
  const { client, say } = wire(() => {
    say({ type: "streamSessionChanged", session: session("s", 5) });
    return { type: "session", session: session("s", 3) };
  });
  await client.openStreamSession("movie", "m", null, "Film");
  expect(client.state().sessions["s"]?.revision).toBe(5);
  say({ type: "streamSessionChanged", session: session("s", 4) });
  expect(client.state().sessions["s"]?.revision).toBe(5);
  say({ type: "playerChanged", player: player("s", 9) });
  say({ type: "playerChanged", player: player(null, 8) });
  expect(client.state().player.sessionId).toBe("s");
});

test("an event before its reply is not lost", async () => {
  const { client, say } = wire((command) => {
    if (command.type !== "getHome") throw new Error("unexpected");
    const { requestId } = command;
    say({ type: "catalogRowChanged", requestId, row: row("b", "ready") });
    return { type: "home", rows: [row("a", "loading"), row("b", "loading")] };
  });
  await client.getHome();
  expect(client.state().rows["home"]?.map((r) => r.status)).toEqual(["loading", "ready"]);
});

test("ignores rows of a replaced request", async () => {
  const release: ((reply: Reply) => void)[] = [];
  const { client, sent, say } = wire(() => new Promise<Reply>((done) => release.push(done)));
  const first = client.search("ol");
  const second = client.search("old");
  release[1]?.({ type: "search", groups: [row("new", "loading")] });
  await second;
  release[0]?.({ type: "search", groups: [row("old", "loading")] });
  await first;
  const requestId = (command: Command | undefined) =>
    command?.type === "search" ? command.requestId : "";
  const [one, two] = sent.filter((c) => c.type === "search");
  say({ type: "searchGroupChanged", requestId: requestId(one), group: row("new", "error") });
  expect(client.state().rows["search"]).toEqual([row("new", "loading")]);
  say({ type: "searchGroupChanged", requestId: requestId(two), group: row("new", "ready") });
  expect(client.state().rows["search"]).toEqual([row("new", "ready")]);
});

test("forgets all but the four newest sessions, never the playing one", () => {
  const { client, say } = wire(() => ({ type: "done" }));
  say({ type: "playerChanged", player: player("s0", 1) });
  for (let n = 0; n < 7; n++) say({ type: "streamSessionChanged", session: session(`s${n}`, 1) });
  expect(Object.keys(client.state().sessions).sort()).toEqual(["s0", "s3", "s4", "s5", "s6"]);
});

test("a session keeps its place while it is still changing", () => {
  const { client, say } = wire(() => ({ type: "done" }));
  for (let n = 0; n < 4; n++) say({ type: "streamSessionChanged", session: session(`s${n}`, 1) });
  say({ type: "streamSessionChanged", session: session("s0", 2) });
  say({ type: "streamSessionChanged", session: session("s4", 1) });
  expect(Object.keys(client.state().sessions).sort()).toEqual(["s0", "s2", "s3", "s4"]);
});

test("turns a rejected command into an AppError", async () => {
  const known = { code: "notFound", message: "Gone.", retryable: false };
  const { client } = wire(() => Promise.reject(known));
  await expect(client.stop()).rejects.toEqual(known);
  for (const odd of [new Error("x"), "text", null]) {
    const { client } = wire(() => Promise.reject(odd));
    await expect(client.stop()).rejects.toMatchObject({ code: "internal", retryable: false });
  }
});

test("a change to the addons beats an older snapshot", async () => {
  const { client, say } = wire(() => ({ type: "done" }));
  expect(client.state().ready).toBe(false);
  const listener = vi.fn();
  client.subscribe(listener);
  const catalog = {
    installId: "i", addonName: "A", name: "C", kind: "movie", id: "c", genres: [],
    needsGenre: false, canSkip: false,
  };
  say({ type: "addonsChanged", addons: [], catalogs: [catalog] });
  await vi.waitFor(() => expect(client.state().ready).toBe(true));
  expect(client.state().catalogs).toEqual([catalog]);
  expect(listener).toHaveBeenCalledTimes(2);
});

test("older news about a title is dropped", async () => {
  const state = (inLibrary: boolean) =>
    ({ metaKind: "movie", metaId: "m", inLibrary, videos: {} });
  let reply: (reply: Reply) => void = () => {};
  const { client, say } = wire(() => new Promise((done) => (reply = done)));
  const asked = client.getTitleState("movie", "m");
  say({ type: "titleStateChanged", state: state(true) });
  reply({ type: "titleState", state: state(false) });
  await asked;
  expect(client.state().titles["movie/m"]?.inLibrary).toBe(true);
  // Without news, the answer counts.
  const again = client.getTitleState("movie", "m");
  reply({ type: "titleState", state: state(false) });
  await again;
  expect(client.state().titles["movie/m"]?.inLibrary).toBe(false);
});

test("a library that changes before the app's first answer is kept", async () => {
  const { client, say } = wire(() => ({ type: "done" }));
  const filters = { ...noFilters, blockedWords: ["dubbed"] };
  say({ type: "filtersChanged", filters });
  await vi.waitFor(() => expect(client.state().ready).toBe(true));
  expect(client.state().filters).toBe(filters);
});

test("a reset forgets everything, whatever the first answer says", async () => {
  const { client, say } = wire(() => ({ type: "home", rows: [row("old", "ready")] }));
  await client.getHome();
  say({ type: "streamSessionChanged", session: session("s", 1) });
  say({ type: "titleStateChanged", state: { metaKind: "movie", metaId: "m", inLibrary: true, videos: {} } });
  say({ type: "playerChanged", player: player("s", 7) });
  const about = { version: "3", playerVersion: "4", torrentEngineVersion: "5" };
  say({ type: "reset", snapshot: {
    addons: [], catalogs: [], player: player(null, 8), library: [], continueWatching: [],
    filters: noFilters, settings: newSettings, profiles: [], about,
    receivedLink: null, update: noUpdate, torrents: noNetwork,
  } });
  await new Promise((done) => setTimeout(done));
  const state = client.state();
  expect([state.rows, state.sessions, state.titles]).toEqual([{}, {}, {}]);
  expect([state.player.sessionId, state.ready, state.about]).toEqual([null, true, about]);
  // Rows of the old addons are late.
  const old = client.state().rows;
  say({ type: "catalogRowChanged", requestId: "home-1", row: row("old", "error") });
  expect(client.state().rows).toBe(old);
});

test("only the last search of the lists counts", async () => {
  const release: ((reply: Reply) => void)[] = [];
  const { client, say } = wire(() => new Promise<Reply>((done) => release.push(done)));
  const result = (state: "reading" | "ready"): Reply =>
    ({ type: "searchLists", result: { state, items: [] } });
  const first = client.searchLists("ol");
  const second = client.searchLists("old");
  release[1]?.(result("ready"));
  release[0]?.(result("reading"));
  await Promise.all([first, second]);
  expect(client.state().listSearch).toEqual({ text: "old", state: "ready", items: [] });
  const { listsVersion } = client.state();
  say({ type: "listsChanged" });
  expect(client.state().listsVersion).not.toBe(listsVersion);
});
