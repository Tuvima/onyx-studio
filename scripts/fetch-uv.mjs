// Downloads the pinned uv release for one target triple, checks its SHA-256,
// and places it where Tauri's bundler expects an external binary:
// src-tauri/binaries/uv-<triple>(.exe)
//
// Usage: node scripts/fetch-uv.mjs <target-triple>

import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { mkdtempSync, writeFileSync, copyFileSync, chmodSync, mkdirSync, readdirSync, statSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const UV_VERSION = "0.13.17";
const TRIPLES = {
  "x86_64-pc-windows-msvc": { zip: true },
  "x86_64-unknown-linux-gnu": { zip: false },
  "aarch64-apple-darwin": { zip: false },
  "x86_64-apple-darwin": { zip: false },
};

const triple = process.argv[2];
if (!triple || !TRIPLES[triple]) {
  console.error(`Usage: node scripts/fetch-uv.mjs <triple>\nSupported: ${Object.keys(TRIPLES).join(", ")}`);
  process.exit(1);
}

const isWindows = triple.includes("windows");
const ext = TRIPLES[triple].zip ? "zip" : "tar.gz";
const archiveName = `uv-${triple}.${ext}`;
const base = `https://github.com/astral-sh/uv/releases/download/${UV_VERSION}/${archiveName}`;

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "src-tauri", "binaries");
const outFile = join(outDir, `uv-${triple}${isWindows ? ".exe" : ""}`);
const work = mkdtempSync(join(tmpdir(), "uv-fetch-"));

async function download(url) {
  const res = await fetch(url, { redirect: "follow" });
  if (!res.ok) throw new Error(`Download failed (${res.status}) for ${url}`);
  return Buffer.from(await res.arrayBuffer());
}

// 1. Download archive and its checksum file.
console.log(`Downloading uv ${UV_VERSION} for ${triple}`);
const archive = await download(base);
const checksumText = (await download(`${base}.sha256`)).toString("utf8");

// 2. Verify SHA-256 (file format: "<hex>  <name>").
const expected = checksumText.trim().split(/\s+/)[0].toLowerCase();
if (!/^[0-9a-f]{64}$/.test(expected)) {
  throw new Error(`Checksum file for ${archiveName} is not a SHA-256 value`);
}
const actual = createHash("sha256").update(archive).digest("hex");
if (actual !== expected) {
  throw new Error(`SHA-256 mismatch for ${archiveName}: expected ${expected}, got ${actual}. Nothing was installed.`);
}
console.log(`SHA-256 verified (${actual})`);

// 3. Extract into a fresh work folder (never next to the scripts).
const archivePath = join(work, archiveName);
const extractDir = join(work, "extract");
mkdirSync(extractDir);
writeFileSync(archivePath, archive);
// On Windows use the built-in bsdtar (it opens .zip); Git Bash's GNU tar may come first on PATH and cannot.
const tarBin = process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar";
execFileSync(tarBin, ["-xf", archivePath, "-C", extractDir], { stdio: "inherit" });

function findBinary(dir) {
  const want = isWindows ? "uv.exe" : "uv";
  for (const name of readdirSync(dir)) {
    const p = join(dir, name);
    if (statSync(p).isDirectory()) {
      const found = findBinary(p);
      if (found) return found;
    } else if (name === want) {
      return p;
    }
  }
  return null;
}

const found = findBinary(extractDir);
if (!found) throw new Error(`No ${isWindows ? "uv.exe" : "uv"} inside ${archiveName}`);

// 4. Place the binary for Tauri's externalBin.
mkdirSync(outDir, { recursive: true });
copyFileSync(found, outFile);
if (!isWindows) chmodSync(outFile, 0o755);
rmSync(work, { recursive: true, force: true });
console.log(`Wrote ${outFile}`);
