// Draws assets/icon.svg in every size that Windows shows, as one .ico file.
import { readFileSync, writeFileSync } from "node:fs";
import { chromium } from "@playwright/test";

const svg = readFileSync("assets/icon.svg", "utf8");
const browser = await chromium.launch();
const images = [];
for (const size of [16, 20, 24, 32, 40, 48, 64, 128, 256]) {
  const page = await browser.newPage({ viewport: { width: size, height: size } });
  await page.setContent(`<style>*{margin:0}svg{display:block;width:100vw;height:100vh}</style>${svg}`);
  images.push([size, await page.screenshot({ omitBackground: true })]);
}
await browser.close();

const head = Buffer.alloc(6 + 16 * images.length);
head.writeUInt16LE(1, 2);
head.writeUInt16LE(images.length, 4);
let at = head.length;
images.forEach(([size, png], n) => {
  const entry = 6 + 16 * n;
  head.writeUInt8(size % 256, entry);
  head.writeUInt8(size % 256, entry + 1);
  head.writeUInt16LE(1, entry + 4);
  head.writeUInt16LE(32, entry + 6);
  head.writeUInt32LE(png.length, entry + 8);
  head.writeUInt32LE(at, entry + 12);
  at += png.length;
});
writeFileSync("apps/desktop/src-tauri/icons/icon.ico", Buffer.concat([head, ...images.map(([, png]) => png)]));
