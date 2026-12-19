// What the simplified setup remembers (kept inside the same saved state as the first-launch check).
import { getSetupStateRaw, saveSetupStateRaw } from "../../lib/api";
import type { DriveInfo } from "../../lib/api";

export type SetupOutcome = "done" | "skipped";

async function read(): Promise<Record<string, unknown>> {
  try {
    const raw = await getSetupStateRaw();
    return raw && typeof raw === "object" ? (raw as Record<string, unknown>) : {};
  } catch {
    return {};
  }
}

/** Records that setup was finished or skipped. Either way it is never shown by itself again. */
export async function finishSetup(outcome: SetupOutcome, extra: Record<string, unknown> = {}): Promise<void> {
  await saveSetupStateRaw({ ...(await read()), done: true, setup: outcome, ...extra });
}

/** True when setup was finished or skipped before, so this is "Run setup again" (a first launch only has `done`). */
export async function setupDoneBefore(): Promise<boolean> {
  const s = (await read()).setup;
  return s === "done" || s === "skipped";
}

/** True when the person chose not to install the engine in setup (the engine bar then waits for them). */
export async function engineLater(): Promise<boolean> {
  return (await read()).engineLater === true;
}

export interface FolderChoice {
  path: string;
  drive: string;
  freeBytes: number;
  usedPercent: number;
  recommended: boolean;
}

/** One suggested folder per drive; the drive with the most free space is recommended. */
export function folderChoices(drives: DriveInfo[]): FolderChoice[] {
  const sorted = [...drives].filter((d) => d.totalBytes > 0).sort((a, b) => b.freeBytes - a.freeBytes);
  return sorted.map((d, i) => {
    const mount = d.mount.replace(/[\\/]+$/, "");
    const sep = d.mount.includes("\\") ? "\\" : "/";
    return {
      path: `${mount}${sep}Onyx`,
      drive: d.label ? `${d.label} (${mount})` : mount,
      freeBytes: d.freeBytes,
      usedPercent: Math.round(((d.totalBytes - d.freeBytes) / d.totalBytes) * 100),
      recommended: i === 0,
    };
  });
}

/** `folder` + a child, with the folder's own separator. */
export function childPath(folder: string, name: string): string {
  const sep = folder.includes("\\") ? "\\" : "/";
  return `${folder.replace(/[\\/]+$/, "")}${sep}${name}`;
}

/** The folder that holds `path` (the path itself when it has no parent). */
export function parentPath(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const i = Math.max(trimmed.lastIndexOf("\\"), trimmed.lastIndexOf("/"));
  if (i <= 0) return trimmed;
  const parent = trimmed.slice(0, i);
  return /^[A-Za-z]:$/.test(parent) ? `${parent}\\` : parent;
}
