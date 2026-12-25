// Installs, updates and removes the app on Windows, and fails when something is off.
//
//   node scripts/smoke-installer.mjs setup.exe path\to\streamingapp.exe screenshots [updates]
//
// The second is a copy that was only unzipped. `updates` is a folder with old.exe and new.exe,
// installers of 0.1.0 and 0.1.1 that ask this test for updates, and test.sig and
// other.sig, made for new.exe with the key they trust and with another one.

import { execFileSync } from "node:child_process";
import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { join, resolve } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { expect } from "@playwright/test";
import {
  Driver, FOLDERS, button, installAddon, linkCommand, moves, mustBeUnused, picture, position,
  powershell, ready, settingsPage, wake,
} from "./drive-app.mjs";
import { startAddon } from "./test-addon.mjs";

const [setup, unzipped, out, updates] = process.argv.slice(2).map((path) => resolve(path));
if (!out) throw new Error("Name the installer, the unzipped app and a folder.");
mustBeUnused();

const { productName } = JSON.parse(
  readFileSync(join(import.meta.dirname, "../apps/desktop/src-tauri/tauri.conf.json"), "utf8"));
const FOLDER = join(process.env.LOCALAPPDATA, productName);
const UPDATES_PORT = 7124;

const app = new Driver(unzipped, out);
const installed = join(FOLDER, app.exe);
const uninstaller = join(FOLDER, "uninstall.exe");
const step = (...args) => app.step(...args);

function menuEntries() {
  const start = join(process.env.APPDATA, "Microsoft/Windows/Start Menu/Programs");
  return readdirSync(start, { recursive: true }).filter((name) => name.includes(productName));
}

function install(file) {
  execFileSync(file, ["/S"], { timeout: 120_000 });
  app.path = installed;
}

/** The uninstaller copies itself elsewhere and goes on from there. */
async function uninstall(...args) {
  execFileSync(uninstaller, ["/S", ...args], { timeout: 60_000 });
  await expect.poll(() => existsSync(FOLDER), { timeout: 60_000 }).toBe(false);
  expect(app.running()).toBe(0);
  // These go after the folder, and nothing may be installed before it has ended.
  await expect.poll(menuEntries, { timeout: 10_000 }).toEqual([]);
  await sleep(2000);
}

/** The addon, and the place in the film, from before. */
async function hasEverything(page) {
  const resume = button(page, "Resume Test film");
  await ready(resume).toBeVisible();
  await resume.click();
  await picture(page);
  await wake(page);
  expect(await position(page)).toBeGreaterThan(5);
  await moves(page, 5000);
}

const addon = await startAddon(7123);
const latest = { rest: Promise.resolve() };
const server = createServer((request, response) => {
  const file = latest.files?.[request.url];
  if (request.url === "/latest.json" && latest.answer) {
    response.setHeader("Content-Type", "application/json");
    return response.end(JSON.stringify(latest.answer));
  }
  if (!file) return response.writeHead(404).end();
  response.setHeader("Content-Length", file.length);
  // The second half comes when the test says so.
  response.write(file.subarray(0, file.length / 2));
  return void latest.rest.then(() => response.end(file.subarray(file.length / 2)));
});
await new Promise((done) => server.listen(UPDATES_PORT, "127.0.0.1", done));

/** What the app finds when it asks for a new version. */
function offer(version, signature, file) {
  latest.files = { "/setup.exe": file };
  latest.answer = {
    version, notes: "Test notes",
    platforms: {
      "windows-x86_64": {
        signature, url: `http://127.0.0.1:${UPDATES_PORT}/setup.exe`,
      },
    },
  };
}

const bar = (page) => page.getByRole("region", { name: "New version" });
const section = (page) => page.getByRole("region", { name: "Updates" });
async function check(page) {
  await settingsPage(page);
  await button(section(page), "Check for updates").click();
}

try {
  let page = await app.launch();
  await step("the unzipped app leaves an addon and a place in a film", async () => {
    await installAddon(page, addon.address);
    await page.getByRole("searchbox", { name: "Search" }).fill("test film");
    await page.getByRole("link", { name: /^Test film/ }).first().click({ timeout: 10_000 });
    await ready(button(page, "Play")).toBeEnabled();
    await button(page, "Play").click();
    await picture(page);
    for (let n = 0; n < 3; n++) await page.keyboard.press("ArrowRight");
    // Less than half a minute does not count as watching.
    await sleep(33_000);
    await app.close();
  });

  await step("installs for this user only", async () => {
    install(setup);
    for (const name of [app.exe, "libmpv-2.dll", "LICENSE.txt", "notices.json", "uninstall.exe"]) {
      expect(existsSync(join(FOLDER, name)), name).toBe(true);
    }
    expect(menuEntries()).toHaveLength(1);
    console.log(`${(statSync(setup).size / 1e6).toFixed(1)} MB`);
  });

  await step("goes on where the unzipped app was", async () => {
    page = await app.launch();
    await hasEverything(page);
    app.look("installed");
    await page.keyboard.press("Escape");
    await settingsPage(page);
    await page.getByRole("link", { name: /^Licences/ }).click();
    await page.getByText(/^FFmpeg /).click();
    await ready(page.getByRole("region", { name: "Licence of FFmpeg" }))
      .toContainText("GNU GENERAL PUBLIC LICENSE");
  });

  await step("installing again closes the running app, and works", async () => {
    install(setup);
    await expect.poll(() => app.running(), { timeout: 10_000 }).toBe(0);
    page = await app.launch();
    await hasEverything(page);
    await app.close();
    expect(menuEntries()).toHaveLength(1);
  });

  await step("removing it gives the links back and keeps the data", async () => {
    expect(linkCommand()).toBe(null);
    page = await app.launch();
    await settingsPage(page);
    await page.getByRole("region", { name: "Links" }).getByRole("checkbox").check();
    await ready.poll(linkCommand).toContain(FOLDER);
    await uninstall();
    expect(linkCommand()).toBe(null);
    expect(existsSync(join(FOLDERS[0], "app.db"))).toBe(true);
  });

  if (updates) {
    const file = (name) => readFileSync(join(updates, name));
    const text = (name) => file(name).toString("utf8").trim();
    const started = async () => {
      install(join(updates, "old.exe"));
      page = await app.launch();
      await check(page);
    };

    await step("an older version is not offered", async () => {
      offer("0.0.9", text("test.sig"), file("new.exe"));
      await started();
      await ready(section(page).getByRole("status")).toHaveText("This is the newest version.");
      await expect(bar(page)).toHaveCount(0);
    });

    const cut = file("new.exe");
    const refused = [
      ["signed with another key", "0.1.1", text("other.sig"), file("new.exe")],
      ["cut in half", "0.1.1", text("test.sig"), cut.subarray(0, cut.length / 2)],
      ["signed as another version", "0.1.2", text("test.sig"), file("new.exe")],
    ];
    for (const [what, ...offered] of refused) {
      await step(`refuses a file ${what}`, async () => {
        offer(...offered);
        await check(page);
        await button(bar(page), "Download").click();
        await expect(bar(page).getByRole("status")).toHaveText(
          "The update could not be verified, so it was not installed.", { timeout: 20_000 });
        await button(bar(page), "Later").click();
        expect(app.child.exitCode).toBe(null);
      });
    }

    await step("downloads during a film, installs within a minute, and keeps everything", async () => {
      offer("0.1.1", text("test.sig"), file("new.exe"));
      await check(page);
      await expect(bar(page).getByRole("status")).toHaveText("Version 0.1.1 is available");
      app.look("update");
      let send;
      latest.rest = new Promise((done) => (send = done));
      await button(bar(page), "Download").click();
      await page.getByRole("link", { name: "Home" }).click();
      await button(page, "Resume Test film").click();
      await picture(page);
      send();
      // Shorter viewings do not change the place that is kept.
      await sleep(33_000);
      await wake(page);
      const place = await position(page);
      expect(app.child.exitCode).toBe(null);
      await page.keyboard.press("Escape");
      await expect(bar(page).getByRole("status")).toHaveText("Version 0.1.1 is ready to install");
      app.look("update-ready");
      const pressed = Date.now();
      await button(bar(page), "Restart and install").click();
      await app.child.ended;
      console.log(`closed after ${Date.now() - pressed} ms`);
      await app.browser.close();
      app.child = undefined;
      page = await app.reach(60_000);
      console.log(`back after ${Date.now() - pressed} ms`);
      expect(Date.now() - pressed).toBeLessThan(60_000);
      await hasEverything(page);
      expect(await position(page)).toBeGreaterThan(place - 3);
      await page.keyboard.press("Escape");
      await settingsPage(page);
      await ready(section(page).getByText("0.1.1", { exact: true })).toBeVisible();
      await expect(page.getByRole("region", { name: "Links" }).getByRole("checkbox")).toBeChecked();
      expect(linkCommand()).toContain(FOLDER);
      expect(menuEntries()).toHaveLength(1);
      powershell("-Command", `Start-Process '${addon.address.replace("http:", "stremio:")}'`);
      await ready(page.getByRole("dialog")).toBeVisible();
      // The second one ends a moment after it has passed the link on.
      await ready.poll(() => app.running()).toBe(1);
      app.look("updated");
    });
  } else install(setup);

  await step("removing it with its data leaves nothing", async () => {
    await uninstall("/DELETEAPPDATA");
    for (const folder of FOLDERS) {
      await expect.poll(() => existsSync(folder), { timeout: 10_000 }).toBe(false);
    }
    expect(linkCommand()).toBe(null);
  });
} catch (error) {
  try {
    app.look("installer-failed");
  } catch {
    // The first error matters more than the missing screenshot.
  }
  throw error;
} finally {
  app.kill();
  addon.stop();
  server.close();
  app.printTrace();
}
process.exit(app.failures ? 1 : 0);
// Something left open must not keep it waiting.
process.exit(0);
