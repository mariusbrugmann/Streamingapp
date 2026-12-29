import { fileURLToPath } from "node:url";
import { defineConfig } from "vite";
import { palette } from "../apps/desktop/ui/src/palette.ts";

const here = (name: string) => fileURLToPath(new URL(name, import.meta.url));

/** The colours before the script runs, or without it. */
const first = (dark: boolean) =>
  Object.entries(palette("#038387", dark)).map(([name, colour]) => `--${name}:${colour}`).join(";");
const style = `:root{color-scheme:light dark;${first(false)}}`
  + `@media(prefers-color-scheme:dark){:root{${first(true)}}}`;

export default defineConfig({
  root: here("."),
  // The site lies in a folder, so every address in it is relative.
  base: "./",
  plugins: [{
    name: "first-colours",
    transformIndexHtml: () => [{ tag: "style", children: style, injectTo: "head-prepend" }],
  }],
  build: {
    outDir: "dist", target: "es2022", assetsInlineLimit: 0,
    rolldownOptions: { input: [here("index.html"), here("film.html")] },
  },
  server: { fs: { allow: [here("..")] } },
});
