// Works the real app on Windows the way a person would, and fails when something is off.
//
//   node scripts/smoke-app.mjs path\to\streamingapp.exe folder-for-screenshots

import { execFileSync, spawn } from "node:child_process";
import { existsSync, mkdirSync, readFileSync, readdirSync, rmSync } from "node:fs";
import { basename, join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chromium, expect } from "@playwright/test";
import { KEY, SECONDS, startAddon } from "./test-addon.mjs";

const [app, out] = process.argv.slice(2).map((path) => resolve(path));
const exe = basename(app);
const PORT = 9222;
const IDENTIFIER = "io.github.mariusbrugmann.streamingapp";
const FOLDERS = [process.env.APPDATA, process.env.LOCALAPPDATA].map((f) => join(f, IDENTIFIER));
const trace = join(out, "trace.txt");
const ready = expect.configure({ timeout: 10_000 });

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

async function step(name, work) {
  const started = Date.now();
  await work();
  console.log(`ok   ${name} (${Date.now() - started} ms)`);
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

/** Files of the app that contain the private part of the addon's address. */
function leaks() {
  const forms = [Buffer.from(KEY), Buffer.from(KEY, "utf16le")];
  const found = [];
  for (const folder of FOLDERS) {
    const files = readdirSync(folder, { recursive: true, withFileTypes: true });
    for (const file of files.filter((f) => f.isFile())) {
      const path = join(file.parentPath, file.name);
      const text = readFileSync(path);
      if (forms.some((form) => text.includes(form))) found.push(path);
    }
  }
  return found;
}

const addon = await startAddon();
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

  await step("a second launch leaves one window", async () => {
    const second = spawn(app, []);
    const ended = new Promise((done) => second.once("exit", () => done(true)));
    expect(await Promise.race([ended, sleep(5000, false)])).toBe(true);
    expect(running()).toBe(1);
    await wake(page);
    await ready(button(page, "Pause")).toBeVisible();
  });

  await step("closes mid-video within 2 s, with no process left", close);

  await step("starts again with its addon and volume, and plays a series", async () => {
    page = await launch();
    await page.getByRole("link", { name: /^Test series/ }).first().click({ timeout: 10_000 });
    await ready(button(page, "Play")).toBeEnabled();
    await button(page, "Play").click();
    await picture(page);
    await wake(page);
    await ready(page.getByRole("slider", { name: "Volume" })).toHaveValue("75");
    await ready(page.getByText("S1 E1 · Part 1")).toBeVisible();
  });

  await step("goes on to the next episode by itself", async () => {
    const bar = await slider(page).boundingBox();
    await page.mouse.click(bar.x + bar.width * ((SECONDS - 6) / SECONDS), bar.y + bar.height / 2);
    await expect(page.getByText("S1 E2 · Part 2").first()).toBeVisible({ timeout: 20_000 });
    const title = page.locator("header.bar", { hasText: "S1 E2 · Part 2" });
    await expect(title).toBeAttached({ timeout: 30_000 });
    await picture(page);
    look("next-episode");
  });

  await step("leaves the player and closes from a page", async () => {
    await page.keyboard.press("Escape");
    await ready(page).toHaveURL(/#\/title\/series\/series\/series%3A1%3A2$/);
    look("title");
    await close();
  });

  await step("stores no readable addon address", async () => {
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
  if (existsSync(trace)) {
    for (const line of readFileSync(trace, "utf8").trim().split("\n")) console.log(`TRACE ${line}`);
  }
}
process.exit(0);
