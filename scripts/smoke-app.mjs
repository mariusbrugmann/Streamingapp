// Works the real app on Windows the way a person would, and fails when something is off.
//
//   node scripts/smoke-app.mjs path\to\streamingapp.exe folder-for-screenshots path\to\seed.exe

import { spawn } from "node:child_process";
import { existsSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { DatabaseSync } from "node:sqlite";
import { expect } from "@playwright/test";
import {
  Driver, FOLDERS, button, installAddon, linkCommand, moves, mustBeUnused, picture, position,
  powershell, ready, settingsPage, slider, wake,
} from "./drive-app.mjs";
import { comparisonAgrees, meetsTargets } from "./measure.mjs";
import { startProxy } from "./socks.mjs";
import { FORMATS, KEY, SECONDS, TORRENT_NAME, startAddon } from "./test-addon.mjs";

const [path, out, seed, compare] = process.argv.slice(2).map((argument) => resolve(argument));
if (!seed) throw new Error("Name the app, a folder and the seeder.");
mustBeUnused();
const app = new Driver(path, out);
const { trace, exe } = app;
const launch = () => app.launch();
const close = () => app.close();
const look = (name) => app.look(name);
const step = (...args) => app.step(...args);

/** Video is colourful and moves; the bar with the controls is one plain colour. */
function showsVideoAndControls(first, second, bar) {
  const middle = (rows) => rows.slice(5, 13).flatMap((row) => row.slice(1, 19));
  expect(new Set(middle(first)).size).toBeGreaterThan(5);
  expect(middle(first)).not.toEqual(middle(second));
  expect(first.slice(16).flat().filter((colour) => colour === bar).length).toBeGreaterThan(5);
}

/** How much of the lower half is white. The bars in the test subtitles are. */
const white = (rows) =>
  rows.slice(10).flat().filter((colour) => /^(f[0-9a-f]){3}$/.test(colour)).length;

/** Without the controls, which cover part of the picture. */
async function lookAtPicture(page, name) {
  await sleep(4500);
  return look(name);
}

async function seek(page, seconds) {
  await wake(page);
  const bar = await slider(page).boundingBox();
  await page.mouse.click(bar.x + bar.width * (seconds / SECONDS), bar.y + bar.height / 2);
  await ready.poll(async () => Math.abs((await position(page)) - seconds)).toBeLessThan(3);
}

async function chooseSubtitles(page, name) {
  await wake(page);
  await button(page, /^Subtitles/).click();
  await page.getByRole("menuitemradio", { name }).click();
}

const home = (page) => page.getByRole("link", { name: "Home" }).click();
const openFilm = async (page, name = /^Test film/) => {
  await home(page);
  await page.getByRole("link", { name }).first().click({ timeout: 10_000 });
  await ready(button(page, /^(Play$|Resume from)/)).toBeEnabled();
};

const searchFor = (page, text) =>
  page.getByRole("searchbox", { name: "Search" }).fill(text);

/** Of the film's page and of the player. */
const sourceNamed = (page, name) => page.getByRole("list", { name: "Sources" })
  .getByRole("listitem").filter({ hasText: name });
/** Waits until this one plays, looking into the player's list. */
async function playsFrom(page, name, timeout) {
  const playing = sourceNamed(page, name).filter({ hasText: "Playing now" });
  await expect(async () => {
    await wake(page);
    const open = button(page, "Sources");
    if (await open.getAttribute("aria-expanded", { timeout: 1000 }) !== "true") {
      await open.click({ timeout: 1000 });
    }
    await expect(playing).toBeVisible({ timeout: 1000 });
  }).toPass({ timeout });
  await button(page, "Close").click();
}

const torrentPicture = (page) =>
  page.waitForSelector("html.video", { state: "attached", timeout: 20_000 });

const files = (folder) => readdirSync(folder, { recursive: true, withFileTypes: true })
  .filter((entry) => entry.isFile()).map((entry) => join(entry.parentPath, entry.name));

/** What must not be readable in any file of the app. */
function secrets() {
  const { infoHash, tracker } = addon.torrent;
  const forms = [KEY, infoHash, infoHash.toUpperCase(), new URL(tracker).host, TORRENT_NAME]
    .flatMap((text) => [Buffer.from(text), Buffer.from(text, "utf16le")]);
  forms.push(Buffer.from(infoHash, "hex"));
  return forms;
}

/** Files of the app that say which addon or torrent was used. */
function leaks() {
  const forms = secrets();
  return [trace, ...FOLDERS.flatMap(files)].filter((path) => {
    const text = readFileSync(path);
    return path.includes(TORRENT_NAME) || forms.some((form) => text.includes(form));
  });
}

/** What an earlier version left behind. The app must not be running. */
function replaceSettings(rows) {
  const path = FOLDERS.map((f) => join(f, "app.db")).find((f) => existsSync(f));
  const database = new DatabaseSync(path);
  database.exec("DELETE FROM settings WHERE name = 'settings'");
  const put = database.prepare("INSERT OR REPLACE INTO settings (name, value) VALUES (?, ?)");
  for (const [name, value] of Object.entries(rows)) put.run(name, Buffer.from(value));
  database.close();
}

/** Files saved for the user, by what the page calls them. */
const saved = [];
async function savedFile(within) {
  const status = within.getByRole("status").filter({ hasText: "Saved as" });
  await ready(status).toBeVisible();
  const name = /“(.+)”/.exec(await status.innerText())[1];
  const path = join(process.env.USERPROFILE, "Downloads", name);
  saved.push(path);
  return path;
}

async function exportProfile(page, withLinks) {
  await button(page, "Export Default").click();
  const dialog = page.getByRole("dialog");
  if (withLinks) await dialog.getByLabel("Include addon links").check();
  await button(dialog, "Export").click();
  const path = await savedFile(dialog);
  await button(dialog, "Done").click();
  return path;
}

/** What the app keeps of torrents. */
const parts = () => {
  const folder = FOLDERS.map((f) => join(f, "cache", "torrents")).find((f) => existsSync(f));
  return folder ? files(folder).filter((path) => /^\d+-\d+$/.test(basename(path))) : [];
};

/** Waits for a report of the seeder that was made after now. */
async function uploaded() {
  await sleep(1200);
  return addon.torrent.uploaded;
}

const addon = await startAddon(7123, seed);
try {
  let page = await launch();

  await step("installs the test addon by pasting its address", async () => {
    await installAddon(page, addon.address);
    look("addons");
  });

  await step("finds the film by search and opens it", async () => {
    await searchFor(page, "test film");
    await page.getByRole("link", { name: /^Test film/ }).first().click({ timeout: 10_000 });
    await ready(page.getByRole("heading", { level: 1, name: "Test film" })).toBeVisible();
  });

  await step("finds a film on page three of a list", async () => {
    await searchFor(page, "numbered film 250");
    const found = page.getByRole("link", { name: /^Numbered film 250/ });
    await expect(found).toBeVisible({ timeout: 40_000 });
    look("search");
    await searchFor(page, "test film");
    await page.getByRole("link", { name: /^Test film/ }).first().click({ timeout: 10_000 });
  });

  await step("shows a picture within 5 s, although the best-ranked source is dead", async () => {
    await ready(button(page, "Play")).toBeEnabled();
    const pressed = Date.now();
    await button(page, "Play").click();
    await picture(page);
    console.log(`picture after ${Date.now() - pressed} ms`);
  });

  await step("shows video and controls at once", async () => {
    await button(page, "Fullscreen").click();
    await ready(button(page, "Leave fullscreen")).toBeVisible();
    await sleep(500);
    await wake(page);
    const first = look("playing");
    await wake(page);
    // It depends on the accent colour of the computer.
    const bar = await page.locator("footer.bar").evaluate((part) =>
      getComputedStyle(part).backgroundColor.match(/\d+/g)
        .map((n) => Number(n).toString(16).padStart(2, "0")).join(""));
    showsVideoAndControls(first, look("playing-later"), bar);
    await page.keyboard.press("Escape");
    await ready(button(page, "Fullscreen")).toBeVisible();
    await ready(page).toHaveURL(/#\/player$/);
  });

  // One of the two is playing already, depending on the size of the screen.
  for (const quality of ["1080p", "720p"]) await step(`switches to ${quality} and keeps its position`, async () => {
    await wake(page);
    const before = await position(page);
    const since = Date.now();
    await button(page, /^Quality/).click();
    await page.getByRole("menuitemradio", { name: quality }).click();
    await button(page, "Sources").click();
    const playing = page.getByRole("list", { name: "Sources" }).getByRole("listitem")
      .filter({ hasText: "Playing now" });
    await ready(playing).toContainText(`Alive ${quality}`);
    await button(page, "Close").click();
    await sleep(500);
    const expected = before + (Date.now() - since) / 1000;
    const now = await position(page);
    console.log(`at ${now} s, expected ${expected.toFixed(1)} s`);
    expect(Math.abs(now - expected)).toBeLessThan(2);
  });

  await step("pauses and seeks", async () => {
    await page.keyboard.press("k");
    await ready(button(page, "Play")).toBeVisible();
    const at = await position(page);
    await sleep(1200);
    expect(await position(page)).toBe(at);
    await page.keyboard.press("ArrowRight");
    // Longer than the page itself waits before it gives up on a position.
    await sleep(5500);
    expect(Math.abs((await position(page)) - (at + 10))).toBeLessThan(2);
    await page.keyboard.press("k");
    await ready(button(page, "Pause")).toBeVisible();
  });

  await step("changes the volume", async () => {
    for (let n = 0; n < 5; n++) await page.keyboard.press("ArrowDown");
    await ready(page.getByRole("slider", { name: "Volume" })).toHaveValue("75");
  });

  await step("shows an addon's subtitle, also after a quality change", async () => {
    await wake(page);
    await button(page, "Fullscreen").click();
    await ready(button(page, "Leave fullscreen")).toBeVisible();
    const without = white(await lookAtPicture(page, "subtitle-off"));
    await chooseSubtitles(page, /^German/);
    await ready(button(page, "Subtitles German")).toBeVisible();
    const withThem = white(await lookAtPicture(page, "subtitle-german"));
    await wake(page);
    await button(page, /^Quality/).click();
    await page.getByRole("menuitemradio", { name: "1080p" }).click();
    await sleep(4000);
    await wake(page);
    await ready(button(page, "Subtitles German")).toBeVisible();
    const afterwards = white(await lookAtPicture(page, "subtitle-1080p"));
    console.log(`white points: ${without} without, ${withThem} with, ${afterwards} at 1080p`);
    expect(withThem).toBeGreaterThan(without + 5);
    expect(afterwards).toBeGreaterThan(without + 5);
    await page.keyboard.press("Escape");
    await ready(button(page, "Fullscreen")).toBeVisible();
  });

  await step("a second launch leaves one window", async () => {
    const second = spawn(app.path, []);
    const ended = new Promise((done) => second.once("exit", () => done(true)));
    expect(await Promise.race([ended, sleep(5000, false)])).toBe(true);
    expect(app.running()).toBe(1);
    await wake(page);
    await ready(button(page, "Pause")).toBeVisible();
  });

  let stopped = 0;
  await step("closes mid-video within 2 s, with no process left", async () => {
    await seek(page, 100);
    await sleep(35_000);
    await wake(page);
    stopped = await position(page);
    await close();
  });

  await step("resumes after a restart", async () => {
    page = await launch();
    await button(page, "Resume Test film").click();
    await picture(page);
    await wake(page);
    const now = await position(page);
    console.log(`stopped at ${stopped} s, resumed at ${now} s`);
    expect(Math.abs(now - stopped)).toBeLessThan(5);
    await page.keyboard.press("Escape");
  });

  await step("adds the film to the library and hides a source", async () => {
    await button(page, "Add to library").click();
    await button(page, "Filters").click();
    const dialog = page.getByRole("dialog", { name: "Source filters for Default" });
    await dialog.getByLabel("Words to hide").fill("dead");
    await ready(dialog.getByText("1 of 3 sources is hidden.")).toBeVisible();
    look("filters");
    await button(dialog, "Done").click();
    await close();
  });

  await step("starts with settings saved by an older version", async () => {
    replaceSettings({
      settings: '{"torrents":{"useTorrents":"ask","uploadLimitKb":1000,"diskLimitGb":20}}',
      subtitle_language: "deu",
    });
    page = await launch();
    await settingsPage(page);
    await ready(page.getByLabel("Most disk space")).toHaveValue("20");
    const subtitles = page.getByRole("list", { name: "Subtitles, best first" });
    await ready(subtitles.getByRole("listitem")).toHaveCount(1);
    await ready(subtitles).toContainText("German");

    await page.getByLabel("Usual quality").selectOption("720p");
    await page.getByLabel("Add a subtitle language").selectOption("Danish");
    await button(page, "Move Danish up").click();
    await ready(subtitles.getByRole("listitem").first()).toContainText("Danish");
    look("settings");
    await close();
  });

  await step("keeps settings after a restart", async () => {
    page = await launch();
    await settingsPage(page);
    await ready(page.getByLabel("Usual quality")).toHaveValue("720");
    const subtitles = page.getByRole("list", { name: "Subtitles, best first" });
    await ready(subtitles.getByRole("listitem")).toHaveText([/^Danish/, /^German/]);
    await close();
  });

  await step("finds titles of lists after a restart while the addon is away", async () => {
    addon.away = true;
    page = await launch();
    await searchFor(page, "numbered film 250");
    await page.getByRole("link", { name: /^Numbered film 250/ }).click({ timeout: 10_000 });
    await ready(page.getByRole("heading", { level: 1, name: "Numbered film 250" })).toBeVisible();
    look("detail-from-list");
    await close();
    addon.away = false;
  });

  await step("keeps the library and the filters after a restart", async () => {
    page = await launch();
    await page.getByRole("link", { name: "Library" }).click();
    await page.getByRole("link", { name: /^Test film/ }).click({ timeout: 10_000 });
    await ready(button(page, "Show 1 hidden")).toBeVisible();
    await button(page, "Filters").click();
    await button(page, "Clear all").click();
    await button(page, "Done").click();
    await expect(button(page, "Show 1 hidden")).toHaveCount(0);
    await home(page);
  });

  await step("plays YouTube's own player, which cannot reach the app", async () => {
    await page.getByRole("link", { name: /^Online film/ }).first().click({ timeout: 10_000 });
    await button(page, "Play on YouTube").click({ timeout: 15_000 });
    const frame = () => page.frame({ url: /youtube-nocookie\.com/ });
    await expect.poll(() => frame()?.locator("body").innerText().catch(() => ""), { timeout: 20_000 })
      .toMatch(/\w/);
    await sleep(6000);
    const text = (await frame().locator("body").innerText()).replace(/\s+/g, " ");
    const time = await frame().evaluate(() => document.querySelector("video")?.currentTime);
    console.log(`YouTube says "${text.slice(0, 300)}" at ${time} s`);
    look("youtube");
    expect(text).not.toMatch(/153/);
    const answer = await frame().evaluate(async () => {
      const invoke = window.__TAURI_INTERNALS__?.invoke;
      if (!invoke) return "missing";
      const late = new Promise((done) => setTimeout(done, 5000, "no answer"));
      const asked = invoke("dispatch", { command: { type: "getSnapshot" } })
        .then(() => "answered", (error) => `refused: ${JSON.stringify(error)}`);
      return Promise.race([asked, late]);
    });
    console.log(`the app's commands inside YouTube's player: ${answer}`);
    expect(answer).not.toBe("answered");
    await frame().evaluate(() => {
      try {
        top.location = "https://example.com/";
      } catch {
        // Refused, as it should be.
      }
    });
    await sleep(2000);
    await button(page, "Back").click();
    await ready(page.getByRole("heading", { level: 1, name: "Online film" })).toBeVisible();
    await home(page);
  }, { goOn: true });

  await step("plays a series with the volume, quality and subtitles that were set", async () => {
    await page.getByRole("link", { name: /^Test series/ }).first().click({ timeout: 10_000 });
    await ready(button(page, "Play")).toBeEnabled();
    await button(page, "Play").click();
    await picture(page);
    await wake(page);
    await ready(page.getByRole("slider", { name: "Volume" })).toHaveValue("75");
    await ready(page.getByText("S1 E1 · Part 1")).toBeVisible();
    // There are no Danish ones.
    await ready(button(page, "Subtitles German")).toBeVisible();
    await button(page, "Sources").click();
    const playing = page.getByRole("list", { name: "Sources" }).getByRole("listitem")
      .filter({ hasText: "Playing now" });
    await ready(playing).toContainText("Alive 720p");
    await button(page, "Close").click();
  });

  await step("goes on to the next episode by itself", async () => {
    await seek(page, SECONDS - 6);
    await expect(page.getByText("S1 E2 · Part 2").first()).toBeVisible({ timeout: 20_000 });
    const title = page.locator("header.bar", { hasText: "S1 E2 · Part 2" });
    await expect(title).toBeAttached({ timeout: 30_000 });
    await picture(page);
    await wake(page);
    await ready(button(page, "Subtitles German")).toBeVisible();
    look("next-episode");
  });

  await step("changes decoding and the subtitle box while a film plays", async () => {
    // Leaving for the settings page would end the film.
    const change = (hardwareDecoding, boxed) => page.evaluate(([hardwareDecoding, boxed]) =>
      window.__TAURI_INTERNALS__.invoke("dispatch", { command: { type: "updateSettings", settings: {
        playback: { quality: "auto", autoplayNext: true, testLinks: true, hardwareDecoding },
        languages: { audio: [], showSubtitles: true, subtitles: ["dan", "deu"] },
        subtitleStyle: { yellow: boxed, boxed },
        torrents: { useTorrents: "ask", uploadLimitKb: 1000, diskLimitGb: 10 },
        openStremioLinks: false,
      } } }), [hardwareDecoding, boxed]);
    await change(false, true);
    await moves(page, 8000);
    await lookAtPicture(page, "subtitle-box");
    await change(true, false);
    await moves(page, 8000);
    await lookAtPicture(page, "subtitle-plain");
    await wake(page);
    await ready(button(page, "Subtitles German")).toBeVisible();
  });

  await step("opens a subtitle file", async () => {
    await page.locator('input[type="file"]').setInputFiles({
      name: "My own.srt", mimeType: "text/plain",
      buffer: Buffer.from("1\n00:00:00,000 --> 00:05:00,000\nMy own words\n"),
    });
    await wake(page);
    await ready(button(page, /^Subtitles My own/)).toBeVisible();
    await lookAtPicture(page, "own-subtitle");
  });

  await step("marks the episode that ended as watched, and closes from a page", async () => {
    await page.keyboard.press("Escape");
    await ready(page).toHaveURL(/#\/title\/series\/series\/series%3A1%3A2$/);
    const first = page.getByRole("listitem").filter({ hasText: "Part 1" });
    await ready(first.getByText("Watched", { exact: true })).toBeVisible();
    look("title");
    await close();
  });

  await step("sends activity only when asked", async () => {
    expect(addon.heard).toEqual([]);
    page = await launch();
    await page.getByRole("link", { name: "Addons" }).click();
    for (const name of ["Share what I play", "Share library changes"]) {
      await page.getByLabel(name).click();
      await button(page, "Share it").click();
      await ready(page.getByLabel(name)).toBeChecked();
    }
    look("sharing");
    await openFilm(page);
    await button(page, "In library").click();
    await button(page, /^(Play$|Resume from)/).click();
    await picture(page);
    await ready.poll(() => addon.heard).toContain("player start film");
    await page.keyboard.press("k");
    await ready(button(page, "Play")).toBeVisible();
    await sleep(1500);
    await page.keyboard.press("k");
    await ready(button(page, "Pause")).toBeVisible();
    await sleep(1500);
    await close();
    console.log(`heard: ${addon.heard.join(", ")}`);
    expect(addon.heard).toEqual([
      "library libraryRemove film", "player start film", "player pause film", "player start film",
      "player stop film",
    ]);
  }, { goOn: true });

  await step("closes within 2 s while an addon does not answer", async () => {
    addon.heard.length = 0;
    addon.hangs = true;
    page = await launch();
    await button(page, "Resume Test film").click();
    await picture(page);
    await ready.poll(() => addon.heard).toContain("player start film");
    await close();
  });

  await step("passes over a version that is too short to go on with", async () => {
    addon.hangs = false;
    addon.offersShort = true;
    page = await launch();
    await button(page, "Resume Test film").click();
    await picture(page);
    await sleep(1500);
    await wake(page);
    expect(await position(page)).toBeGreaterThan(100);
    await button(page, "Sources").click();
    await ready(page.getByText("This version is shorter", { exact: false }).first()).toBeVisible();
    look("too-short");
    await close();
  }, { goOn: true });

  await step("plays every usual format", async () => {
    page = await launch();
    for (const name of Object.keys(FORMATS)) {
      await searchFor(page, name);
      await page.getByRole("link", { name: `Film in ${name}` }).first().click({ timeout: 10_000 });
      await ready(button(page, "Play")).toBeEnabled();
      await button(page, "Play").click();
      await picture(page);
      await moves(page, 5000);
      console.log(`${name}: plays`);
      await page.keyboard.press("Escape");
    }
    await close();
  }, { goOn: true });

  const dialog = () => page.getByRole("dialog", { name: "Torrents work differently" });
  await step("asks before the first torrent, and contacts nobody until then", async () => {
    addon.offersShort = false;
    page = await launch();
    await openFilm(page, /^Shared film/);
    await ready(sourceNamed(page, "Shared 720p")).toContainText("Not tested");
    await sleep(3000);
    expect(addon.torrent.asked).toBe(0);
    await button(page, "Play").click();
    await ready(dialog()).toBeVisible();
    await ready(button(dialog(), "Keep torrents off")).toBeFocused();
    look("torrent-notice");
    await sleep(3000);
    expect(addon.torrent.asked).toBe(0);
    expect(parts()).toEqual([]);
  });

  await step("plays and seeks a torrent", async () => {
    const pressed = Date.now();
    await button(dialog(), "Use torrents").click();
    await torrentPicture(page);
    console.log(`picture after ${Date.now() - pressed} ms`);
    await moves(page, 5000);
    await button(page, "Sources").click();
    await ready(page.getByText(/^1 peer, .* down, .* up$/)).toBeVisible();
    look("torrent");
    await button(page, "Close").click();
    await seek(page, 150);
    const jumped = Date.now();
    await moves(page, 20_000);
    console.log(`goes on ${Date.now() - jumped} ms after the jump`);
    expect(await position(page)).toBeGreaterThan(148);
    look("torrent-later");
    expect(parts()).not.toEqual([]);
  });

  await step("opens no port to other computers", async () => {
    const list = powershell("-Command",
      `Get-NetTCPConnection -State Listen -OwningProcess ${app.child.pid} | ForEach-Object LocalAddress`);
    // It has one for the player, or the question was wrong.
    expect(new Set(list.trim().split(/\s+/))).toEqual(new Set(["127.0.0.1"]));
  });

  await step("stops uploading when playback stops", async () => {
    // Back to what is not there yet, so that there is something to stop.
    await seek(page, 80);
    const before = await uploaded();
    const during = await uploaded();
    await page.keyboard.press("Escape");
    await ready(button(page, /^(Play$|Resume from)/)).toBeVisible();
    // The page can test it once more, which takes a small part of it.
    const stopped = await uploaded();
    let after = stopped;
    await expect.poll(async () => {
      const last = after;
      after = await uploaded();
      return after - last;
    }, { timeout: 12_000 }).toBe(0);
    await sleep(3000);
    const later = await uploaded();
    console.log(`uploaded: ${[before, during, stopped, after, later].join(", ")}`);
    expect(during).toBeGreaterThan(before);
    expect(later).toBe(after);
    expect(after - stopped).toBeLessThan(10_000_000);
  });

  await step("leaves no torrent data after stopping", async () => {
    await home(page);
    await expect.poll(parts, { timeout: 15_000 }).toEqual([]);
    await openFilm(page, /^Shared film/);
  });

  await step("closes within 2 s during a torrent", async () => {
    await button(page, /^(Play$|Resume from)/).click();
    await torrentPicture(page);
    await expect(dialog()).toHaveCount(0);
    await close();
    expect(parts()).toEqual([]);
  });

  await step("remembers the answer after a restart", async () => {
    page = await launch();
    await ready.poll(parts).toEqual([]);
    await openFilm(page, /^Shared film/);
    await button(page, /^(Play$|Resume from)/).click();
    await torrentPicture(page);
    await expect(dialog()).toHaveCount(0);
    await page.keyboard.press("Escape");
    await close();
  });

  await step("tests a torrent before Play, and starts from the test", async () => {
    page = await launch();
    await openFilm(page, /^Shared film/);
    await expect(sourceNamed(page, "Shared 720p")).toContainText("Slow, 1 person has it", { timeout: 20_000 });
    look("torrent-tested");
    const pressed = Date.now();
    await button(page, /^(Play$|Resume from)/).click();
    await torrentPicture(page);
    console.log(`picture ${Date.now() - pressed} ms after Play`);
    await page.keyboard.press("Escape");
  });

  // TEMPORARY: looks for the rare wrong place.
  await close();
  for (let round = 1; round <= Number(process.env.ROUNDS ?? 0); round++) {
    const busy = [];
    await step(`round ${round}`, async () => {
      page = await launch();
      await openFilm(page, /^Shared film/);
      await expect(sourceNamed(page, "Shared 720p")).toContainText("Slow, 1 person has it", { timeout: 20_000 });
      await button(page, /^(Play$|Resume from)/).click();
      await torrentPicture(page);
      await page.keyboard.press("Escape");
      await openFilm(page, /^Film with both/);
      await ready(sourceNamed(page, "Linked 1080p")).toContainText("Fast");
      const again = page.getByRole("button", { name: /from the (beginning|start)|start over/i });
      await ready(button(page, /^(Play$|Resume from)/)).toBeVisible();
      if (await again.count()) await again.first().click();
      else await button(page, /^(Play$|Resume from)/).click();
      await picture(page);
      await playsFrom(page, "Linked 1080p", 10_000);
      if (round % 2 === 0) for (let n = 0; n < 6; n++) busy.push(spawn(process.execPath, ["-e", "for (;;);"]));
      addon.takeLinkAway();
      if (round % 4 === 3) await sleep(4500);
      await seek(page, 150);
      const lost = Date.now();
      await playsFrom(page, "Shared 720p", 50_000);
      await moves(page, 20_000);
      const at = await position(page);
      console.log(`ROUND ${round}: ${Date.now() - lost} ms, at ${at} s`);
      if (Math.abs(at - 150) > 20) app.printTrace();
      expect(Math.abs(at - 150)).toBeLessThan(20);
      for (const one of busy) one.kill();
      await page.keyboard.press("Escape");
      addon.linkIsGone = false;
      await close();
    }, { goOn: true });
    for (const one of busy) one.kill();
    addon.linkIsGone = false;
  }
  page = await launch();

  await step("goes from a link that is gone to a torrent, at the same place", async () => {
    await openFilm(page, /^Film with both/);
    await ready(sourceNamed(page, "Linked 1080p")).toContainText("Fast");
    await button(page, "Play").click();
    await picture(page);
    await playsFrom(page, "Linked 1080p", 10_000);
    addon.takeLinkAway();
    await seek(page, 150);
    const lost = Date.now();
    await playsFrom(page, "Shared 720p", 40_000);
    await moves(page, 20_000);
    console.log(`the torrent plays ${Date.now() - lost} ms later, at ${await position(page)} s`);
    expect(Math.abs((await position(page)) - 150)).toBeLessThan(20);
    look("link-to-torrent");
    await page.keyboard.press("Escape");
    addon.linkIsGone = false;
  }, { goOn: true });

  await step("plays torrents through the proxy only", async () => {
    if (app.child.exitCode !== null) page = await launch();
    addon.linkIsGone = false;
    const proxy = await startProxy();
    await settingsPage(page);
    const torrents = page.getByRole("region", { name: "Torrents" });
    await button(torrents, "Set up a proxy").click();
    const form = page.getByRole("dialog", { name: "Proxy for torrents" });
    await form.getByLabel("Address").fill("127.0.0.1");
    await form.getByLabel("Port").fill(String(proxy.port));
    await button(form, "Save and test").click();
    await ready(torrents.getByText("It works.", { exact: false })).toBeVisible();
    look("proxy");
    await openFilm(page, /^Shared film/);
    await button(page, /^(Play$|Resume from)/).click();
    await torrentPicture(page);
    await moves(page, 10_000);
    const tracker = new URL(addon.torrent.tracker).host;
    console.log(`the proxy was asked ${proxy.asked.length} times`);
    expect(proxy.asked).toContain(tracker);
    // The other one is who has the film.
    expect(new Set(proxy.asked).size).toBeGreaterThan(1);
    await page.keyboard.press("Escape");
    await home(page);

    proxy.stop();
    await sleep(6000);
    const { asked } = addon.torrent;
    const sent = await uploaded();
    await openFilm(page, /^Shared film/);
    await button(page, /^(Play$|Resume from)/).click();
    await sleep(8000);
    await expect(page.locator("html.video")).toHaveCount(0);
    look("proxy-gone");
    expect(await uploaded()).toBe(sent);
    expect(addon.torrent.asked).toBe(asked);
    await page.keyboard.press("Escape");
    await settingsPage(page);
    await button(torrents, "Remove the proxy").click();
    await ready(torrents.getByText("Torrents use your own connection.")).toBeVisible();
    await close();
  }, { goOn: true });

  await step("meets the start targets, while torrents are tested and lists are read", async () => {
    page = await launch();
    addon.timedTorrents = true;
    await installAddon(page, addon.address.replace("/manifest.json", "/many/manifest.json"), "Many lists");
    const read = addon.pagesRead;
    await meetsTargets(page, addon);
    console.log(`${addon.pagesRead - read} pages of lists were read meanwhile`);
    expect(addon.pagesRead - read).toBeGreaterThan(50);
    await close();
  }, { goOn: true, minutes: 6 });

  await step("goes from a torrent that nobody has any more to a link", async () => {
    page = await launch();
    await settingsPage(page);
    // Then the torrent comes first, although it is the slower one.
    await page.getByLabel("Usual quality").selectOption("720p");
    await openFilm(page, /^Film with both/);
    await button(page, /^(Play$|Resume from)/).click();
    await torrentPicture(page);
    await playsFrom(page, "Shared 720p", 10_000);
    addon.torrent.stop();
    await seek(page, 180);
    const lost = Date.now();
    await playsFrom(page, "Linked 1080p", 40_000);
    await moves(page, 10_000);
    console.log(`the link plays ${Date.now() - lost} ms later, at ${await position(page)} s`);
    expect(Math.abs((await position(page)) - 180)).toBeLessThan(15);
    look("torrent-to-link");
    await close();
  }, { goOn: true });

  await step("follows the colours of Windows while it runs", async () => {
    page = await launch();
    await settingsPage(page);
    const shown = () => page.evaluate(() => ({
      accent: window.accentColour,
      scheme: document.documentElement.style.colorScheme,
      ground: document.documentElement.style.getPropertyValue("--ground"),
    }));
    const before = await shown();
    console.log("colours", before);
    expect(before.accent).toMatch(/^#[0-9a-f]{6}$/);
    look("colours-before");
    const script = join(import.meta.dirname, "app-colours.ps1");
    const other = before.scheme === "dark" ? "light" : "dark";
    try {
      powershell("-File", script, other);
      await ready.poll(async () => (await shown()).scheme).toBe(other);
      expect((await shown()).ground).not.toBe(before.ground);
      // The window heard of it as well, so it would also have told a new accent.
      await ready.poll(() => readFileSync(trace, "utf8")).toMatch(/: accent #[0-9a-f]{6}/);
      look("colours-after");
    } finally {
      powershell("-File", script, before.scheme);
    }
    await close();
  }, { goOn: true });

  await step("says which parts it has, and asks GitHub for updates", async () => {
    page = await launch();
    await settingsPage(page);
    const updates = page.getByRole("region", { name: "Updates" });
    // It looks by itself at the start. When that found nothing, the button has the other name.
    const check = button(updates, /^(Check for updates|Try again)$/);
    await ready(check).toBeEnabled();
    await check.click();
    // GitHub answers what is true that day. The installer test tries every step of an update.
    await ready(updates.getByRole("status")).toHaveText(
      /^(This is the newest version\.|No release was found\.|Version \S+ is available)/);
    await ready(updates.getByText("9.1.0", { exact: true })).toBeVisible();
    await ready(updates.getByText(/^mpv/)).toBeVisible();
    await updates.scrollIntoViewIfNeeded();
    look("updates");
    await close();
  }, { goOn: true });

  await step("exports a profile and the log without private parts", async () => {
    page = await launch();
    await openFilm(page);
    await button(page, /^(Play$|Resume from)/).click();
    await picture(page);
    await page.keyboard.press("Escape");
    await page.getByRole("link", { name: "Addons" }).click();
    await page.getByRole("link", { name: "Profiles" }).click();
    const plain = readFileSync(await exportProfile(page, false), "utf8");
    expect(plain).toContain("Test addon");
    for (const secret of [KEY, "127.0.0.1"]) expect(plain).not.toContain(secret);
    // This one is asked to hold the link.
    expect(readFileSync(await exportProfile(page, true), "utf8")).toContain(KEY);
    await settingsPage(page);
    await button(page, "Export log").click();
    const log = readFileSync(await savedFile(page.getByRole("region", { name: "Diagnostics" })));
    console.log(log.toString().split("\n").slice(0, 12).join("\n"));
    expect(log.toString()).toContain("First picture");
    expect(secrets().some((secret) => log.includes(secret))).toBe(false);
    for (const private_ of ["Test film", "film.json", ".mkv", process.env.USERPROFILE]) {
      expect(log.toString()).not.toContain(private_);
    }
    look("diagnostics");
  });

  await step("deletes all data and starts afresh", async () => {
    await button(page, "Delete all data").click();
    await button(page.getByRole("dialog"), "Delete all data").click();
    await ready(page.getByRole("link", { name: "Install an addon" })).toBeVisible();
    await page.getByRole("link", { name: "Library" }).click();
    await ready(page.getByText("Nothing is saved yet")).toBeVisible();
  });

  await step("opens a stremio link in the running app, if wanted", async () => {
    expect(linkCommand()).toBe(null);
    await settingsPage(page);
    const wanted = page.getByLabel("Open stremio:// links with this app");
    await wanted.check();
    await ready.poll(linkCommand).toContain(exe);
    const link = addon.address.replace(/^https?/, "stremio");
    powershell("-Command", `Start-Process '${link}'`);
    const dialog = page.getByRole("dialog", { name: "Install an addon" });
    await ready(dialog.getByRole("heading", { name: "Test addon" })).toBeVisible();
    await ready.poll(() => app.running()).toBe(1);
    look("link");
    await page.keyboard.press("Escape");
    await expect(dialog).toHaveCount(0);
    await wanted.uncheck();
    await ready.poll(linkCommand).toBe(null);
  });

  await step("imports the profile, and its addon answers again", async () => {
    await page.getByRole("link", { name: "Addons" }).click();
    await page.getByRole("link", { name: "Profiles" }).click();
    await button(page, "Import a profile").click();
    const dialog = page.getByRole("dialog");
    await dialog.locator('input[type="file"]').setInputFiles({
      name: "moved.json", mimeType: "application/json", buffer: readFileSync(saved[1]),
    });
    await ready(dialog.getByText("Test addon")).toBeVisible();
    await dialog.getByLabel("Name").fill("Moved");
    await button(dialog, "Import").click();
    await ready(button(page, "Profile Moved")).toBeVisible();
    look("profiles");
    await openFilm(page);
    await button(page, "Play").click();
    await picture(page);
    await page.keyboard.press("Escape");
  });

  await step("installs an addon from another addon's list", async () => {
    await page.getByRole("link", { name: "Addons", exact: true }).click();
    await page.getByRole("link", { name: "Addons it lists" }).click();
    await ready(page.getByRole("heading", { name: "Listed by Test addon" })).toBeVisible();
    await button(page, "Install Listed addon").click();
    const dialog = page.getByRole("dialog");
    await dialog.getByRole("button", { name: "Install", exact: true }).click({ timeout: 10_000 });
    await ready(dialog.getByText("Listed addon is installed.")).toBeVisible();
    await button(dialog, "Done").click();
    look("addon-list");
    await button(page, "Back").click();
    await ready(page.getByRole("article", { name: "Listed addon" })).toBeVisible();
    // Its address is looked for in the last step.
    await close();
  });

  if (compare) {
    await step("the comparison program measures the same as the app", async () => {
      page = await launch();
      await comparisonAgrees(page, compare, out);
      await close();
    }, { goOn: true, minutes: 6 });
  }

  await step("opens fully on the screen", async () => {
    page = await launch();
    look("whole-window");
    const box = await page.evaluate(() => ({
      left: screenX, top: screenY, right: screenX + innerWidth, bottom: screenY + innerHeight,
      width: screen.availWidth, height: screen.availHeight,
    }));
    console.log(JSON.stringify(box));
    await close();
    expect(box.left).toBeGreaterThanOrEqual(0);
    expect(box.top).toBeGreaterThanOrEqual(0);
    expect(box.right).toBeLessThanOrEqual(box.width);
    expect(box.bottom).toBeLessThanOrEqual(box.height);
  }, { goOn: true });

  await step("stores no readable address of an addon, video, subtitle, poster or torrent", async () => {
    await sleep(2000);
    expect(leaks()).toEqual([]);
  });
} catch (error) {
  try {
    look("failed");
  } catch {
    // The first error matters more than the missing screenshot.
  }
  throw error;
} finally {
  app.kill();
  addon.stop();
  for (const path of saved) rmSync(path, { force: true });
  app.printTrace();
}
process.exit(app.failures ? 1 : 0);
