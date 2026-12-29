// Makes the whole site in website/dist: the page, the interface inside it, and the film's windows.
// With --serve it can be seen at http://127.0.0.1:4180 afterwards.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";
import { build } from "vite";
import { capture, serve } from "./capture.mjs";

const here = (name) => fileURLToPath(new URL(name, import.meta.url));
await build({ configFile: here("vite.config.ts"), logLevel: "warn" });
execFileSync(process.execPath, [
  here("../node_modules/vite/bin/vite.js"), "build", "--mode", "mock", "--logLevel", "warn",
  "--base", "./", "--outDir", here("dist/app"), "--emptyOutDir",
], { cwd: here("../apps/desktop/ui"), stdio: "inherit" });
await capture(here("dist"));

if (process.argv.includes("--serve")) {
  const { address } = await serve(here("dist"), 4180);
  console.log(`The site is at ${address}`);
}
