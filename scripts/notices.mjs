// Writes the licences of everything the app contains, for its "Licences" page.
//
//   node scripts/notices.mjs notices.json
//
// Needs cargo-about. Anything without a licence text stops it.

import { execFileSync } from "node:child_process";
import {
  existsSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";

const BETWEEN = "\n\n----\n\n";
const read = (...path) => readFileSync(join(...path), "utf8");
const byName = (a, b) => a.name.localeCompare(b.name, "en") || a.version.localeCompare(b.version);

/** libmpv, all it is built from, and what the compilers add. */
export function players(sources, written) {
  const lines = sources.split("\n").filter((line) => line.trim() && !line.startsWith("#"));
  const known = new Map(written.filter((n) => n.source).map((n) => [n.source, n]));
  const found = lines.map((line) => {
    const [, folder, address, , version] = line.trim().split(/\s+/);
    const notice = known.get(folder);
    known.delete(folder);
    if (!notice?.text && !notice?.unused) {
      throw new Error(`third-party/mpv/notices.json says nothing about ${folder}.`);
    }
    return { ...notice, version, address };
  });
  if (known.size) throw new Error(`No longer in sources.txt: ${[...known.keys()].join(", ")}`);
  return [...found.filter((n) => !n.unused), ...written.filter((n) => !n.source)]
    .map(({ name, version = "", licence, address, text }) =>
      ({ name, version, licence, address, text }));
}

/** What cargo-about found, for each crate. `ours` have the app's own licence. */
export function crates({ crates: all, licenses }, ours) {
  const id = (crate) => `${crate.name} ${crate.version}`;
  const texts = new Map();
  for (const { text, used_by: users } of licenses) {
    for (const { crate } of users) {
      const people = crate.authors.map((author) => author.replace(/\s*<.*>/, "")).join(", ");
      // Of a licence that is only named, cargo-about gives the form with its blanks.
      const filled = text.replaceAll("<year> ", "")
        .replaceAll("<copyright holders>", people || `the authors of ${crate.name}`);
      const before = texts.get(id(crate)) ?? [];
      texts.set(id(crate), [...before, filled.trim()]);
    }
  }
  return all.map((entry) => entry.package).filter((crate) => !ours.includes(crate.name))
    .map((crate) => {
      const text = texts.get(id(crate));
      if (!text) throw new Error(`No licence text for the crate ${id(crate)}.`);
      return {
        name: crate.name,
        version: crate.version,
        licence: crate.license ?? "See the text",
        address: crate.repository ?? crate.homepage ?? `https://crates.io/crates/${crate.name}`,
        text: text.join(BETWEEN),
      };
    });
}

/** The packages that are part of the page. */
export function packages(root, lock = JSON.parse(read(root, "package-lock.json"))) {
  return Object.entries(lock.packages)
    .filter(([path, entry]) =>
      path.startsWith("node_modules/") && !entry.dev && !entry.link && !entry.devOptional
      && !entry.optional)
    .map(([path, { version }]) => {
      const name = path.split("node_modules/").pop();
      const folder = join(root, path);
      const file = existsSync(folder)
        && readdirSync(folder).find((file) => /^(licen[cs]e|copying)/i.test(file));
      if (!file) throw new Error(`No licence text for the package ${name}.`);
      return {
        name,
        version,
        licence: JSON.parse(read(folder, "package.json")).license,
        address: `https://www.npmjs.com/package/${name}`,
        text: read(folder, file).trim(),
      };
    });
}

if (process.argv[1] === import.meta.filename) {
  const out = resolve(process.argv[2]);
  const root = join(import.meta.dirname, "..");
  const run = (command, args) =>
    execFileSync(command, args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 });
  // A file, because in PowerShell it refuses to write anywhere else.
  const folder = mkdtempSync(join(tmpdir(), "notices-"));
  const file = join(folder, "about.json");
  run("cargo", [
    "about", "generate", "--format", "json", "--locked", "--fail", "--output-file", file,
    "--manifest-path", "apps/desktop/src-tauri/Cargo.toml",
  ]);
  const about = JSON.parse(read(file));
  rmSync(folder, { recursive: true });
  const { packages: own } = JSON.parse(
    run("cargo", ["metadata", "--format-version", "1", "--no-deps", "--locked"]));
  const notices = [
    ...players(read(root, "third-party/mpv/sources.txt"),
      JSON.parse(read(root, "third-party/mpv/notices.json"))),
    ...crates(about, own.map((crate) => crate.name)),
    ...packages(root),
  ].sort(byName);
  writeFileSync(out, JSON.stringify(notices));
  console.log(`${notices.length} notices`);
}
