#!/usr/bin/env node
// Sets the app version in all three places that must agree, so a merge to main releases it.
// Usage: pnpm release <patch|minor|major|X.Y.Z>
import { readFileSync, writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const files = {
  tauri: join(root, "src-tauri", "tauri.conf.json"),
  pkg: join(root, "package.json"),
  cargo: join(root, "Cargo.toml"),
};

export function nextVersion(current, bump) {
  if (/^\d+\.\d+\.\d+$/.test(bump)) return bump;
  const [major, minor, patch] = current.split(".").map(Number);
  if (bump === "major") return `${major + 1}.0.0`;
  if (bump === "minor") return `${major}.${minor + 1}.0`;
  if (bump === "patch") return `${major}.${minor}.${patch + 1}`;
  throw new Error(`Use patch, minor, major or a version like 1.2.3 (got "${bump}").`);
}

function main() {
  const bump = process.argv[2];
  if (!bump) {
    console.error("Usage: pnpm release <patch|minor|major|X.Y.Z>");
    process.exit(1);
  }
  const tauri = JSON.parse(readFileSync(files.tauri, "utf8"));
  const current = tauri.version;
  const next = nextVersion(current, bump);

  tauri.version = next;
  writeFileSync(files.tauri, JSON.stringify(tauri, null, 2) + "\n");

  const pkg = JSON.parse(readFileSync(files.pkg, "utf8"));
  pkg.version = next;
  writeFileSync(files.pkg, JSON.stringify(pkg, null, 2) + "\n");

  const cargo = readFileSync(files.cargo, "utf8");
  const updated = cargo.replace(/(\[workspace\.package\][^[]*?\nversion\s*=\s*")[^"]+(")/, `$1${next}$2`);
  if (updated === cargo) throw new Error("Couldn't find the version in Cargo.toml's [workspace.package].");
  writeFileSync(files.cargo, updated);

  try {
    execFileSync("cargo", ["update", "--workspace", "--offline"], { cwd: root, stdio: "ignore" });
  } catch {
    console.warn("Note: run `cargo update --workspace` to refresh Cargo.lock.");
  }
  console.log(`Version ${current} -> ${next}. Commit it in a pull request; merging to main publishes the release.`);
}

if (process.argv[1] && fileURLToPath(import.meta.url) === process.argv[1]) main();
