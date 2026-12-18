// Builds the `onyx` command-line tool for one target triple and places it where Tauri's bundler expects an
// external binary: src-tauri/binaries/onyx-<triple>(.exe). Used by the installer and release workflows together
// with src-tauri/tauri.cli.conf.json (which lists it in `externalBin`).
//
// Usage: node scripts/build-cli.mjs <target-triple>

import { execFileSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const triple = process.argv[2];
if (!triple || !/^[a-z0-9_]+(-[a-z0-9_]+)+$/.test(triple)) {
  console.error("Usage: node scripts/build-cli.mjs <target-triple>");
  process.exit(1);
}
const isWindows = triple.includes("windows");
const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");

execFileSync("cargo", ["build", "--release", "-p", "onyx-cli", "--target", triple], { cwd: root, stdio: "inherit" });

const built = join(root, "target", triple, "release", isWindows ? "onyx.exe" : "onyx");
const outDir = join(root, "src-tauri", "binaries");
mkdirSync(outDir, { recursive: true });
const out = join(outDir, `onyx-${triple}${isWindows ? ".exe" : ""}`);
copyFileSync(built, out);
console.log(`Placed ${out}`);
