// Plays a torrent from the internet in the real app on Windows, and says how long it took. The
// person who starts it chooses the torrent, and answers for the right to share it.
//
//   $env:MAGNET = "magnet:?..."
//   node scripts/real-torrent.mjs path\to\streamingapp.exe folder-for-screenshots

import { createServer } from "node:http";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { setTimeout as sleep } from "node:timers/promises";
import {
  Driver, button, installAddon, moves, mustBeUnused, position, slider, wake,
} from "./drive-app.mjs";

/** What an addon would say about it, or null when it is no usable magnet link. */
export function streamOf(magnet) {
  if (!magnet?.startsWith("magnet:?")) return null;
  const parts = new URLSearchParams(magnet.slice("magnet:?".length));
  const infoHash = parts.getAll("xt")
    .map((topic) => /^urn:btih:([0-9a-f]{40})$/i.exec(topic)?.[1]).find(Boolean)?.toLowerCase();
  if (!infoHash) return null;
  const trackers = parts.getAll("tr").map((tracker) => `tracker:${tracker}`);
  return { name: "The torrent", infoHash, sources: [...trackers, `dht:${infoHash}`] };
}

async function serve(stream) {
  const film = { id: "chosen", type: "movie", name: "Chosen film" };
  const answers = {
    "/manifest.json": {
      id: "test.real", version: "1.0.0", name: "Real torrent", types: ["movie"],
      resources: ["catalog", "meta", "stream"], catalogs: [{ type: "movie", id: "all", name: "All" }],
    },
    "/catalog/movie/all.json": { metas: [film] },
    "/meta/movie/chosen.json": { meta: film },
    "/stream/movie/chosen.json": { streams: [stream] },
  };
  const server = createServer((request, response) => {
    const answer = answers[request.url];
    response.writeHead(answer ? 200 : 404, { "Content-Type": "application/json" });
    response.end(JSON.stringify(answer ?? {}));
  });
  await new Promise((done) => server.listen(7124, "127.0.0.1", done));
  return server;
}

async function main() {
  const stream = streamOf(process.env.MAGNET);
  if (!stream) throw new Error("This is no magnet link with a usual (v1) hash.");
  const [path, out] = process.argv.slice(2).map((argument) => resolve(argument));
  mustBeUnused();
  const app = new Driver(path, out);
  const server = await serve(stream);
  const source = (page) => page.getByRole("list", { name: "Sources" }).getByRole("listitem").first();
  try {
    const page = await app.launch();
    await app.step("installs the addon", () =>
      installAddon(page, "http://127.0.0.1:7124/manifest.json", "Real torrent"));
    await app.step("tests the torrent", async () => {
      await page.getByRole("link", { name: "Home" }).click();
      await page.getByRole("link", { name: /^Chosen film/ }).first().click({ timeout: 10_000 });
      await button(page, "Test").click({ timeout: 10_000 });
      const asked = Date.now();
      await button(page.getByRole("dialog"), "Use torrents").click();
      const result = source(page).getByText(/^(Fast|Slow|No answer yet|Does not work)/);
      await result.waitFor({ timeout: 30_000 });
      console.log(`MEASURED ${await result.innerText()}, after ${Date.now() - asked} ms`);
      app.look("tested");
    });
    await app.step("plays it", async () => {
      const pressed = Date.now();
      await button(page, "Play").click();
      await page.waitForSelector("html.video", { state: "attached", timeout: 90_000 });
      console.log(`MEASURED first picture: ${Date.now() - pressed} ms`);
      await moves(page, 30_000);
      app.look("plays");
    });
    await app.step("jumps to the middle", async () => {
      await wake(page);
      const bar = await slider(page).boundingBox();
      await page.mouse.click(bar.x + bar.width / 2, bar.y + bar.height / 2);
      const jumped = Date.now();
      await sleep(1000);
      await moves(page, 90_000);
      console.log(`MEASURED after the jump: ${Date.now() - jumped} ms, at ${await position(page)} s`);
      await button(page, "Sources").click();
      console.log(`MEASURED ${await page.getByText(/^\d+ peers?, /).innerText()}`);
      app.look("middle");
    });
    await app.close();
  } finally {
    app.kill();
    server.close();
  }
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  await main();
  process.exit();
}
