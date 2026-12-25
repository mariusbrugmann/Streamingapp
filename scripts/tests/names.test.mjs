import { execFileSync } from "node:child_process";
import { globSync } from "node:fs";
import { join } from "node:path";
import { expect, test } from "vitest";

// Most of these scripts only run on Windows, half an hour after a mistake was made.
test("scripts use no name that does not exist", () => {
  const root = join(import.meta.dirname, "../..");
  let found = "";
  try {
    execFileSync(process.execPath, [
      "node_modules/typescript/bin/tsc", "--ignoreConfig", "--allowJs", "--checkJs", "--noEmit",
      "--skipLibCheck", "--strict", "false", "--target", "esnext", "--module", "nodenext",
      "--types", "node", ...globSync("scripts/*.mjs", { cwd: root }),
    ], { cwd: root, encoding: "utf8" });
  } catch (error) {
    found = error.stdout;
  }
  // Unknown names, missing files and missing exports. The rest needs types that scripts lack.
  const unknown = /error TS(2304|2552|2305|2307|2614|2724):/;
  expect(found).not.toMatch(/error TS[56]\d{3}:/);
  expect(found.split("\n").filter((line) => unknown.test(line))).toEqual([]);
}, 60_000);
