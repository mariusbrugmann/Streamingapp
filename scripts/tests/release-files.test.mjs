import { createHash, generateKeyPairSync, sign } from "node:crypto";
import { cpSync, mkdirSync, mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { beforeEach, expect, test } from "vitest";
import { obstacles, releaseFiles } from "../release-files.mjs";

const NAME = "Example_1.2.3_x64-setup.exe";
let folder;

/** A key in the form that Tauri writes, and what it makes of a file. */
function key(id) {
  const { publicKey, privateKey } = generateKeyPairSync("ed25519");
  const pack = (...parts) => Buffer.concat(parts.map((part) => Buffer.from(part))).toString("base64");
  const wrap = (text) => Buffer.from(text).toString("base64");
  const raw = publicKey.export({ format: "der", type: "spki" }).subarray(-32);
  return {
    public: wrap(`untrusted comment: key\n${pack("Ed", id, raw)}\n`),
    sign: (content) => {
      const hash = createHash("blake2b512").update(content).digest();
      return `${wrap(`untrusted comment: x\n${pack("ED", id, sign(null, hash, privateKey))}\ntrusted comment: y\nz\n`)}\n`;
    },
  };
}
const ours = key("12345678");
beforeEach(() => {
  folder = mkdtempSync(join(tmpdir(), "release-"));
  writeFileSync(join(folder, NAME), "installer");
  writeFileSync(join(folder, `${NAME}.sig`), ours.sign("installer"));
  writeFileSync(join(folder, "mpv-source.tar.xz"), "source");
});
const make = (version, notes = "Better.") => releaseFiles(folder, version, notes, ours.public);

test("describes the update and adds up every file", () => {
  make("1.2.3");
  const latest = JSON.parse(readFileSync(join(folder, "latest.json"), "utf8"));
  expect(latest).toEqual({
    version: "1.2.3",
    notes: "Better.",
    platforms: {
      "windows-x86_64": {
        signature: readFileSync(join(folder, `${NAME}.sig`), "utf8").trim(),
        url: `https://github.com/mariusbrugmann/Streamingapp/releases/download/v1.2.3/${NAME}`,
      },
    },
  });
  const sums = readFileSync(join(folder, "SHA256SUMS"), "utf8").trim().split("\n");
  expect(sums).toHaveLength(4);
  const hash = createHash("sha256").update("installer").digest("hex");
  expect(sums).toContain(`${hash}  ${NAME}`);
});

test("spaces in the name become what GitHub makes of them", () => {
  writeFileSync(join(folder, "My App_2.0.0_x64-setup.exe"), "x");
  writeFileSync(join(folder, "My App_2.0.0_x64-setup.exe.sig"), ours.sign("x"));
  make("2.0.0");
  const latest = JSON.parse(readFileSync(join(folder, "latest.json"), "utf8"));
  expect(latest.platforms["windows-x86_64"].url).toMatch(/v2\.0\.0\/My\.App_2\.0\.0_x64-setup\.exe$/);
  expect(readFileSync(join(folder, "SHA256SUMS"), "utf8")).toContain("  My.App_2.0.0_x64-setup.exe");
});

test("refuses an installer of another version, and one that is not signed", () => {
  expect(() => make("1.2.4")).toThrow("1.2.4");
  expect(() => make("v1.2.3")).toThrow("v1.2.3");
  writeFileSync(join(folder, "Example_3.0.0_x64-setup.exe"), "x");
  expect(() => make("3.0.0")).toThrow(".sig");
});

test("refuses a signature that installed apps would refuse", () => {
  const signature = join(folder, `${NAME}.sig`);
  const refused = "not signed with the key that the app trusts";
  writeFileSync(signature, key("87654321").sign("installer"));
  expect(() => make("1.2.3")).toThrow(refused);
  writeFileSync(signature, key("12345678").sign("installer"));
  expect(() => make("1.2.3")).toThrow(refused);
  writeFileSync(signature, ours.sign("another file"));
  expect(() => make("1.2.3")).toThrow(refused);
});

test("a release needs a name, a key, notes and the right tag", () => {
  const config = "apps/desktop/src-tauri/tauri.conf.json";
  const root = join(import.meta.dirname, "../..");
  for (const file of ["Cargo.toml", config]) cpSync(join(root, file), join(folder, file));
  const version = /\nversion = "([^"]+)"/.exec(readFileSync(join(root, "Cargo.toml"), "utf8"))[1];
  const ready = JSON.parse(readFileSync(join(root, config), "utf8"));
  const write = (name, pubkey) => {
    ready.productName = name;
    ready.plugins.updater.pubkey = pubkey;
    writeFileSync(join(folder, config), JSON.stringify(ready));
  };
  write("Streamingapp", "REPLACE-WITH-THE-PUBLIC-KEY");
  expect(obstacles(folder, "v99.0.0")).toHaveLength(4);
  write("Example", "dW50cnVzdGVk");
  expect(obstacles(folder, `v${version}`)).toEqual([`docs/releases/${version}.md is missing.`]);
  mkdirSync(join(folder, "docs/releases"), { recursive: true });
  writeFileSync(join(folder, `docs/releases/${version}.md`), "First.");
  expect(obstacles(folder, `v${version}`)).toEqual([]);
});
