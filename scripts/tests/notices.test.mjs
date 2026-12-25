import { readFileSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";
import { crates, packages, players } from "../notices.mjs";

const root = join(import.meta.dirname, "../..");
const sources = readFileSync(join(root, "third-party/mpv/sources.txt"), "utf8");
const written = JSON.parse(readFileSync(join(root, "third-party/mpv/notices.json"), "utf8"));

const crate = (name, more = {}) => ({
  name, version: "1.0.0", license: "MIT", authors: ["A <a@example.com>"],
  repository: `https://example.com/${name}`, homepage: null, ...more,
});

test("every source of the player has a notice with its version", () => {
  const notices = players(sources, written);
  const ffmpeg = notices.find((n) => n.name === "FFmpeg");
  expect(ffmpeg).toMatchObject({
    version: "9.1", licence: "GPL-3.0-or-later", address: "https://github.com/FFmpeg/FFmpeg.git",
  });
  expect(ffmpeg.text).toContain("GNU GENERAL PUBLIC LICENSE");
  expect(notices.some((n) => n.name === "GCC runtime libraries")).toBe(true);
  for (const { name, licence, address, text } of notices) {
    expect(licence, name).toBeTruthy();
    expect(address, name).toMatch(/^https:/);
    expect(text.length, name).toBeGreaterThan(500);
  }
});

test("a source without a notice is an error, and so is a notice without a source", () => {
  const more = `${sources}\ngit  newlib  https://example.com/newlib.git  abc  1.2\n`;
  expect(() => players(more, written)).toThrow("newlib");
  const less = written.filter((n) => n.source !== "libass");
  expect(() => players(sources, less)).toThrow("libass");
  expect(() => players(sources, [...written, { source: "gone", name: "Gone", text: "x" }]))
    .toThrow("gone");
});

test("crates have all their texts, and names in place of blanks", () => {
  const blank = "MIT License\n\nCopyright (c) <year> <copyright holders>\n\nPermission";
  const found = crates({
    crates: [
      { package: crate("librqbit") }, { package: crate("media-app") },
      { package: crate("nobody", { authors: [], repository: null }) },
    ],
    licenses: [
      { text: "First", used_by: [{ crate: crate("librqbit") }] },
      { text: "Second", used_by: [{ crate: crate("librqbit") }] },
      { text: blank, used_by: [{ crate: crate("nobody", { authors: [] }) }] },
      { text: "Ours", used_by: [{ crate: crate("media-app") }] },
    ],
  }, ["media-app"]);
  expect(found.map((n) => n.name)).toEqual(["librqbit", "nobody"]);
  expect(found[0]).toMatchObject({ version: "1.0.0", licence: "MIT" });
  expect(found[0].text).toMatch(/First[^]*Second/);
  expect(found[1].text).toContain("Copyright (c) the authors of nobody");
  expect(found[1].address).toBe("https://crates.io/crates/nobody");
});

test("a crate without a text is an error", () => {
  const all = { crates: [{ package: crate("silent") }], licenses: [] };
  expect(() => crates(all, [])).toThrow("silent");
});

test("the page's own packages are there, and only those", () => {
  const names = packages(root).map((n) => n.name);
  expect(names).toEqual(["@tauri-apps/api", "react", "react-dom", "scheduler"]);
  expect(packages(root)[1].text).toContain("Meta Platforms");
});

test("a package without a text is an error", () => {
  const lock = { packages: { "node_modules/silent": { version: "1.0.0" } } };
  expect(() => packages(root, lock)).toThrow("silent");
});
