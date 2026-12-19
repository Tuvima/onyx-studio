// Downloads the pinned Pyodide release (Python for WebAssembly, MPL-2.0) from the project's GitHub release,
// checks its SHA-256 against the value pinned below, and unpacks only what the Python sandbox (P42) ships:
// Python itself, the standard library, and numpy, pandas and matplotlib with everything they need.
// Result: public/pyodide/ (git-ignored; Vite copies it into the app). Nothing is ever fetched at run time.
//
// Usage: node scripts/fetch-pyodide.mjs
// Needs GitHub only (github.com and its release-assets host), like fetch-uv.

import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { createReadStream, createWriteStream, copyFileSync, existsSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { pipeline } from "node:stream/promises";
import { Readable } from "node:stream";
import { fileURLToPath } from "node:url";

const VERSION = "314.0.8";
const URL_ = `https://github.com/pyodide/pyodide/releases/download/${VERSION}/pyodide-${VERSION}.tar.bz2`;
// SHA-256 of that archive, pinned here (computed from the official release asset).
const SHA256 = "ce4ac9b450c22b1cee278ddda7c12ee5b83acb1f967d0675fff189be6739e574";
// The packages the app ships (keep equal to PYTHON_PACKAGES in src/lib/sandbox/limits.ts and PACKAGES in
// crates/core/src/sandbox.rs; a test keeps them equal). Their dependencies come from the release's own lock file.
export const PACKAGES = ["numpy", "pandas", "matplotlib"];
// SHA-256 of the archive's own pyodide-lock.json (the release's list of every wheel and its hash). It is the
// anchor for the manifest of kept files: a restored cache is only trusted if it still traces back to this.
export const LOCK_SHA256 = "5dc2fc119108bc148c7457dc86e7675b5c87e1cafd420b9c34c1eaef7b36c010";
const CORE = ["pyodide.mjs", "pyodide.asm.mjs", "pyodide.asm.wasm", "python_stdlib.zip"];

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "public", "pyodide");
const stamp = join(outDir, ".version");
const wanted = `${VERSION}:${SHA256}:${PACKAGES.join(",")}`;
const MANIFEST = ".manifest.json";
const KEPT_EXTRA = new Set([MANIFEST, ".version"]);

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();

async function main() {
  const check = await checkInstall(outDir, wanted);
  if (check.ok) {
    console.log(`Pyodide ${VERSION} is already in public/pyodide (every file re-checked)`);
    return;
  }
  if (existsSync(outDir)) {
    console.log(`Re-fetching Pyodide: ${check.reason}`);
    rmSync(outDir, { recursive: true, force: true });
  }
  const work = mkdtempSync(join(tmpdir(), "pyodide-fetch-"));
  try {
    const archive = join(work, "pyodide.tar.bz2");
    console.log(`Downloading Pyodide ${VERSION} (about 340 MB, only a few MB are kept)`);
    // GitHub occasionally times out or answers 5xx for a moment; try a few times before giving up.
    let actual = "";
    for (let attempt = 1; ; attempt++) {
      try {
        const res = await fetch(URL_, { redirect: "follow" });
        if (!res.ok || !res.body) {
          const err = new Error(`Download failed (${res.status}) for ${URL_}`);
          if (res.status < 500 && res.status !== 429) err.final = true;
          throw err;
        }
        const hash = createHash("sha256");
        await pipeline(Readable.fromWeb(res.body), async function* (source) {
          for await (const chunk of source) {
            hash.update(chunk);
            yield chunk;
          }
        }, createWriteStream(archive));
        actual = hash.digest("hex");
        break;
      } catch (err) {
        if (err.final || attempt >= 4) throw err;
        const wait = 5000 * attempt;
        console.log(`Download attempt ${attempt} failed (${err.message}); trying again in ${wait / 1000} s`);
        await new Promise((r) => setTimeout(r, wait));
      }
    }
    if (actual !== SHA256) throw new Error(`SHA-256 mismatch for pyodide-${VERSION}.tar.bz2: expected ${SHA256}, got ${actual}. Nothing was installed.`);
    console.log(`SHA-256 verified (${actual})`);

    // The lock file says which wheels the packages need.
    const tarBin = process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar";
    const extract = join(work, "extract");
    mkdirSync(extract);
    execFileSync(tarBin, ["-xjf", archive, "-C", extract, "pyodide/pyodide-lock.json"], { stdio: "inherit" });
    const lockHash = await sha256File(join(extract, "pyodide", "pyodide-lock.json"));
    if (lockHash !== LOCK_SHA256) throw new Error(`pyodide-lock.json does not match the pinned value (got ${lockHash}). Nothing was installed.`);
    const lock = JSON.parse(readFileSync(join(extract, "pyodide", "pyodide-lock.json"), "utf8"));
    const needed = new Set();
    const visit = (name) => {
      if (needed.has(name)) return;
      const p = lock.packages[name];
      if (!p) throw new Error(`The release has no package called ${name}`);
      needed.add(name);
      p.depends.forEach(visit);
    };
    PACKAGES.forEach(visit);
    const wheels = [...needed].map((n) => lock.packages[n].file_name);
    execFileSync(tarBin, ["-xjf", archive, "-C", extract, ...[...CORE, ...wheels].map((f) => `pyodide/${f}`)], { stdio: "inherit" });

    // Check each wheel against the release's own lock file, then keep a lock file that lists only these.
    rmSync(outDir, { recursive: true, force: true });
    mkdirSync(outDir, { recursive: true });
    const trimmed = { info: lock.info, packages: {} };
    for (const n of needed) {
      const p = lock.packages[n];
      const file = join(extract, "pyodide", p.file_name);
      const sum = await sha256File(file);
      if (sum !== p.sha256) throw new Error(`${p.file_name} does not match the release's lock file`);
      trimmed.packages[n] = p;
      copyFileSync(file, join(outDir, p.file_name));
    }
    for (const f of CORE) copyFileSync(join(extract, "pyodide", f), join(outDir, f));
    writeFileSync(join(outDir, "pyodide-lock.json"), JSON.stringify(trimmed));
    writeFileSync(join(outDir, "NOTICE.txt"), notice([...needed].map((n) => `${n} ${lock.packages[n].version}`)));
    // A manifest of every kept file; its own hash goes into the version stamp.
    const manifestText = JSON.stringify(await buildManifest(outDir));
    writeFileSync(join(outDir, MANIFEST), manifestText);
    writeFileSync(stamp, `${wanted}\n${sha256Text(manifestText)}`);
    console.log(`Wrote ${outDir} (${needed.size} packages)`);
  } finally {
    rmSync(work, { recursive: true, force: true });
  }
}

function sha256Text(t) {
  return createHash("sha256").update(t).digest("hex");
}

/** SHA-256 of every kept file (all but the manifest and stamp), plus the pinned lock-file hash it traces back to. */
export async function buildManifest(dir) {
  const files = {};
  for (const name of readdirSync(dir).sort()) {
    if (KEPT_EXTRA.has(name)) continue;
    files[name] = await sha256File(join(dir, name));
  }
  return { lock: LOCK_SHA256, files };
}

/**
 * Is public/pyodide exactly what an earlier run wrote? Runs every time, including when the version stamp matches
 * (for example a restored CI cache): the stamp, the manifest's own hash, the manifest's link to the pinned lock
 * file, every kept file, and the wheels against the trimmed lock file. Returns { ok } or { ok: false, reason }.
 */
export async function checkInstall(dir, stampWanted) {
  try {
    const stampFile = join(dir, ".version");
    if (!existsSync(stampFile)) return { ok: false, reason: "no version stamp" };
    const [version, manifestHash] = readFileSync(stampFile, "utf8").split("\n");
    if (version !== stampWanted) return { ok: false, reason: "version stamp differs" };
    const manifestText = readFileSync(join(dir, MANIFEST), "utf8");
    if (!manifestHash || sha256Text(manifestText) !== manifestHash) return { ok: false, reason: "manifest was changed" };
    const manifest = JSON.parse(manifestText);
    if (manifest.lock !== LOCK_SHA256) return { ok: false, reason: "manifest does not trace to the pinned lock file" };
    const present = readdirSync(dir).filter((n) => !KEPT_EXTRA.has(n)).sort();
    const listed = Object.keys(manifest.files).sort();
    if (present.join("\n") !== listed.join("\n")) return { ok: false, reason: "the set of files changed" };
    for (const name of listed) {
      if ((await sha256File(join(dir, name))) !== manifest.files[name]) return { ok: false, reason: `${name} was changed` };
    }
    const trimmed = JSON.parse(readFileSync(join(dir, "pyodide-lock.json"), "utf8"));
    for (const p of Object.values(trimmed.packages)) {
      if (manifest.files[p.file_name] !== p.sha256) return { ok: false, reason: `${p.file_name} does not match the release's lock file` };
    }
    return { ok: true };
  } catch (e) {
    return { ok: false, reason: `could not verify (${e instanceof Error ? e.message : e})` };
  }
}

async function sha256File(path) {
  const h = createHash("sha256");
  for await (const c of createReadStream(path)) h.update(c);
  return h.digest("hex");
}

function notice(list) {
  return `Python for Onyx Studio's code sandbox
=====================================
Pyodide ${VERSION} (https://github.com/pyodide/pyodide) is licensed under the Mozilla Public License 2.0.
The Pyodide files here are the unmodified files of the official release; their source code is at
https://github.com/pyodide/pyodide/tree/${VERSION}. The licence text is at https://www.mozilla.org/MPL/2.0/.
The Python standard library (python_stdlib.zip) is under the Python Software Foundation License.
Each package below is the unmodified wheel from the same release and carries its own licence file(s) inside
(*.dist-info), all permissive (BSD, MIT, PSF, Apache-2.0, MIT-CMU):
${list.map((l) => `  - ${l}`).join("\n")}
See THIRD-PARTY-NOTICES.md in the Onyx Studio repository.
`;
}
