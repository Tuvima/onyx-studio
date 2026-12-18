// @vitest-environment node
// Run by `pnpm test` (vitest picks up scripts/*.test.mjs).
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { createHash } from "node:crypto";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { buildManifest, checkInstall } from "./fetch-pyodide.mjs";

const STAMP = "test-stamp";
let dir;

/** Writes a small install the way fetch-pyodide.mjs does: kept files, trimmed lock, manifest, stamp. */
async function install() {
  const wheel = "wheel-1.whl";
  const wheelBytes = "wheel bytes";
  writeFileSync(join(dir, wheel), wheelBytes);
  writeFileSync(join(dir, "pyodide.mjs"), "core");
  writeFileSync(join(dir, "pyodide-lock.json"), JSON.stringify({ info: {}, packages: { w: { file_name: wheel, sha256: createHash("sha256").update(wheelBytes).digest("hex") } } }));
  const text = JSON.stringify(await buildManifest(dir));
  writeFileSync(join(dir, ".manifest.json"), text);
  writeFileSync(join(dir, ".version"), `${STAMP}\n${createHash("sha256").update(text).digest("hex")}`);
}

beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), "pyodide-test-"));
  mkdirSync(dir, { recursive: true });
});
afterEach(() => rmSync(dir, { recursive: true, force: true }));

describe("fetch-pyodide re-verification", () => {
  it("accepts an untouched install even though the version stamp matches", async () => {
    await install();
    expect((await checkInstall(dir, STAMP)).ok).toBe(true);
  });

  it("decides to re-fetch when a kept file was tampered with", async () => {
    await install();
    writeFileSync(join(dir, "pyodide.mjs"), "evil");
    const r = await checkInstall(dir, STAMP);
    expect(r.ok).toBe(false);
    expect(r.reason).toContain("pyodide.mjs");
  });

  it("decides to re-fetch when a file was added or removed", async () => {
    await install();
    writeFileSync(join(dir, "extra.js"), "x");
    expect((await checkInstall(dir, STAMP)).ok).toBe(false);
  });

  it("decides to re-fetch when the manifest itself was rewritten to match the tampered file", async () => {
    await install();
    writeFileSync(join(dir, "pyodide.mjs"), "evil");
    writeFileSync(join(dir, ".manifest.json"), JSON.stringify(await buildManifest(dir)));
    expect((await checkInstall(dir, STAMP)).reason).toBe("manifest was changed");
  });

  it("decides to re-fetch when the manifest does not trace to the pinned lock file", async () => {
    await install();
    const text = JSON.stringify({ ...(await buildManifest(dir)), lock: "0".repeat(64) });
    writeFileSync(join(dir, ".manifest.json"), text);
    writeFileSync(join(dir, ".version"), `${STAMP}\n${createHash("sha256").update(text).digest("hex")}`);
    expect((await checkInstall(dir, STAMP)).reason).toContain("pinned lock file");
  });

  it("decides to re-fetch when there is no manifest or the stamp differs", async () => {
    await install();
    expect((await checkInstall(dir, "other")).ok).toBe(false);
    rmSync(join(dir, ".manifest.json"));
    expect((await checkInstall(dir, STAMP)).ok).toBe(false);
  });
});
