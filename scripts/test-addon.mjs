// A small addon with its own videos, for tests. It serves invented titles from this computer.
//
//   node scripts/test-addon.mjs [port] [seed]
//
// Needs ffmpeg to make the videos. With the program "seed", one more film is offered as a torrent:
// cargo build -p torrent-engine --example seed

import { execFileSync, spawn } from "node:child_process";
import {
  copyFileSync, createReadStream, existsSync, mkdirSync, readFileSync, statSync, writeFileSync,
} from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { Transform } from "node:stream";
import { setTimeout as sleep } from "node:timers/promises";
import { fileURLToPath } from "node:url";

/** Part of the addon's address, like the private keys real addons have there. */
export const KEY = "KEY-5f2b91";
/** The app remembers no position in videos under 3 minutes. */
export const SECONDS = 200;
/** Films that only measure how quickly they start: from "timed01" on. */
export const STARTS = 31;
/** 50 Mbps, in bytes per millisecond. */
const SPEED = 50_000 / 8;
/** What the shared file is called. The app has no reason to write it anywhere. */
export const TORRENT_NAME = "NAME-8c31d0";
/** In bytes per second: enough to play, and slow enough to still be busy a while later. */
const SEED_SPEED = 3_000_000;

const folder = join(tmpdir(), "test-addon");

function makeVideo(lines, seconds = SECONDS) {
  mkdirSync(folder, { recursive: true });
  const path = join(folder, `${lines}-${seconds}.mkv`);
  if (existsSync(path)) return path;
  const size = `${Math.round((lines * 16) / 9 / 2) * 2}x${lines}`;
  execFileSync("ffmpeg", [
    "-loglevel", "error", "-y",
    "-f", "lavfi", "-i", `testsrc2=duration=${seconds}:size=${size}:rate=24`,
    "-f", "lavfi", "-i", `sine=duration=${seconds}`,
    "-c:v", "libx264", "-preset", "ultrafast", "-g", "24", "-c:a", "aac", "-shortest", path,
  ]);
  return path;
}

/** Films in the formats that people meet: how to make the picture and the sound, and subtitles. */
export const FORMATS = {
  "HEVC and AC3": ["libx265", "ac3", "ass"],
  "AV1 and Opus": ["libaom-av1", "libopus", "srt"],
  "VP9 and FLAC": ["libvpx-vp9", "flac", null],
  "H.264 and DTS": ["libx264", "dca", "ass"],
  "MPEG-2 and E-AC3": ["mpeg2video", "eac3", "srt"],
};

function makeFormat([picture, sound, subtitle]) {
  mkdirSync(folder, { recursive: true });
  const path = join(folder, `${picture}-${sound}.mkv`);
  if (existsSync(path)) return path;
  const text = join(folder, "text.srt");
  writeFileSync(text, "1\n00:00:00,000 --> 00:00:25,000\nGood day\n");
  const words = subtitle ? ["-i", text] : [];
  execFileSync("ffmpeg", [
    "-loglevel", "error", "-y",
    "-f", "lavfi", "-i", "testsrc2=duration=25:size=640x360:rate=24",
    "-f", "lavfi", "-i", "sine=duration=25:sample_rate=48000", ...words,
    "-map", "0", "-map", "1", ...(words.length ? ["-map", "2", "-c:s", subtitle] : []),
    "-c:v", picture, "-pix_fmt", "yuv420p", "-g", "24", "-b:v", "1M",
    ...(picture === "libvpx-vp9" ? ["-deadline", "realtime", "-cpu-used", "8"] : []),
    ...(picture === "libx265" ? ["-preset", "ultrafast", "-x265-params", "log-level=error"] : []),
    ...(picture === "libaom-av1" ? ["-usage", "realtime", "-cpu-used", "8"] : []),
    "-c:a", sound, "-ac", "2", "-strict", "-2", path,
  ]);
  return path;
}

function makePoster() {
  const path = join(folder, "poster.png");
  if (!existsSync(path)) {
    execFileSync("ffmpeg", [
      "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=200x300", "-frames:v", "1", path,
    ]);
  }
  return readFileSync(path);
}

/** Bars, because a test can find them in a screenshot. */
const SUBTITLES = Object.fromEntries([["eng", "Good day"], ["ger", "Guten Tag"]].map(
  ([language, text]) => {
    const bar = "█".repeat(28);
    return [`/subtitle/${language}.srt`, `1\n00:00:00,000 --> 00:05:00,000\n${text}\n${bar}\n${bar}\n`];
  },
));

const titles = (poster, torrent) => [
  {
    id: "film", type: "movie", name: "Test film", releaseInfo: "2020", runtime: "3 min",
    description: "A pattern that moves.", poster,
  },
  {
    id: "series", type: "series", name: "Test series", poster,
    videos: [1, 2].map((episode) => ({
      id: `series:1:${episode}`, title: `Part ${episode}`, season: 1, episode,
      released: `2020-01-0${episode}T00:00:00.000Z`,
    })),
  },
  { id: "online", type: "movie", name: "Online film", poster },
  ...Object.keys(FORMATS).map((name, at) => ({
    id: `format${at}`, type: "movie", name: `Film in ${name}`, poster,
  })),
  ...(torrent ? [
    { id: "shared", type: "movie", name: "Shared film", poster },
    { id: "both", type: "movie", name: "Film with both", poster },
  ] : []),
];

const LONG_LIST = 300;
/** Lists that take a while to read, for measuring meanwhile. */
const MANY_LISTS = 15;

/** A page of a list with numbered films, if the path asks for one. */
export function longList(path, poster) {
  const asked = /^(?:\/many)?\/catalog\/movie\/(long|many\d+)(?:\/skip=(\d+))?\.json$/.exec(path);
  if (!asked) return undefined;
  const [, list, from = 0] = asked;
  const size = list === "long" ? LONG_LIST : 1000;
  const name = list === "long" ? "Numbered film" : `Film of ${list}`;
  const count = Math.max(0, Math.min(100, size - Number(from)));
  return {
    metas: Array.from({ length: count }, (_, at) => {
      const number = String(Number(from) + at + 1).padStart(3, "0");
      return { id: `${list}-${number}`, type: "movie", name: `${name} ${number}`, poster };
    }),
  };
}

const manyLists = {
  id: "test.many", version: "1.0.0", name: "Many lists", types: ["movie"], resources: ["catalog"],
  catalogs: Array.from({ length: MANY_LISTS }, (_, at) => ({
    type: "movie", id: `many${at + 1}`, name: `List ${at + 1}`, extra: [{ name: "skip" }],
  })),
};

/** Shares a video with this computer only. */
async function share(seed) {
  const path = join(folder, `${TORRENT_NAME}.mkv`);
  if (!existsSync(path)) copyFileSync(makeVideo(720), path);
  const child = spawn(resolve(seed), [path, String(SEED_SPEED)], {
    stdio: ["ignore", "pipe", "inherit"],
  });
  const torrent = { uploaded: 0, asked: 0, stop: () => child.kill() };
  const lines = createInterface({ input: child.stdout });
  await new Promise((done, failed) => {
    child.once("error", failed);
    child.once("exit", (code) => failed(new Error(`The seeder ended with code ${code}`)));
    lines.on("line", (line) => {
      Object.assign(torrent, JSON.parse(line));
      done();
    });
  });
  return torrent;
}

const asTorrent = ({ infoHash, tracker }) => ({
  name: "Shared 720p", infoHash, sources: [`tracker:${tracker}`, `dht:${infoHash}`],
});

function answers(origin, torrent) {
  const all = titles(`${origin}/${KEY}/poster.png`, torrent);
  const [film, series, online] = all;
  const shared = all.find((title) => title.id === "shared");
  const both = all.find((title) => title.id === "both");
  const formats = all.filter((title) => title.id.startsWith("format"));
  const source = (name, path) => ({ name, url: `${origin}/${KEY}/video/${path}` });
  // The dead one looks best, so the app has to notice.
  const streams = [
    source("Dead 1080p WEB-DL cached", "gone.mkv"),
    source("Alive 1080p", "1080.mkv"),
    source("Alive 720p", "720.mkv"),
  ];
  const catalog = (type, ...metas) => ({ [`/catalog/${type}/all.json`]: { metas } });
  const listed = {
    id: "test.listed", version: "1.0.0", name: "Listed addon", resources: ["stream"], types: ["movie"],
  };
  return {
    "/manifest.json": {
      id: "test.addon", version: "1.0.0", name: "Test addon", description: "For tests only.",
      types: ["movie", "series"], resources: ["catalog", "meta", "stream", "subtitles", "player", "library"],
      catalogs: [
        ...[film, series].map(({ type }) => ({
          type, id: "all", name: "Everything", extra: [{ name: "search" }],
        })),
        { type: "movie", id: "long", name: "Long list", extra: [{ name: "skip" }] },
      ],
      addonCatalogs: [{ type: "all", id: "more", name: "More" }],
    },
    "/addon_catalog/all/more.json": {
      addons: [
        { transportName: "http", transportUrl: "file:///c:/x", manifest: listed },
        { transportName: "http", transportUrl: `${origin}/${KEY}/listed/manifest.json`, manifest: listed },
      ],
    },
    "/listed/manifest.json": listed,
    "/many/manifest.json": manyLists,
    ...catalog("movie", film, online, ...formats, ...(shared ? [shared, both] : [])),
    ...catalog("series", series),
    "/meta/movie/film.json": { meta: film },
    "/meta/series/series.json": { meta: series },
    "/stream/movie/film.json": { streams },
    "/meta/movie/online.json": { meta: online },
    // Big Buck Bunny, which its makers let everyone share.
    "/stream/movie/online.json": { streams: [{ name: "Open film", ytId: "aqz-KE-bpKQ" }] },
    "/stream/series/series:1:1.json": { streams },
    "/stream/series/series:1:2.json": { streams },
    ...Object.fromEntries(formats.flatMap(({ id, ...more }) => [
      [`/meta/movie/${id}.json`, { meta: { id, ...more } }],
      [`/stream/movie/${id}.json`, { streams: [source("Only one", `${id}.mkv`)] }],
    ])),
    ...(shared && {
      "/meta/movie/shared.json": { meta: shared },
      "/stream/movie/shared.json": { streams: [asTorrent(torrent)] },
      "/meta/movie/both.json": { meta: both },
      "/stream/movie/both.json": { streams: [source("Linked 1080p", "both.mkv"), asTorrent(torrent)] },
    }),
  };
}

/** A search finds everything whose name contains the words. */
function search(path, titles) {
  const [, type, text] = /^\/catalog\/(\w+)\/all\/search=(.*)\.json$/.exec(path) ?? [];
  if (!type) return undefined;
  const words = decodeURIComponent(text).toLowerCase();
  return {
    metas: titles.filter((m) => m.type === type && m.name.toLowerCase().includes(words)),
  };
}

function sendVideo(request, response, path, through) {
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
  if (through) file.pipe(through).pipe(response);
  else file.pipe(response);
}

/** Sends a video as if from a server far away. */
async function sendFromAfar(request, response, path) {
  const slowly = new Transform({
    highWaterMark: 1 << 16,
    async transform(part, _, done) {
      this.sent = (this.sent ?? 0) + part.length;
      this.began ??= performance.now();
      await sleep(Math.max(0, this.sent / SPEED - (performance.now() - this.began)));
      done(null, part);
    },
  });
  sendVideo(request, response, path, slowly);
}

/** Returns the address to install and a function that stops the server. */
export async function startAddon(port = 7123, seed) {
  const torrent = seed && await share(seed);
  const videos = { "1080.mkv": makeVideo(1080), "720.mkv": makeVideo(720), "short.mkv": makeVideo(720, 60) };
  videos["both.mkv"] = videos["1080.mkv"];
  Object.values(FORMATS).forEach((format, at) => {
    videos[`format${at}.mkv`] = makeFormat(format);
  });
  const origin = `http://127.0.0.1:${port}`;
  const known = answers(origin, torrent);
  const subtitles = ["eng", "ger"].map((lang) => ({
    id: lang, lang, url: `${origin}/${KEY}/subtitle/${lang}.srt`,
  }));
  const all = titles(`${origin}/${KEY}/poster.png`, torrent);
  const poster = makePoster();
  const linked = new Set();
  const addon = {
    address: `${origin}/${KEY}/manifest.json`,
    /** What the app told it, such as "player start film". */
    heard: [],
    /** It takes those messages, but never answers them. */
    hangs: false,
    /** To the films that measure, in milliseconds. */
    latency: 100,
    /** When it began to send the sources of each of them, by `Date.now()`. */
    answered: {},
    /** Of long lists. */
    pagesRead: 0,
    /** It cannot be reached at all. */
    away: false,
    /** The linked video of the film with both stops, and is gone. */
    linkIsGone: false,
    /** The films that measure are also there as a torrent, which is tested meanwhile. */
    timedTorrents: false,
    /** The best-looking source is a version of one minute. */
    offersShort: false,
    /** Where it is, how much of it was uploaded and how often its tracker was asked. */
    torrent,
    /** Also ends what is being sent. */
    takeLinkAway() {
      addon.linkIsGone = true;
      for (const response of linked) response.destroy();
    },
    stop() {
      torrent?.stop();
      server.closeAllConnections();
      server.close();
    },
  };
  const server = createServer(async (request, response) => {
    if (addon.away) return request.destroy();
    const path = decodeURIComponent(new URL(request.url, origin).pathname);
    const inside = path.startsWith(`/${KEY}/`) ? path.slice(KEY.length + 1) : "";
    const [, part, film] = /^\/(meta|stream|video)\/(?:movie\/)?(timed\d\d)\.(?:json|mkv)$/.exec(inside) ?? [];
    if (film) {
      await sleep(addon.latency);
      if (part === "video") return sendFromAfar(request, response, videos["1080.mkv"]);
      // Not when it is done: the app can hang up before Windows says so.
      if (part === "stream") addon.answered[film] = Date.now();
      const url = `${origin}/${KEY}/video/${film}.mkv`;
      response.writeHead(200, { "Content-Type": "application/json" });
      return response.end(JSON.stringify(part === "meta"
        ? { meta: { id: film, type: "movie", name: `Film ${film}` } }
        : {
          streams: [
            { name: `Source of ${film} 1080p`, url },
            ...(addon.timedTorrents ? [asTorrent(torrent)] : []),
          ],
        }));
    }
    if (longList(inside)) addon.pagesRead++;
    const video = videos[inside.replace(/^\/video\//, "")];
    if (inside === "/video/both.mkv") {
      if (addon.linkIsGone) return response.writeHead(404).end();
      linked.add(response);
      response.on("close", () => linked.delete(response));
    }
    if (video) {
      return sendVideo(request, response, video);
    }
    if (inside === "/poster.png") {
      // Like real picture servers, which want pictures to be kept.
      response.writeHead(200, { "Content-Type": "image/png", "Cache-Control": "max-age=86400" });
      return response.end(poster);
    }
    if (SUBTITLES[inside]) return response.end(SUBTITLES[inside]);
    const [, resource, id, action] =
      /^\/(player|library)\/\w+\/(.+)\/action=(\w+).*\.json$/.exec(inside) ?? [];
    if (resource) {
      // It arrives late, as if from far away, and not at all when the app is gone by then.
      await sleep(400);
      if (response.destroyed) return undefined;
      addon.heard.push(`${resource} ${action} ${id}`);
      if (addon.hangs) return undefined;
    }
    let answer = resource ? { success: true }
      : inside.startsWith("/subtitles/") ? { subtitles }
      : known[inside] ?? longList(inside, `${origin}/${KEY}/poster.png`) ?? search(inside, all);
    if (addon.offersShort && answer?.streams) {
      const short = { name: "Short 720p WEB-DL cached", url: `${origin}/${KEY}/video/short.mkv` };
      // Without the other 720p, which the app prefers once it knows how fast that starts.
      const others = answer.streams.slice(1).filter((stream) => !stream.url?.endsWith("/720.mkv"));
      answer = { streams: [short, ...others] };
    }
    response.writeHead(answer ? 200 : 404, { "Content-Type": "application/json" });
    response.end(JSON.stringify(answer ?? { error: "not found" }));
  });
  await new Promise((done, failed) => {
    server.once("error", failed);
    server.listen(port, "127.0.0.1", done);
  });
  return addon;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const { address } = await startAddon(Number(process.argv[2] ?? 7123), process.argv[3]);
  console.log(`Install this address in the app:\n${address}`);
}
