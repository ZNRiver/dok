// Added for Dok. Licensed under Apache-2.0.
import { readFileSync, writeFileSync } from "node:fs";

const tag = process.argv[2];
const number = "(?:0|[1-9][0-9]*)";
const tagPattern = new RegExp(`^v${number}\\.${number}\\.${number}$`);
if (!tag || tag !== tag.trim() || !tagPattern.test(tag)) {
  throw new Error("Pass a release tag in the format v0.0.1.");
}

const version = tag.slice(1);
const [major, minor, patch] = version.split(".").map(Number);
if (major > 255 || minor > 255 || patch > 65535) {
  throw new Error("The version exceeds the Windows installer limits.");
}

const jsonVersion = /^(\s*"version": ")[^"]+("[,]?)$/gm;
const cargoVersion = /^(version = ")[^"]+(")$/gm;
const lockVersion =
  /^(name = "dok(?:-cli|-control-protocol)?"\r?\nversion = ")[^"]+(")$/gm;
const manifests = [
  ["package.json", jsonVersion, 1],
  ["src-tauri/tauri.conf.json", jsonVersion, 1],
  ["src-tauri/tauri.windows.conf.json", jsonVersion, 1],
  ["src-tauri/Cargo.toml", cargoVersion, 2],
  ["src-tauri/Cargo.lock", lockVersion, 3],
];

const updates = manifests.map(([path, pattern, expected]) => {
  const file = new URL(`../${path}`, import.meta.url);
  const current = readFileSync(file, "utf8");
  let count = 0;
  const updated = current.replace(pattern, (_, prefix, suffix) => {
    count += 1;
    return `${prefix}${version}${suffix}`;
  });
  if (count !== expected) {
    throw new Error(`Expected ${expected} version fields in ${path}, found ${count}.`);
  }
  return { file, current, updated };
});

for (const { file, current, updated } of updates) {
  if (current !== updated) writeFileSync(file, updated);
}
