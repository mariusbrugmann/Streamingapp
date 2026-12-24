// A small addon with its own videos, for tests. It serves invented titles from this computer.
//
//   node scripts/test-addon.mjs [port]
//
// Needs ffmpeg to make the videos.

import { execFileSync } from "node:child_process";
import { createReadStream, existsSync, mkdirSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

/** Part of the addon's address, like the private keys real addons have there. */
export const KEY = "KEY-5f2b91";
export const SECONDS = 90;

const folder = join(tmpdir(), "test-addon");

function makeVideo(lines) {
  mkdirSync(folder, { recursive: true });
  const path = join(folder, `${lines}.mkv`);
  if (existsSync(path)) return path;
  const size = `${Math.round((lines * 16) / 9 / 2) * 2}x${lines}`;
  execFileSync("ffmpeg", [
    "-loglevel", "error", "-y",
    "-f", "lavfi", "-i", `testsrc2=duration=${SECONDS}:size=${size}:rate=24`,
    "-f", "lavfi", "-i", `sine=duration=${SECONDS}`,
    "-c:v", "libx264", "-preset", "ultrafast", "-g", "24", "-c:a", "aac", "-shortest", path,
  ]);
  return path;
}

const film = {
  id: "film", type: "movie", name: "Test film", releaseInfo: "2020", runtime: "2 min",
  description: "A pattern that moves.",
};
const series = {
  id: "series", type: "series", name: "Test series",
  videos: [1, 2].map((episode) => ({
    id: `series:1:${episode}`, title: `Part ${episode}`, season: 1, episode,
    released: `2020-01-0${episode}T00:00:00.000Z`,
  })),
};

function answers(origin) {
  const source = (name, path) => ({ name, url: `${origin}/${KEY}/video/${path}` });
  // The dead one looks best, so the app has to notice.
  const streams = [
    source("Dead 1080p WEB-DL cached", "gone.mkv"),
    source("Alive 1080p", "1080.mkv"),
    source("Alive 720p", "720.mkv"),
  ];
  const catalog = (type, meta) => ({
    [`/catalog/${type}/all.json`]: { metas: [meta] },
  });
  return {
    "/manifest.json": {
      id: "test.addon", version: "1.0.0", name: "Test addon", description: "For tests only.",
      types: ["movie", "series"], resources: ["catalog", "meta", "stream"],
      catalogs: [film, series].map(({ type }) => ({
        type, id: "all", name: "Everything", extra: [{ name: "search" }],
      })),
    },
    ...catalog("movie", film),
    ...catalog("series", series),
    "/meta/movie/film.json": { meta: film },
    "/meta/series/series.json": { meta: series },
    "/stream/movie/film.json": { streams },
    "/stream/series/series:1:1.json": { streams },
    "/stream/series/series:1:2.json": { streams },
  };
}

/** A search finds everything whose name contains the words. */
function search(path) {
  const [, type, text] = /^\/catalog\/(\w+)\/all\/search=(.*)\.json$/.exec(path) ?? [];
  if (!type) return undefined;
  const words = decodeURIComponent(text).toLowerCase();
  return {
    metas: [film, series].filter((m) => m.type === type && m.name.toLowerCase().includes(words)),
  };
}

function sendVideo(request, response, path) {
  const { size } = statSync(path);
  const [, from, to] = /^bytes=(\d+)-(\d*)$/.exec(request.headers.range ?? "") ?? [];
  const start = Number(from ?? 0);
  const end = Math.min(to ? Number(to) : size - 1, size - 1);
  if (start > end) return response.writeHead(416, { "Content-Range": `bytes */${size}` }).end();
  const headers = {
    "Content-Type": "video/x-matroska", "Accept-Ranges": "bytes",
    "Content-Length": end - start + 1,
  };
  if (from) headers["Content-Range"] = `bytes ${start}-${end}/${size}`;
  response.writeHead(from ? 206 : 200, headers);
  if (request.method === "HEAD") return response.end();
  const file = createReadStream(path, { start, end });
  response.on("close", () => file.destroy());
  file.pipe(response);
}

/** Returns the address to install and a function that stops the server. */
export async function startAddon(port = 7123) {
  const videos = { "1080.mkv": makeVideo(1080), "720.mkv": makeVideo(720) };
  const origin = `http://127.0.0.1:${port}`;
  const known = answers(origin);
  const server = createServer((request, response) => {
    const path = decodeURIComponent(new URL(request.url, origin).pathname);
    const inside = path.startsWith(`/${KEY}/`) ? path.slice(KEY.length + 1) : "";
    const video = videos[inside.replace(/^\/video\//, "")];
    if (video) return sendVideo(request, response, video);
    const answer = known[inside] ?? search(inside);
    response.writeHead(answer ? 200 : 404, { "Content-Type": "application/json" });
    response.end(JSON.stringify(answer ?? { error: "not found" }));
  });
  await new Promise((done, failed) => {
    server.once("error", failed);
    server.listen(port, "127.0.0.1", done);
  });
  return {
    address: `${origin}/${KEY}/manifest.json`,
    stop() {
      server.closeAllConnections();
      server.close();
    },
  };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { address } = await startAddon(Number(process.argv[2] ?? 7123));
  console.log(`Install this address in the app:\n${address}`);
}
