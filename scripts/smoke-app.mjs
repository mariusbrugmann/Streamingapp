// Works the real app on Windows the way a person would, and fails when something is off.
//
//   node scripts/smoke-app.mjs path\to\streamingapp.exe folder-for-screenshots path\to\seed.exe

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { DatabaseSync } from "node:sqlite";
import { chromium, expect } from "@playwright/test";
import { FORMATS, KEY, SECONDS, TORRENT_NAME, startAddon } from "./test-addon.mjs";

const [app, out, seed] = process.argv.slice(2).map((path) => resolve(path));
const exe = basename(app);
const PORT = 9222;
const IDENTIFIER = "io.github.mariusbrugmann.streamingapp";
const FOLDERS = [process.env.APPDATA, process.env.LOCALAPPDATA].map((f) => join(f, IDENTIFIER));
const trace = join(out, "trace.txt");
const ready = expect.configure({ timeout: 10_000 });

if (!seed) throw new Error("Name the app, a folder and the seeder.");
mkdirSync(out, { recursive: true });
if (FOLDERS.some((folder) => existsSync(folder))) {
  throw new Error("This computer already has data of the app, and this test would change it.");
}

const powershell = (...args) =>
  execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", ...args], {
    encoding: "utf8",
  });

function look(name) {
  const text = powershell("-File", join(import.meta.dirname, "screen.ps1"), join(out, `${name}.png`));
  console.log(text.split("\n").find((line) => line.startsWith("SCREEN")));
  const colours = /COLOURS (.*)/.exec(text)[1].trim().split(" ");
  return Array.from({ length: 20 }, (_, row) => colours.slice(row * 20, row * 20 + 20));
}

const running = () =>
  execFileSync("tasklist", ["/FI", `IMAGENAME eq ${exe}`, "/FO", "CSV", "/NH"], {
    encoding: "utf8",
  }).split("\n").filter((line) => line.includes(exe)).length;

let browser;
let child;

async function launch() {
  rmSync(trace, { force: true });
  child = spawn(app, [], {
    env: {
      ...process.env,
      STREAMINGAPP_TRACE: trace,
      // Read by the web view itself. The app has no switch for this.
      WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
    },
  });
  child.ended = new Promise((done) => child.once("exit", done));
  const limit = Date.now() + 30_000;
  let state = "";
  for (;;) {
    if (child.exitCode !== null) throw new Error(`The app ended with code ${child.exitCode}`);
    if (Date.now() > limit) {
      const query = "Get-CimInstance Win32_Process -Filter \"Name='msedgewebview2.exe'\" | "
        + "Where-Object CommandLine -NotLike '*--type=*' | ForEach-Object CommandLine";
      console.log(powershell("-Command", query));
      throw new Error(`The page could not be reached. ${state}`);
    }
    // Connecting before the page exists can miss it, so ask for the list first.
    try {
      const list = await fetch(`http://127.0.0.1:${PORT}/json/list`, {
        signal: AbortSignal.timeout(2000),
      });
      const pages = await list.json();
      state = `pages: ${pages.map((p) => `${p.type} ${p.url}`).join(", ")}`;
      if (pages.some((p) => p.url.includes("tauri.localhost"))) break;
    } catch (error) {
      state = `${error} ${error.cause ?? ""}`;
    }
    await sleep(250);
  }
  browser = await chromium.connectOverCDP(`http://127.0.0.1:${PORT}`, { timeout: 15_000 });
  const find = () =>
    browser.contexts().flatMap((c) => c.pages()).find((p) => p.url().includes("tauri.localhost"));
  // Its address can still be on its way.
  await ready.poll(() => find() !== undefined, { message: "the app's page" }).toBe(true);
  return find();
}

async function close() {
  const started = Date.now();
  powershell("-Command", `if (-not (Get-Process -Id ${child.pid}).CloseMainWindow()) { exit 1 }`);
  const asked = Date.now();
  const ended = await Promise.race([child.ended.then(() => true), sleep(5000, false)]);
  if (!ended) {
    look("stuck");
    throw new Error("The app did not close");
  }
  console.log(`closed ${Date.now() - asked} ms after asking (${asked - started} ms to ask)`);
  expect(Date.now() - asked).toBeLessThan(2000);
  expect(running()).toBe(0);
  expect(readFileSync(trace, "utf8")).not.toContain("took too long");
  await browser.close();
}

let failures = 0;

/** With `goOn`, the steps after it do not depend on this one. */
async function step(name, work, { goOn = false } = {}) {
  const started = Date.now();
  try {
    await work();
    console.log(`ok   ${name} (${Date.now() - started} ms)`);
  } catch (error) {
    console.log(`FAIL ${name} (${Date.now() - started} ms)`);
    if (!goOn) throw error;
    console.log(error);
    failures++;
    look(`failed-${failures}`);
    if (child.exitCode === null) child.kill();
    await child.ended;
  }
}

const button = (page, name) => page.getByRole("button", { name, exact: typeof name === "string" });
const slider = (page) => page.getByRole("slider", { name: "Position" });
const position = async (page) => Number(await slider(page).getAttribute("aria-valuenow"));
const picture = (page) => page.waitForSelector("html.video", { state: "attached", timeout: 5000 });
/** Keys and movement bring the controls back. */
const wake = (page) => page.keyboard.press("Shift");

/** Video is colourful and moves; the bars above and below it are one plain colour. */
function showsVideoAndControls(first, second) {
  const middle = (rows) => rows.slice(5, 13).flatMap((row) => row.slice(1, 19));
  expect(new Set(middle(first)).size).toBeGreaterThan(5);
  expect(middle(first)).not.toEqual(middle(second));
  const bar = "262d39";
  expect(first[0].filter((colour) => colour === bar).length).toBeGreaterThan(5);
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
  await ready(button(page, /^(Play|Resume from)/)).toBeEnabled();
};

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

const LINKS = "HKCU\\Software\\Classes\\stremio\\shell\\open\\command";
/** What Windows starts for `stremio://` links, if anything. */
function linkCommand() {
  try {
    return execFileSync("reg", ["query", LINKS, "/ve"], { encoding: "utf8", stdio: "pipe" });
  } catch {
    return null;
  }
}

const settingsPage = async (page) => {
  await page.getByRole("link", { name: "Settings" }).click();
  await ready(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
};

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

/** Playing, and not only waiting for more. */
async function moves(page, timeout) {
  await wake(page);
  const from = await position(page);
  await expect.poll(async () => {
    await wake(page);
    return position(page);
  }, { timeout }).toBeGreaterThan(from + 1);
}

const addon = await startAddon(7123, seed);
try {
  let page = await launch();

  await step("installs the test addon by pasting its address", async () => {
    await page.getByRole("link", { name: "Install an addon" }).click();
    await button(page, "Install an addon").click();
    await page.getByRole("textbox", { name: /link/ }).fill(addon.address);
    await button(page, "Check").click();
    await ready(page.getByRole("heading", { name: "Test addon" })).toBeVisible();
    await button(page, "Install").click();
    await ready(page.getByText("Test addon is installed.")).toBeVisible();
    await button(page, "Done").click();
    look("addons");
  });

  await step("finds the film by search and opens it", async () => {
    await page.getByRole("searchbox", { name: "Search" }).fill("test film");
    await page.getByRole("link", { name: /^Test film/ }).click({ timeout: 10_000 });
    await ready(page.getByRole("heading", { level: 1, name: "Test film" })).toBeVisible();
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
    showsVideoAndControls(first, look("playing-later"));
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
    const second = spawn(app, []);
    const ended = new Promise((done) => second.once("exit", () => done(true)));
    expect(await Promise.race([ended, sleep(5000, false)])).toBe(true);
    expect(running()).toBe(1);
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
    await ready(page.getByLabel("Disk space")).toHaveValue("20");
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
    await button(page, /^(Play|Resume from)/).click();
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
      await page.getByRole("searchbox", { name: "Search" }).fill(name);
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
  await step("asks before the first torrent", async () => {
    addon.offersShort = false;
    page = await launch();
    await openFilm(page, /^Shared film/);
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
    await page.waitForSelector("html.video", { state: "attached", timeout: 20_000 });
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
  });

  await step("opens no port to other computers", async () => {
    const list = powershell("-Command",
      `Get-NetTCPConnection -State Listen -OwningProcess ${child.pid} | ForEach-Object LocalAddress`);
    // It has one for the player, or the question was wrong.
    expect(new Set(list.trim().split(/\s+/))).toEqual(new Set(["127.0.0.1"]));
  });

  await step("stops uploading when playback stops", async () => {
    // Back to what is not there yet, so that there is something to stop.
    await seek(page, 80);
    const before = await uploaded();
    const during = await uploaded();
    await page.keyboard.press("Escape");
    await ready(button(page, /^(Play|Resume from)/)).toBeVisible();
    const stopped = await uploaded();
    await sleep(3000);
    const after = await uploaded();
    console.log(`uploaded: ${[before, during, stopped, after].join(", ")}`);
    expect(during).toBeGreaterThan(before);
    expect(after).toBe(stopped);
  });

  await step("closes within 2 s during a torrent", async () => {
    await button(page, /^(Play|Resume from)/).click();
    await page.waitForSelector("html.video", { state: "attached", timeout: 20_000 });
    await expect(dialog()).toHaveCount(0);
    await close();
    expect(parts()).not.toEqual([]);
  });

  await step("remembers the answer and deletes old data after a restart", async () => {
    page = await launch();
    await ready.poll(parts).toEqual([]);
    await openFilm(page, /^Shared film/);
    await button(page, /^(Play|Resume from)/).click();
    await page.waitForSelector("html.video", { state: "attached", timeout: 20_000 });
    await expect(dialog()).toHaveCount(0);
    await page.keyboard.press("Escape");
    await close();
  });

  await step("exports a profile and the log without private parts", async () => {
    page = await launch();
    await openFilm(page);
    await button(page, /^(Play|Resume from)/).click();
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
    await ready.poll(running).toBe(1);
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
    await close();
  });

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
  if (child?.exitCode === null) child.kill();
  addon.stop();
  for (const path of saved) rmSync(path, { force: true });
  if (existsSync(trace)) {
    for (const line of readFileSync(trace, "utf8").trim().split("\n")) console.log(`TRACE ${line}`);
  }
}
process.exit(failures ? 1 : 0);
