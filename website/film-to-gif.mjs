// Writes the film as docs/images/film.gif, for the README. Needs ffmpeg, and website/dist from
// npm run website. node website/film-to-gif.mjs
import { spawn } from "node:child_process";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import { chromium } from "@playwright/test";
import { serve } from "./capture.mjs";

const here = (name) => fileURLToPath(new URL(name, import.meta.url));
const RATE = 10;
const WIDE = 800;
const HIGH = 450;

const { address, close } = await serve(here("dist"));
const browser = await chromium.launch();
const ffmpeg = spawn("ffmpeg", [
  "-loglevel", "error", "-y", "-f", "image2pipe", "-framerate", `${RATE}`, "-i", "-", "-vf",
  "split[a][b];[a]palettegen=max_colors=128:stats_mode=full[p];[b][p]paletteuse=dither=none:diff_mode=rectangle",
  "-loop", "0", here("../docs/images/film.gif"),
], { stdio: ["pipe", "inherit", "inherit"] });
const page = await browser.newPage({ viewport: { width: WIDE, height: HIGH } });
await page.goto(`${address}/film.html?clean=1`);
await page.waitForFunction(() => "film" in window);
const seconds = await page.evaluate(() => window.SECONDS);
for (let frame = 0; frame < seconds * RATE; frame++) {
  await page.evaluate((t) => window.film.seek(t), (frame / RATE + 1.3) % seconds);
  if (!ffmpeg.stdin.write(await page.screenshot({ type: "png" }))) await once(ffmpeg.stdin, "drain");
}
ffmpeg.stdin.end();
await once(ffmpeg, "close");
await browser.close();
close();
