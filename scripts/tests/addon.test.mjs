import { connect, createServer } from "node:net";
import { expect, test } from "vitest";
import { streamOf } from "../real-torrent.mjs";
import { startProxy } from "../socks.mjs";
import { longList } from "../test-addon.mjs";

test("the proxy passes on, and says to whom", async () => {
  const server = createServer((socket) => socket.end("hello")).listen(0, "127.0.0.1");
  await new Promise((done) => server.once("listening", done));
  const proxy = await startProxy();
  const { port } = server.address();
  const socket = connect(proxy.port, "127.0.0.1");
  const heard = [];
  socket.on("data", (data) => heard.push(data));
  socket.write(Buffer.from([5, 1, 0]));
  await expect.poll(() => heard.length).toBe(1);
  socket.write(Buffer.from([5, 1, 0, 1, 127, 0, 0, 1, port >> 8, port & 255]));
  await expect.poll(() => Buffer.concat(heard).toString("latin1")).toContain("hello");
  expect(proxy.asked).toEqual([`127.0.0.1:${port}`]);
  proxy.stop();
  server.close();
});

test("a long list comes in pages", () => {
  const page = (path) => longList(path, "poster")?.metas.map((title) => title.name);
  expect(page("/catalog/movie/long.json")).toHaveLength(100);
  expect(page("/catalog/movie/long/skip=200.json")[49]).toBe("Numbered film 250");
  expect(page("/catalog/movie/long/skip=300.json")).toEqual([]);
  expect(page("/many/catalog/movie/many3/skip=900.json")).toHaveLength(100);
  expect(page("/catalog/movie/all.json")).toBeUndefined();
});

test("only usual magnet links are understood", () => {
  const hash = "0123456789ABCDEF0123456789abcdef01234567";
  const tracker = encodeURIComponent("https://tracker.example/announce");
  expect(streamOf(`magnet:?xt=urn:btih:${hash}&dn=A+film&tr=${tracker}`)).toEqual({
    name: "The torrent", infoHash: hash.toLowerCase(),
    sources: ["tracker:https://tracker.example/announce", `dht:${hash.toLowerCase()}`],
  });
  for (const wrong of ["", undefined, "https://example.com", "magnet:?xt=urn:btmh:1220aa"]) {
    expect(streamOf(wrong)).toBeNull();
  }
});
