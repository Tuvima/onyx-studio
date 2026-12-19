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
// SHA-256 of each archive, pinned here (same table as UV_SHA256 in crates/core/src/runtime.rs; a Rust test keeps
// them equal). Copied from astral-sh/uv's published .sha256 files for this version.
const TRIPLES = {
  "x86_64-pc-windows-msvc": { zip: true, sha256: "36f0b1614657755db8782842a627bc56f293a6275cfc5d14fa2d62b215646a55" },
  "aarch64-pc-windows-msvc": { zip: true, sha256: "7f95115162af9e345304e9b4e3c7a24e0d0e1601220103b4fbffb7c1dd6adfe9" },
  "x86_64-unknown-linux-gnu": { zip: false, sha256: "aed32e5d7f83da8d91dc5cd266791282eb2c4d0393ae825d26786d1cf72ac55c" },
  "aarch64-unknown-linux-gnu": { zip: false, sha256: "2eefc2d3869caf3d37b709ac7c06b5edf41fedae286a0c0d98f62ee20f8980b4" },
  "aarch64-apple-darwin": { zip: false, sha256: "12d7e5283a4107716389940d8b7b9eff3e5e8152edf3cf51b26d3a7b6736b4ab" },
  "x86_64-apple-darwin": { zip: false, sha256: "eb37547e938896bcaa35fb0d7e52b41cb5f62cf4e41f5ea5cc676216e8ef25ff" },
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

// GitHub occasionally times out or answers 5xx for a moment; try a few times before giving up.
// The SHA-256 check below still decides whether the bytes are accepted.
async function download(url, tries = 4) {
  for (let attempt = 1; ; attempt++) {
    try {
      const res = await fetch(url, { redirect: "follow" });
      if (res.ok) return Buffer.from(await res.arrayBuffer());
      if (res.status < 500 && res.status !== 429) throw Object.assign(new Error(`Download failed (${res.status}) for ${url}`), { final: true });
      throw new Error(`Download failed (${res.status}) for ${url}`);
    } catch (err) {
      if (err.final || attempt >= tries) throw err;
      const wait = 5000 * attempt;
      console.log(`Download attempt ${attempt} failed (${err.message}); trying again in ${wait / 1000} s`);
      await new Promise((r) => setTimeout(r, wait));
    }
  }
}

// 1. Download the archive.
console.log(`Downloading uv ${UV_VERSION} for ${triple}`);
const archive = await download(base);

// 2. Verify SHA-256 against the value pinned above (not a file fetched from the same place).
const expected = TRIPLES[triple].sha256;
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
