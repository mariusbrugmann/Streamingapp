// Adds to a folder with a signed installer what a release needs besides it.
//
//   node scripts/release-files.mjs files folder version [notes.md]
//   node scripts/release-files.mjs check tag     Stops when something is not ready.
//   node scripts/release-files.mjs version

import { createHash, createPublicKey, verify } from "node:crypto";
import { existsSync, readFileSync, readdirSync, renameSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const RELEASES = "https://github.com/mariusbrugmann/Streamingapp/releases/download";

/**
 * Whether an app with this public key accepts the file. Both texts are as Tauri writes them: a
 * whole minisign file in base64, whose second line holds a kind, the key's name and the data.
 */
export function accepts(publicKey, signature, file) {
  const inside = (text) => {
    const lines = Buffer.from(text, "base64").toString("utf8").split("\n");
    const data = Buffer.from(lines[1] ?? "", "base64");
    return { name: data.subarray(2, 10), rest: data.subarray(10) };
  };
  const [key, signed] = [inside(publicKey), inside(signature)];
  if (key.rest.length !== 32 || !key.name.equals(signed.name)) return false;
  // What goes before the bare key in the form that Node reads.
  const form = Buffer.concat([Buffer.from("302a300506032b6570032100", "hex"), key.rest]);
  const hash = createHash("blake2b512").update(readFileSync(file)).digest();
  return verify(null, hash, createPublicKey({ key: form, format: "der", type: "spki" }), signed.rest);
}

export function releaseFiles(folder, version, notes, publicKey) {
  // GitHub does the same to the names of the files it is given.
  for (const name of readdirSync(folder)) {
    if (name.includes(" ")) renameSync(join(folder, name), join(folder, name.replaceAll(" ", ".")));
  }
  const setup = readdirSync(folder).find((name) => name.endsWith(`_${version}_x64-setup.exe`));
  if (!setup) throw new Error(`There is no installer of version ${version}.`);
  const signature = join(folder, `${setup}.sig`);
  if (!existsSync(signature)) throw new Error(`${setup}.sig is missing.`);
  // Nobody could update from a version that trusts another key, and it could not be repaired.
  if (!accepts(publicKey, readFileSync(signature, "utf8"), join(folder, setup))) {
    throw new Error(`${setup} is not signed with the key that the app trusts.`);
  }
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
    const config = JSON.parse(read(root, "apps/desktop/src-tauri/tauri.conf.json"));
    const publicKey = process.env.TRIAL_PUBLIC_KEY ?? config.plugins.updater.pubkey;
    releaseFiles(resolve(folder), version, text, publicKey);
  }
}
