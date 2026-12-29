// Takes the windows of the film from the real interface, with its invented films.
// node website/capture.mjs <built site>: reads its app/ and writes its windows/.
import { createServer } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { chromium } from "@playwright/test";

const TYPES = {
  ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml",
  ".woff2": "font/woff2", ".png": "image/png", ".gif": "image/gif",
};

/** Serves a folder, on a free port if none is said. */
export async function serve(folder, port = 0) {
  const server = createServer(async (request, response) => {
    let path = normalize(decodeURIComponent(new URL(request.url, "http://x").pathname));
    if (path.endsWith("/")) path += "index.html";
    try {
      const body = await readFile(join(folder, path));
      response.setHeader("content-type", TYPES[extname(path)] ?? "application/octet-stream");
      response.end(body);
    } catch {
      response.statusCode = 404;
      response.end();
    }
  });
  await new Promise((done) => server.listen(port, "127.0.0.1", done));
  return { address: `http://127.0.0.1:${server.address().port}`, close: () => server.close() };
}

/** What a window must have before it is taken. On a busy computer that comes later. */
const has = (what) => (page) => page.locator(what).first().waitFor();

const LINK = "https://films.example/manifest.json";

const SHOTS = {
  empty: ["demo-empty", "/addons", has(".primary")],
  dialog: ["demo-empty", "/addons", async (page) => {
    await page.getByRole("button", { name: "Install an addon" }).click();
    await page.getByRole("textbox", { name: /addon’s link/ }).waitFor();
  }],
  review: ["demo-empty", "/addons", async (page) => {
    await page.getByRole("button", { name: "Install an addon" }).click();
    await page.getByRole("textbox", { name: /addon’s link/ }).fill(LINK);
    await page.getByRole("button", { name: "Check", exact: true }).click();
    await page.getByRole("button", { name: "Install", exact: true }).waitFor();
  }],
  filled: ["demo-empty", "/addons", async (page) => {
    await page.getByRole("button", { name: "Install an addon" }).click();
    await page.getByRole("textbox", { name: /addon’s link/ }).fill(LINK);
    await page.getByRole("button", { name: "Check", exact: true }).click();
    await page.getByRole("button", { name: "Install", exact: true }).click();
    await page.getByText("Films Addon is installed.").waitFor();
    await page.getByRole("button", { name: "Done" }).click();
    await page.getByRole("link", { name: "Home", exact: true }).click();
  }],
  home: ["demo", "/", has(".row .poster")],
  title: ["demo-title", "/title/movie/m1", async (page) => {
    await page.getByText("5 found").waitFor();
  }],
  player: ["demo-playing", "/player", has(".scrubber")],
  trying: ["demo-title", "/title/movie/m1", async (page) => {
    await page.getByText("5 found").waitFor();
    await page.getByRole("button", { name: "Play", exact: true }).click();
    await page.getByRole("heading", { name: "Trying another source" }).waitFor();
  }],
};

/** Pictures for the page, twice as sharp as they are large. */
const PICTURES = {
  home: ["demo", "/", has(".row .poster")],
  library: ["demo", "/library", has(".poster")],
  search: ["demo", "/", async (page) => {
    await page.getByRole("searchbox").fill("the");
    await page.getByRole("link", { name: /Cartographer/ }).first().waitFor();
  }],
  subtitles: ["demo-playing", "/player", async (page) => {
    await page.getByRole("button", { name: /^Subtitles/ }).click();
  }],
};

export async function capture(site) {
  const { address, close } = await serve(site);
  const browser = await chromium.launch();
  try {
    await mkdir(join(site, "windows"), { recursive: true });
    await Promise.all(Object.entries(SHOTS).map(async ([name, [scenario, route, reach]]) => {
      const page = await browser.newPage({ viewport: { width: 1280, height: 720 } });
      await page.goto(`${address}/app/?demo&scenario=${scenario}#${route}`);
      await page.waitForFunction(() => "setDark" in window);
      await page.evaluate(() => window.setDark(true));
      await reach(page);
      // Every list has come by then.
      if (["home", "filled"].includes(name)) await page.locator(".landscape").first().waitFor();
      const html = await page.evaluate(() => {
        const css = [...document.querySelectorAll('link[rel="stylesheet"]')]
          .map((link) => `<link rel="stylesheet" href="../app/${link.getAttribute("href")}">`);
        const video = document.documentElement.classList.contains("video");
        return `<!doctype html><html lang="en" class="${video ? "video" : ""}">`
          + `<head><meta charset="utf-8"><title>A window of the film</title>${css.join("")}</head>`
          // What makes a dialog lie on top is not in its text.
          + `<body>${document.getElementById("root").outerHTML}</body></html>\n`;
      });
      await writeFile(join(site, "windows", `${name}.html`), html);
      await page.close();
    }));
    await mkdir(join(site, "pictures"), { recursive: true });
    await Promise.all(Object.entries(PICTURES).map(async ([name, [scenario, route, reach]]) => {
      const page = await browser.newPage({
        viewport: { width: 1280, height: 720 }, deviceScaleFactor: 2, reducedMotion: "reduce",
      });
      await page.goto(`${address}/app/?demo&scenario=${scenario}#${route}`);
      await page.waitForFunction(() => "setDark" in window);
      await page.evaluate(() => {
        window.setAccent("#038387");
        window.setDark(true);
      });
      await reach(page);
      await page.waitForTimeout(1200);
      await page.screenshot({ path: join(site, "pictures", `${name}.png`) });
      await page.close();
    }));
    // What is seen before the film is there, and where the page is linked.
    const page = await browser.newPage({ viewport: { width: 1920, height: 1080 } });
    const fault = new Promise((_, stop) => page.once("pageerror", stop));
    await page.goto(`${address}/film.html?clean=1`);
    await Promise.race([fault, page.waitForFunction(() => "film" in window)]);
    await page.waitForTimeout(300);
    await page.screenshot({ path: join(site, "pictures", "film.jpg"), quality: 82, type: "jpeg" });
    await page.setViewportSize({ width: 1280, height: 720 });
    await page.evaluate(() => window.film.seek(8.7));
    await page.waitForTimeout(300);
    await page.screenshot({ path: join(site, "pictures", "social.png"), clip: { x: 0, y: 0, width: 1280, height: 640 } });
  } finally {
    await browser.close();
    close();
  }
}
