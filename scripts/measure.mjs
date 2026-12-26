// Measures starts in the real app, for smoke-app.mjs.

import { spawn } from "node:child_process";
import { copyFileSync, mkdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { setTimeout as sleep } from "node:timers/promises";
import { expect } from "@playwright/test";
import { button, installAddon, picture, ready } from "./drive-app.mjs";
import { STARTS } from "./test-addon.mjs";

/** Long enough for the best source to be tested, as when someone reads the page. */
const PAGE_OPEN_MS = 1500;

/** The time that so many percent of them stay within. */
export function within(times, percent) {
  const sorted = times.toSorted((a, b) => a - b);
  return sorted[Math.ceil((sorted.length * percent) / 100) - 1];
}

const timing = (page) => page.evaluate(async () => {
  const command = { type: "getSnapshot" };
  const { snapshot } = await window.__TAURI_INTERNALS__.invoke("dispatch", { command });
  return snapshot.player.timing;
});

const goTo = (page, path) => page.evaluate((to) => void (location.hash = to), path);

/** Notes when a text first appears on the page, by the clock that the addon uses too. */
const watchFor = (page, text) => page.evaluate((wanted) => {
  window.seenAt = null;
  const look = () => {
    if (!document.querySelector("main")?.textContent.includes(wanted)) return;
    window.seenAt = Date.now();
    watcher.disconnect();
  };
  const watcher = new MutationObserver(look);
  watcher.observe(document.body, { childList: true, subtree: true, characterData: true });
}, text);

/** Notes when the button is let go, when the page lets the video through, and when that is drawn. */
const watchPlay = (page) => page.evaluate(() => {
  const times = (window.playTimes = {});
  addEventListener("pointerup", () => (times.up = performance.now(), times.at = Date.now()), { once: true, capture: true });
  const root = document.documentElement;
  const watcher = new MutationObserver(() => {
    if (!root.classList.contains("video")) return;
    watcher.disconnect();
    times.open = performance.now();
    requestAnimationFrame(() => requestAnimationFrame(() => (times.drawn = performance.now())));
  });
  watcher.observe(root, { attributes: true, attributeFilter: ["class"] });
});

/** Plays film number `n`, and says how long each part took. */
async function start(page, addon, n) {
  const id = `timed${String(n).padStart(2, "0")}`;
  await goTo(page, "/settings");
  await watchFor(page, `Source of ${id}`);
  await goTo(page, `/title/movie/${id}`);
  await ready(button(page, "Play")).toBeEnabled();
  // Play can be pressed before there is a source.
  await ready.poll(() => page.evaluate(() => window.seenAt)).toBeTruthy();
  const shown = await page.evaluate(() => window.seenAt) - addon.answered[id];
  await sleep(PAGE_OPEN_MS);
  await button(page, "Play").click();
  await picture(page);
  const { loadSentMs, firstFrameMs } = await timing(page);
  if (firstFrameMs > 1500) console.log(`film ${n} took ${firstFrameMs} ms at ${new Date().toISOString()}`);
  await page.keyboard.press("Escape");
  return { shown, handed: loadSentMs, picture: firstFrameMs };
}

export async function meetsTargets(page, addon) {
  const starts = [];
  for (let n = 1; n < STARTS; n++) starts.push(await start(page, addon, n));
  const all = (part) => starts.map((times) => times[part]);
  const say = (what, times) =>
    console.log(`MEASURED ${what}: median ${within(times, 50)} ms, 95% within ${within(times, 95)} ms`);
  say("source shown after the addon's answer", all("shown"));
  say("Play to handing the link to the player", all("handed"));
  say("Play to first picture", all("picture"));

  // Were the link two seconds away, it has to say so. Otherwise it measures nothing.
  addon.latency = 2000;
  const slow = await start(page, addon, STARTS);
  addon.latency = 100;
  console.log(`MEASURED with 2 s to the server: ${slow.picture} ms`);
  expect(slow.picture).toBeGreaterThan(2000);

  expect(Math.min(...all("shown"))).toBeGreaterThanOrEqual(0);
  expect(within(all("shown"), 95)).toBeLessThan(50);
  expect(within(all("handed"), 95)).toBeLessThan(100);
  expect(within(all("picture"), 50)).toBeLessThan(1000);
}

/** Lets start-compare time the same starts from outside, as the owner will. */
export async function comparisonAgrees(page, program, out) {
  const compare = spawn(program, [], { stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
  const mouse = spawn("powershell", [
    "-NoProfile", "-ExecutionPolicy", "Bypass", "-File", join(import.meta.dirname, "click.ps1"),
  ], { stdio: ["pipe", "pipe", "inherit"], windowsHide: true });
  const said = [];
  const clicks = [];
  try {
    createInterface({ input: compare.stdout }).on("line", (line) => said.push(line));
    createInterface({ input: mouse.stdout }).on("line", (line) => clicks.push(line));
    const link = () => said.find((line) => line.includes("/manifest.json"));
    await ready.poll(link).toBeTruthy();
    await ready.poll(() => clicks.length, { timeout: 20_000 }).toBe(1);
    await installAddon(page, link().trim(), "Start times");
    compare.stdin.write("This app\n1.0\n");

    const [own, opened, drew, late, at] = [[], [], [], [], []];
    const counted = () => said.filter((line) => / of 30: /.test(line)).length;
    for (let n = 1; n <= 30; n++) {
      await goTo(page, `/title/movie/start${String(n).padStart(2, "0")}`);
      await ready(button(page, "Play")).toBeEnabled();
      await sleep(PAGE_OPEN_MS);
      const { x, y } = await button(page, "Play").evaluate((element) => {
        const { left, top, width, height } = element.getBoundingClientRect();
        return {
          x: Math.round((screenX + left + width / 2) * devicePixelRatio),
          y: Math.round((screenY + top + height / 2) * devicePixelRatio),
        };
      });
      await watchPlay(page);
      mouse.stdin.write(`${x} ${y}\n`);
      await picture(page);
      await ready.poll(counted).toBe(n);
      own.push((await timing(page)).firstFrameMs);
      const { up, at: upAt, open, drawn } = await page.evaluate(() => window.playTimes);
      opened.push(Math.round(open - up));
      drew.push(Math.round(drawn - up));
      late.push(upAt - Number(clicks.at(-1)));
      at.push(upAt);
      await page.keyboard.press("Escape");
    }
    compare.stdin.write("\n\n");
    await new Promise((done) => compare.once("exit", done));
    const outside = said.filter((line) => / of 30: /.test(line)).map((line) => Number(/: (\d+)/.exec(line)?.[1]));
    outside.forEach((ms, n) => {
      if (ms > 1000) {
        console.log(`film ${n + 1}: seen after ${ms}, app ${own[n]}, click late ${late[n]}, let through ${opened[n]}, drawn ${drew[n]}, up at ${at[n]}`);
      }
    });
    console.log(`the app says: ${own.join(" ")}`);
    const text = readFileSync(join(program, "../comparison.txt"), "utf8");
    console.log(text);
    mkdirSync(out, { recursive: true });
    copyFileSync(join(program, "../comparison.txt"), join(out, "comparison.txt"));
    const seen = Number(/median (\d+) ms/.exec(text)[1]);
    console.log(`MEASURED from the mouse to the page: median ${within(late, 50)} ms`);
    console.log(`MEASURED until the page lets it through: median ${within(opened, 50)} ms, is drawn: ${within(drew, 50)} ms`);
    console.log(`MEASURED by the app itself: median ${within(own, 50)} ms, from outside: ${seen} ms`);
    // From outside, the way from the mouse and to the screen counts too. On GitHub's computers,
    // which draw without a graphics card, that takes some 200 ms. It is the same for every app.
    expect(seen - within(own, 50)).toBeGreaterThanOrEqual(0);
    expect(seen - within(own, 50)).toBeLessThan(300);
  } catch (error) {
    console.log(said.join("\n"));
    const player = readFileSync(join(out, "trace.mpv.log"), "utf8").split("\n")
      .filter((line) => !/libplacebo|\]\[t\]/.test(line));
    const last = player.findLastIndex((line) => line.includes("Run command: loadfile"));
    console.log(player.slice(Math.max(0, last - 60), last + 200).map((line) => `MPV ${line.slice(0, 200)}`).join("\n"));
    const seen = await page.evaluate(() => window.playTimes).catch(() => null);
    const start = await timing(page).catch(() => null);
    console.log(`the last start: ${JSON.stringify({ seen, start, clicked: clicks.at(-1) })}`);
    throw error;
  } finally {
    compare.kill();
    mouse.kill();
  }
}
