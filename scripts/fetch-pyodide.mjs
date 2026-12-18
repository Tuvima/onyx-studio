// Downloads the pinned Pyodide release (Python for WebAssembly, MPL-2.0) from the project's GitHub release,
// checks its SHA-256 against the value pinned below, and unpacks only what the Python sandbox (P42) ships:
// Python itself, the standard library, and numpy, pandas and matplotlib with everything they need.
// Result: public/pyodide/ (git-ignored; Vite copies it into the app). Nothing is ever fetched at run time.
//
// Usage: node scripts/fetch-pyodide.mjs
// Needs GitHub only (github.com and its release-assets host), like fetch-uv.

import { createHash } from "node:crypto";
import { execFileSync } from "node:child_process";
import { createReadStream, createWriteStream, copyFileSync, existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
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
const CORE = ["pyodide.mjs", "pyodide.asm.mjs", "pyodide.asm.wasm", "python_stdlib.zip"];

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const outDir = join(root, "public", "pyodide");
const stamp = join(outDir, ".version");
const wanted = `${VERSION}:${SHA256}:${PACKAGES.join(",")}`;

if (process.argv[1] === fileURLToPath(import.meta.url)) await main();

async function main() {
  if (existsSync(stamp) && readFileSync(stamp, "utf8") === wanted) {
    console.log(`Pyodide ${VERSION} is already in public/pyodide`);
    return;
  }
  const work = mkdtempSync(join(tmpdir(), "pyodide-fetch-"));
  try {
    const archive = join(work, "pyodide.tar.bz2");
    console.log(`Downloading Pyodide ${VERSION} (about 340 MB, only a few MB are kept)`);
    const res = await fetch(URL_, { redirect: "follow" });
    if (!res.ok || !res.body) throw new Error(`Download failed (${res.status}) for ${URL_}`);
    const hash = createHash("sha256");
    await pipeline(Readable.fromWeb(res.body), async function* (source) {
      for await (const chunk of source) {
        hash.update(chunk);
        yield chunk;
      }
    }, createWriteStream(archive));
    const actual = hash.digest("hex");
    if (actual !== SHA256) throw new Error(`SHA-256 mismatch for pyodide-${VERSION}.tar.bz2: expected ${SHA256}, got ${actual}. Nothing was installed.`);
    console.log(`SHA-256 verified (${actual})`);

    // The lock file says which wheels the packages need.
    const tarBin = process.platform === "win32" ? join(process.env.SystemRoot ?? "C:\\Windows", "System32", "tar.exe") : "tar";
    const extract = join(work, "extract");
    mkdirSync(extract);
    execFileSync(tarBin, ["-xjf", archive, "-C", extract, "pyodide/pyodide-lock.json"], { stdio: "inherit" });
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
    writeFileSync(stamp, wanted);
    console.log(`Wrote ${outDir} (${needed.size} packages)`);
  } finally {
    rmSync(work, { recursive: true, force: true });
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
