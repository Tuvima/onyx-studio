// Setup-state helpers on top of the Onyx API (get/save_setup_state, set_locations, pick_folder).
import type { DriveInfo, Goal } from "../../lib/api";
import {
  getSetupStateRaw,
  pickFolder as apiPickFolder,
  saveSetupStateRaw,
  setLocations as apiSetLocations,
} from "../../lib/api";

export interface Locations {
  app: string;
  basalt: string;
  models: string;
}

/** Everything the wizard remembers, so closing Onyx Studio at any step and coming back carries on. */
export interface SetupState {
  done: boolean;
  /** 1 Welcome … 6 Set up. */
  step: number;
  goals: Goal[];
  /** The "Also use cloud AI" tick. */
  cloud: boolean;
  locations: Locations | null;
  /** Mount of the drive chosen for models. */
  drive: string | null;
  startWithOs: boolean;
  modelId: string | null;
  packFile: string | null;
  /** Install stages already finished (`basalt`, `ffmpeg`, `model`, `server`). */
  completedStages: string[];
}

export const emptySetupState: SetupState = {
  done: false,
  step: 1,
  goals: ["chat"],
  cloud: false,
  locations: null,
  drive: null,
  startWithOs: true,
  modelId: null,
  packFile: null,
  completedStages: [],
};

/** Reads the saved wizard progress from the core. */
export async function getSetupState(): Promise<SetupState> {
  try {
    const raw = (await getSetupStateRaw()) as Partial<SetupState> | null;
    if (raw && typeof raw === "object") return { ...emptySetupState, ...raw };
  } catch {
    // fall through to a fresh state
  }
  return { ...emptySetupState };
}

/** Merges the change into the saved wizard progress and returns it. */
export async function saveSetupState(change: Partial<SetupState>): Promise<SetupState> {
  const next = { ...(await getSetupState()), ...change };
  await saveSetupStateRaw(next);
  return next;
}

/** Creates the Basalt and models folders, remembers them in the core, and saves them in the wizard state. */
export async function setLocations(locations: Locations): Promise<void> {
  const saved = await apiSetLocations(locations.basalt, locations.models);
  await saveSetupState({ locations: { app: saved.app, basalt: saved.basalt, models: saved.models } });
}

/** The system folder picker; null in the browser preview (the screen then asks for a path). */
export async function pickFolder(current: string): Promise<string | null> {
  return apiPickFolder(current);
}

// ---- pure helpers ----

export function isWindowsPath(p: string): boolean {
  return /^[A-Za-z]:[\\/]/.test(p) || p.includes("\\");
}

export function joinPath(base: string, name: string): string {
  const sep = isWindowsPath(base) ? "\\" : "/";
  return base.endsWith(sep) ? base + name : base + sep + name;
}

/** "E:\\" becomes "E:", "/mnt/data" stays. */
export function driveName(d: DriveInfo): string {
  const mount = d.mount.replace(/[\\/]+$/, "") || d.mount;
  return d.label ? `${mount}  ${d.label}` : mount;
}

export const DRIVE_KIND: Record<DriveInfo["kind"], string> = {
  nvme: "NVMe SSD",
  ssd: "SSD",
  hdd: "Hard drive",
  network: "Network drive",
  removable: "Removable drive",
  unknown: "Drive",
};

export const DRIVE_SPEED: Record<DriveInfo["speed"], string> = {
  fastest: "Fastest",
  fast: "Fast",
  slow: "Slow",
  unknown: "Unknown speed",
};

const SPEED_RANK = { fastest: 3, fast: 2, unknown: 1, slow: 0 } as const;

/** The best place for models: fastest drive first, then the roomiest. */
export function bestDrive(drives: DriveInfo[]): DriveInfo | null {
  return [...drives].sort((a, b) => SPEED_RANK[b.speed] - SPEED_RANK[a.speed] || b.freeBytes - a.freeBytes)[0] ?? null;
}

export function modelsFolderOn(d: DriveInfo): string {
  return joinPath(d.mount, "Onyx Studio Models");
}

export interface DriveNote {
  tone: "ok" | "warn" | "error";
  text: string;
}

/** The message under the Models location for the chosen drive. */
export function driveNote(d: DriveInfo, modelBytes: number): DriveNote {
  const room = modelBytes > 0 ? Math.floor(d.freeBytes / modelBytes) : 0;
  if (modelBytes > 0 && d.freeBytes < modelBytes) {
    return { tone: "error", text: "There isn't enough free space here for your first model. Pick another drive." };
  }
  if (d.speed === "slow" || d.kind === "hdd" || d.kind === "network") {
    return { tone: "warn", text: "Works, but models will take minutes to load and replies may slow down. A fast SSD is strongly recommended." };
  }
  if (room < 10) {
    return { tone: "warn", text: `Fast, but this drive fills up quickly. Room for about ${room} ${room === 1 ? "model" : "models"} of this size.` };
  }
  return { tone: "ok", text: `Fast drive with lots of room: about ${room} models of this size.` };
}
