import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { createClient, type Client } from "../src/index.ts";
import { mockTransport, scenarios, type ScenarioName } from "../src/mock/index.ts";

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

async function start(name: ScenarioName): Promise<Client> {
  const client = createClient(mockTransport(name));
  await vi.advanceTimersByTimeAsync(50);
  return client;
}

/** Opens what the scenario's page would open. */
async function visit(client: Client, route: string) {
  const [, page, first = "", second = ""] = route.split("/").map(decodeURIComponent);
  const ignore = () => {};
  if (page === "") client.getHome().catch(ignore);
  if (page === "search") client.search(first).catch(ignore);
  if (page === "title") {
    const video = route.split("/")[4] ?? null;
    client.getMeta(first, second).catch(ignore);
    client.openStreamSession(first, second, video, "Title").catch(ignore);
  }
  await vi.advanceTimersByTimeAsync(4000);
}

test("every scenario starts and reaches its state", async () => {
  for (const [name, scenario] of Object.entries(scenarios)) {
    const client = await start(name as ScenarioName);
    await visit(client, scenario.route);
    expect(client.state().startError?.message, name).toBe(scenario.startError);
    expect(client.state().ready, name).toBe(!scenario.startError);
    if (scenario.phase) expect(client.state().player.phase, name).toBe(scenario.phase);
    if (scenario.rows) {
      const { page, statuses } = scenario.rows;
      const seen = client.state().rows[page]?.map((row) => row.status);
      expect(seen, name).toEqual(statuses);
    }
    if (scenario.sources) {
      const session = Object.values(client.state().sessions)[0];
      expect(session?.phase, name).toBe(scenario.sources.phase);
      expect(session?.addons.map((addon) => addon.status), name).toEqual(scenario.sources.addons);
    }
  }
});

async function playing(client: Client) {
  const session = await soon(client.openStreamSession("movie", "m1", null, "Film"));
  await vi.advanceTimersByTimeAsync(3000);
  await client.playBest(session.sessionId, null);
  expect(client.state().player.phase).toBe("choosing");
  await vi.advanceTimersByTimeAsync(2000);
  return session.sessionId;
}

async function soon<T>(result: Promise<T>): Promise<T> {
  await vi.advanceTimersByTimeAsync(1000);
  return result;
}

test("the mock plays, pauses, seeks, switches and fails like the engine", async () => {
  const client = await start("home");
  const player = () => client.state().player;
  const sessionId = await playing(client);
  expect(player().phase).toBe("playing");
  expect(player().title?.name).toBeTruthy();
  const before = player().positionMs;
  await vi.advanceTimersByTimeAsync(2000);
  expect(player().positionMs - before).toBeGreaterThanOrEqual(1500);
  expect(player().positionMs - before).toBeLessThanOrEqual(2500);

  await client.setPaused(true);
  const paused = player().positionMs;
  await vi.advanceTimersByTimeAsync(2000);
  expect(player()).toMatchObject({ phase: "paused", paused: true, positionMs: paused });
  await client.setPaused(false);

  await client.seek(600_000);
  await vi.advanceTimersByTimeAsync(300);
  expect(player().positionMs).toBeGreaterThanOrEqual(600_000);

  const first = player().streamId;
  await client.setQuality(720);
  expect(player().phase).toBe("switching");
  await vi.advanceTimersByTimeAsync(2000);
  expect(player().phase).toBe("playing");
  expect(player().streamId).not.toBe(first);
  expect(player().positionMs).toBeGreaterThanOrEqual(600_000);

  const dead = client.state().sessions[sessionId]?.streams.find((s) => s.name?.includes("dead"));
  await client.stop();
  expect(player()).toMatchObject({ phase: "idle", sessionId: null, title: null });
  await client.playStream(sessionId, dead?.streamId ?? "");
  await vi.advanceTimersByTimeAsync(2000);
  expect(player().phase).toBe("failed");
  expect(player().offeredStreamId).toBeTruthy();
  await client.tryNext();
  await vi.advanceTimersByTimeAsync(2000);
  expect(player().phase).toBe("playing");
});

test("the mock goes by the playback settings", async () => {
  const client = await start("home");
  const { playback, ...others } = client.state().settings;
  await client.updateSettings({ ...others, playback: { ...playback, quality: 720 } });
  const sessionId = await playing(client);
  const { quality, streamId } = client.state().player;
  expect(quality).toBe(720);
  const source = client.state().sessions[sessionId]!.streams.find((s) => s.streamId === streamId);
  expect(source?.resolution).toBe(720);
  const many = { ...others, playback, languages: {
    ...others.languages, audio: Array.from({ length: 11 }, () => "eng"),
  } };
  const refused = client.updateSettings(many).catch((error: unknown) => error);
  expect(await soon(refused)).toMatchObject({ code: "invalidValue" });
});

test("the mock keeps profiles apart, like the app", async () => {
  const client = await start("home");
  const { state } = client;
  const names = () => state().profiles.map((p) => `${p.active ? "*" : ""}${p.name} ${p.addonCount}`);
  const count = state().addons.length;
  expect(names()).toEqual([`*Default ${count}`]);
  await client.setFilters({ ...state().filters, maxResolution: 1080 });
  await client.createProfile(" Kids ");
  expect(names()).toEqual([`Default ${count}`, "*Kids 0"]);
  expect(state().addons).toEqual([]);
  expect(state().filters.maxResolution).toBeNull();
  const first = state().profiles[0]!;
  expect(first.onlyHere).toHaveLength(count);
  await client.switchProfile(first.id);
  expect(state().addons).toHaveLength(count);
  expect(state().filters.maxResolution).toBe(1080);
  await client.duplicateProfile(first.id, "Copy");
  expect(names()).toEqual([`*Copy ${count}`, `Default ${count}`, "Kids 0"]);
  expect(await client.renameProfile(first.id, "copy").catch((error: unknown) => error))
    .toMatchObject({ code: "invalidValue" });

  expect(await soon(client.exportProfile(first.id, false))).toBe("Default.profile.json");
  const file = JSON.stringify({ kind: "media-client-profile", version: 1, name: "From afar",
    addons: [{ id: "a", name: "A", link: "https://a.example" }, { id: "b", name: "B" }] });
  expect(await soon(client.inspectImport(file))).toEqual({
    name: "From afar", addons: [{ name: "A", included: true }, { name: "B", included: false }],
  });
  await client.importProfile(file, "From afar");
  expect(state().addons.map((a) => a.name)).toEqual(["A"]);
  const active = () => state().profiles.find((p) => p.active)!;
  expect(active().missing).toEqual([{ addonId: "b", name: "B" }]);
  await client.forgetMissing("b");
  expect(active().missing).toEqual([]);
  await client.deleteProfile(active().id);
  expect(names()[0]).toBe(`*Copy ${count}`);
});

test("the mock forgets what it is told to", async () => {
  const client = await start("home-continue");
  const { state } = client;
  const kept = state().library.length;
  expect(state().continueWatching.length).toBeGreaterThan(0);
  await client.clearHistory();
  expect([state().continueWatching.length, state().library.length]).toEqual([0, kept]);
  expect(await soon(client.exportLog())).toBe("Player log.txt");
  expect(await soon(client.exportLog())).toBe("Player log (2).txt");
  await soon(client.deleteAllData());
  expect([state().library, state().addons, await client.getRecentStarts()]).toEqual([[], [], []]);
  expect(state().profiles.map((p) => p.name)).toEqual(["Default"]);
});

test("the mock installs only what was reviewed", async () => {
  const client = await start("addons-none");
  const text = "https://good.example/manifest.json";
  const seen = await soon(client.inspectAddon({ type: "text", text }));
  expect(client.state().addons).toEqual([]);
  await soon(client.installAddon({ type: "text", text }));
  expect(client.state().addons.map((addon) => addon.name)).toEqual([seen.name]);
  const again = client.installAddon({ type: "text", text }).catch((error: unknown) => error);
  expect(await soon(again)).toMatchObject({ code: "alreadyInstalled" });
});

test("the mock asks before the first torrent, like the engine", async () => {
  const client = await start("sources-torrents");
  const player = () => client.state().player;
  const { sessionId } = await soon(client.openStreamSession("movie", "m1", null, "Film"));
  await vi.advanceTimersByTimeAsync(2000);
  await client.playBest(sessionId, null);
  await vi.advanceTimersByTimeAsync(5000);
  expect(player()).toMatchObject({ phase: "choosing", torrentNotice: { streamId: null } });
  await client.dismissTorrentNotice();
  expect(player()).toMatchObject({ phase: "idle", torrentNotice: null });
  expect(client.state().settings.torrents.useTorrents).toBe("ask");

  const id = client.state().sessions[sessionId]!.streams[1]!.streamId;
  await client.playStream(sessionId, id);
  await vi.advanceTimersByTimeAsync(5000);
  expect(player().torrentNotice).toEqual({ streamId: id });
  await client.answerTorrentNotice(true);
  await vi.advanceTimersByTimeAsync(300);
  expect(player()).toMatchObject({ phase: "opening", torrentNotice: null, torrent: { peers: 0 } });
  await vi.advanceTimersByTimeAsync(3000);
  expect(player()).toMatchObject({ phase: "playing", streamId: id, torrent: { peers: 3 } });
  const { torrents, ...others } = client.state().settings;
  await client.updateSettings({ ...others, torrents: { ...torrents, useTorrents: "off" } });
  expect(player().phase).toBe("failed");
  expect(client.state().sessions[sessionId]!.hiddenCount).toBe(2);
});
