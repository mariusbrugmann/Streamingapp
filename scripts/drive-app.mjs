// Starts the real app on Windows and works it the way a person would. For the smoke tests.

import { execFileSync, spawn } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync } from "node:fs";
import { basename, join } from "node:path";
import { setTimeout as sleep } from "node:timers/promises";
import { chromium, expect } from "@playwright/test";

const PORT = 9222;
const IDENTIFIER = "io.github.mariusbrugmann.streamingapp";

/** Where the app keeps what it saves. */
export const FOLDERS =
  [process.env.APPDATA, process.env.LOCALAPPDATA].map((f) => join(f, IDENTIFIER));
export const ready = expect.configure({ timeout: 10_000 });

export const powershell = (...args) =>
  execFileSync("powershell", ["-NoProfile", "-ExecutionPolicy", "Bypass", ...args], {
    encoding: "utf8", timeout: 60_000,
  });

const LINKS = "HKCU\\Software\\Classes\\stremio\\shell\\open\\command";
/** What Windows starts for `stremio://` links, if anything. */
export function linkCommand() {
  try {
    return execFileSync("reg", ["query", LINKS, "/ve"], { encoding: "utf8", stdio: "pipe" });
  } catch {
    return null;
  }
}

/** Refuses to run where someone uses the app. */
export function mustBeUnused() {
  if (FOLDERS.some((folder) => existsSync(folder))) {
    throw new Error("This computer already has data of the app, and this test would change it.");
  }
}

export const button = (page, name) =>
  page.getByRole("button", { name, exact: typeof name === "string" });
export const slider = (page) => page.getByRole("slider", { name: "Position" });
export const position = async (page) => Number(await slider(page).getAttribute("aria-valuenow"));
export const picture = (page) =>
  page.waitForSelector("html.video", { state: "attached", timeout: 5000 });
/** Keys and movement bring the controls back. */
export const wake = (page) => page.keyboard.press("Shift");

/** Playing, and not only waiting for more. */
export async function moves(page, timeout) {
  await wake(page);
  const from = await position(page);
  await expect.poll(async () => {
    await wake(page);
    return position(page);
  }, { timeout }).toBeGreaterThan(from + 1);
}

export async function settingsPage(page) {
  await page.getByRole("link", { name: "Settings" }).click();
  await ready(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
}

export async function installAddon(page, address, name = "Test addon") {
  await page.getByRole("link", { name: "Addons", exact: true }).click();
  await button(page, "Install an addon").click();
  await page.getByRole("textbox", { name: /link/ }).fill(address);
  await button(page, "Check").click();
  await ready(page.getByRole("heading", { name })).toBeVisible();
  await button(page, "Install").click();
  await ready(page.getByText(`${name} is installed.`)).toBeVisible();
  await button(page, "Done").click();
}

/** One app, whose screenshots go to `out`. `path` can change when it is installed elsewhere. */
export class Driver {
  browser;
  child;
  failures = 0;

  constructor(path, out) {
    this.path = path;
    this.out = out;
    this.trace = join(out, "trace.txt");
    this.playerLog = join(out, "trace.mpv.log");
    mkdirSync(out, { recursive: true });
  }

  get exe() {
    return basename(this.path);
  }

  look(name) {
    const script = join(import.meta.dirname, "screen.ps1");
    const text = powershell("-File", script, join(this.out, `${name}.png`));
    console.log(text.split("\n").find((line) => line.startsWith("SCREEN")));
    const colours = /COLOURS (.*)/.exec(text)[1].trim().split(" ");
    return Array.from({ length: 20 }, (_, row) => colours.slice(row * 20, row * 20 + 20));
  }

  running() {
    return execFileSync("tasklist", ["/FI", `IMAGENAME eq ${this.exe}`, "/FO", "CSV", "/NH"], {
      encoding: "utf8", timeout: 20_000,
    }).split("\n").filter((line) => line.includes(this.exe)).length;
  }

  async launch(args = []) {
    rmSync(this.trace, { force: true });
    this.child = spawn(this.path, args, {
      env: {
        ...process.env,
        STREAMINGAPP_TRACE: this.trace,
        // Read by the web view itself. The app has no switch for this.
        WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS: `--remote-debugging-port=${PORT}`,
      },
    });
    this.child.ended = new Promise((done) => this.child.once("exit", done));
    return this.reach();
  }

  /** The page of the app, which may have been started by something else. */
  async reach(ms = 30_000) {
    const limit = Date.now() + ms;
    let state = "";
    for (;;) {
      if (this.child && this.child.exitCode !== null) {
        throw new Error(`The app ended with code ${this.child.exitCode}`);
      }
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
    this.browser = await chromium.connectOverCDP(`http://127.0.0.1:${PORT}`, { timeout: 15_000 });
    const pages = () => this.browser.contexts().flatMap((c) => c.pages());
    const find = () => pages().find((p) => p.url().includes("tauri.localhost"));
    // Its address can still be on its way.
    await ready.poll(() => find() !== undefined, { message: "the app's page" }).toBe(true);
    return find();
  }

  async close() {
    const { child } = this;
    const started = Date.now();
    powershell("-Command", `if (-not (Get-Process -Id ${child.pid}).CloseMainWindow()) { exit 1 }`);
    const asked = Date.now();
    const ended = await Promise.race([child.ended.then(() => true), sleep(5000, false)]);
    if (!ended) {
      this.look("stuck");
      this.keepLogs("stuck");
      throw new Error("The app did not close");
    }
    const took = Date.now() - asked;
    const closing = readFileSync(this.trace, "utf8").trim().split("\n");
    console.log(`closed ${took} ms after asking (${asked - started} ms to ask): `
      + closing.slice(closing.findIndex((line) => line.endsWith("close requested"))).join(", "));
    if (took > 400) this.keepLogs(`closing-${took}`);
    expect(took).toBeLessThan(2000);
    expect(this.running()).toBe(0);
    expect(readFileSync(this.trace, "utf8")).not.toContain("took too long");
    await this.browser.close();
  }

  /** For looking at later. The next start writes over them. */
  keepLogs(name) {
    for (const path of [this.trace, this.playerLog]) {
      if (existsSync(path)) copyFileSync(path, join(this.out, `${name}-${basename(path)}`));
    }
  }

  /** With `goOn`, the steps after it do not depend on this one. */
  async step(name, work, { goOn = false, minutes = 2 } = {}) {
    const started = Date.now();
    const limit = sleep(minutes * 60_000, undefined, { ref: false }).then(() => {
      throw new Error(`Not done after ${minutes} minutes`);
    });
    try {
      await Promise.race([work(), limit]);
      console.log(`ok   ${name} (${Date.now() - started} ms)`);
    } catch (error) {
      console.log(`FAIL ${name} (${Date.now() - started} ms)`);
      if (!goOn) throw error;
      console.log(error);
      this.failures++;
      this.keepLogs(`failed-${this.failures}`);
      this.look(`failed-${this.failures}`);
      this.kill();
      await this.child?.ended;
    }
  }

  kill() {
    if (this.child?.exitCode === null) this.child.kill();
    // After an update, the installer has started it. Left running, it would keep the terminal.
    else if (this.running()) execFileSync("taskkill", ["/F", "/T", "/IM", this.exe], { timeout: 20_000 });
  }

  printTrace() {
    if (!existsSync(this.trace)) return;
    for (const line of readFileSync(this.trace, "utf8").trim().split("\n")) {
      console.log(`TRACE ${line}`);
    }
  }
}
