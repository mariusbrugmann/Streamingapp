// Adds to a folder with a signed installer what a release needs besides it.
//
//   node scripts/release-files.mjs files folder version [notes.md]
//   node scripts/release-files.mjs check tag     Stops when something is not ready.
//   node scripts/release-files.mjs version

import { createHash } from "node:crypto";
import { existsSync, readFileSync, readdirSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const RELEASES = "https://github.com/mariusbrugmann/Streamingapp/releases/download";

export function releaseFiles(folder, version, notes) {
  // GitHub does the same to the names of the files it is given.
  for (const name of readdirSync(folder)) {
    if (name.includes(" ")) renameSync(join(folder, name), join(folder, name.replaceAll(" ", ".")));
  }
  const setup = readdirSync(folder).find((name) => name.endsWith(`_${version}_x64-setup.exe`));
  if (!setup) throw new Error(`There is no installer of version ${version}.`);
  const signature = join(folder, `${setup}.sig`);
  if (!existsSync(signature)) throw new Error(`${setup}.sig is missing.`);
  const latest = {
    version,
    notes,
    platforms: {
      "windows-x86_64": {
        signature: readFileSync(signature, "utf8").trim(),
        url: `${RELEASES}/v${version}/${setup}`,
      },
    },
  };
  writeFileSync(join(folder, "latest.json"), `${JSON.stringify(latest, null, 2)}\n`);
  const sums = readdirSync(folder).filter((name) => name !== "SHA256SUMS").sort().map((name) => {
    const hash = createHash("sha256").update(readFileSync(join(folder, name))).digest("hex");
    return `${hash}  ${name}\n`;
  });
  writeFileSync(join(folder, "SHA256SUMS"), sums.join(""));
}

const read = (root, path) => readFileSync(join(root, path), "utf8");

export function appVersion(root) {
  return /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(read(root, "Cargo.toml"))[1];
}

/** Everything that still stands in the way of this release. */
export function obstacles(root, tag) {
  const version = appVersion(root);
  const config = JSON.parse(read(root, "apps/desktop/src-tauri/tauri.conf.json"));
  return [
    tag !== `v${version}` && `The tag is ${tag}, but Cargo.toml says ${version}.`,
    !existsSync(join(root, `docs/releases/${version}.md`))
      && `docs/releases/${version}.md is missing.`,
    config.plugins.updater.pubkey.startsWith("REPLACE")
      && "The public key for updates is missing: see docs/releasing.md.",
    config.productName === "Streamingapp" && "The app still has its working title.",
  ].filter(Boolean);
}

if (process.argv[1] === import.meta.filename) {
  const root = join(import.meta.dirname, "..");
  const [what, ...rest] = process.argv.slice(2);
  if (what === "version") console.log(appVersion(root));
  if (what === "check") {
    const found = obstacles(root, rest[0]);
    for (const obstacle of found) console.error(obstacle);
    process.exitCode = found.length ? 1 : 0;
  }
  if (what === "files") {
    const [folder, version, notes] = rest;
    const text = notes ? readFileSync(resolve(notes), "utf8").trim() : "";
    releaseFiles(resolve(folder), version, text);
  }
}
