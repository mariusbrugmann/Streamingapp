import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "@playwright/test";

const source = join(import.meta.dirname, "../src");
const files = readdirSync(source, { recursive: true, encoding: "utf8" }).filter((f) =>
  /\.tsx?$/.test(f),
);

test("the UI imports only @app/client, react and itself", () => {
  expect(files.length).toBeGreaterThan(5);
  for (const file of files) {
    const text = readFileSync(join(source, file), "utf8");
    for (const [, from] of text.matchAll(/(?:from|import)\s*\(?\s*"([^"]+)"/g)) {
      expect(from, file).toMatch(/^(\.{1,2}\/|@app\/client(\/tauri|\/mock)?$|react(-dom\/client)?$)/);
    }
  }
});

test("addon text can never become HTML", () => {
  for (const file of files) {
    const text = readFileSync(join(source, file), "utf8");
    expect(text, file).not.toMatch(/dangerouslySetInnerHTML|innerHTML|insertAdjacentHTML/);
  }
});
