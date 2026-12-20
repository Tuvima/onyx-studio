// 0.9.1: how well a model runs on this PC, judged from the hardware alone (the graphics card's and the RAM's sizes,
// and whether the models drive is an SSD), never from what is free this minute. Mirrors `recommend::Budget` and
// `plan::estimate_fit_with` in the Rust core, so the first answer on screen matches what the app works out.
import type { Fit, FitBadge, HardwareReport, Pack } from "../../lib/api";

const MIB = 1024 * 1024;
const GIB = 1024 * MIB;

/** Graphics memory the desktop is assumed to keep (MiB): Windows, then Linux and macOS. */
export const DESKTOP_ALLOWANCE_MIB = { windows: 1536, other: 768 } as const;
/** RAM left to the operating system and everyday programs (bytes). */
export const OS_RAM_ALLOWANCE = { windows: 4 * GIB, other: 3 * GIB } as const;

export interface Budget {
  /** Graphics memory for a model on the largest card (bytes). */
  vram: number;
  /** RAM a model may use (bytes). */
  ram: number;
  /** Some drive is an SSD, so experts can be read from it. */
  ssd: boolean;
}

/** What this PC has for models. Null when there is no report (a phone, before the host answers). */
export function budgetOf(hw: HardwareReport | null | undefined): Budget | null {
  if (!hw || hw.role === "client") return null;
  const win = hw.os.family === "windows";
  // The card the AI starts on: the first supported one (RTX 50-series), as the Rust core's `router_cards` picks it.
  const wanted = hw.os.arch === "arm64" ? "12.1" : "12.0";
  const first = hw.gpus.find((g) => g.computeCap === wanted);
  const card = first ? first.vramMib : Math.max(0, ...hw.gpus.map((g) => g.vramMib));
  return {
    vram: Math.max(0, card - (win ? DESKTOP_ALLOWANCE_MIB.windows : DESKTOP_ALLOWANCE_MIB.other)) * MIB,
    ram: Math.max(0, hw.ram.totalBytes - (win ? OS_RAM_ALLOWANCE.windows : OS_RAM_ALLOWANCE.other)),
    ssd: hw.drives.some((d) => d.speed === "fastest" || d.speed === "fast"),
  };
}

export interface Estimate {
  badge: FitBadge;
  fromSsd: boolean;
}

/** The size rule: on the card with room to spare, else card and RAM, else card and SSD, else too big. */
export function estimateFit(bytes: number, b: Budget, dense = false): Estimate {
  // A dense model has to fit on the card whole: RAM and the SSD can't help it.
  if (dense) return bytes <= 0.85 * b.vram ? { badge: "fits-gpu", fromSsd: false } : { badge: "wont-run", fromSsd: false };
  const inRam = bytes <= b.vram + 0.8 * b.ram;
  if (bytes <= 0.85 * b.vram) return { badge: "fits-gpu", fromSsd: false };
  if (inRam) return { badge: "ram-help", fromSsd: false };
  if (b.ssd && bytes <= b.vram + b.ram + 64 * GIB) return { badge: "ram-help", fromSsd: true };
  return { badge: "wont-run", fromSsd: false };
}

/** A model's best version for this PC (the largest that fits the card, else the smallest that runs), as the app picks it. */
export function estimatePacks(packs: Pack[], b: Budget, dense = false): Estimate | null {
  if (packs.length === 0) return null;
  const scored = packs.map((p) => ({ p, e: estimateFit(p.totalSize, b, dense) })).filter((x) => x.e.badge !== "wont-run");
  const gpu = scored.filter((x) => x.e.badge === "fits-gpu").sort((x, y) => y.p.totalSize - x.p.totalSize)[0];
  if (gpu) return gpu.e;
  const run = [...scored].sort((x, y) => x.p.totalSize - y.p.totalSize)[0];
  if (run) return run.e;
  return estimateFit(Math.min(...packs.map((p) => p.totalSize)), b, dense);
}

export type Verdict = "gpu" | "ram" | "ssd" | "too-big";

/** The row's four words. */
export const VERDICT_WORDS: Record<Verdict, string> = {
  gpu: "Fits the graphics card",
  ram: "Graphics card + RAM",
  ssd: "Graphics card + SSD",
  "too-big": "Too big for this PC",
};

/** Colour plus words, never colour alone. */
export const VERDICT_TONE: Record<Verdict, { text: string; dot: string }> = {
  gpu: { text: "text-ok", dot: "bg-ok" },
  ram: { text: "text-ember-300", dot: "bg-ember-300" },
  ssd: { text: "text-ember-300", dot: "bg-ember-300" },
  "too-big": { text: "text-error", dot: "bg-error" },
};

export function verdictOf(badge: FitBadge | null, fromSsd = false): Verdict | null {
  if (badge === null) return null;
  return badge === "fits-gpu" ? "gpu" : badge === "wont-run" ? "too-big" : fromSsd ? "ssd" : "ram";
}

/** The verdict of a measured or estimated fit. */
export function verdictOfFit(fit: Pick<Fit, "badge" | "fromSsd" | "split"> | null | undefined): Verdict | null {
  if (!fit) return null;
  return verdictOf(fit.badge, fit.fromSsd === true || fit.split?.fromSsd === true);
}

/** "RTX 5080 16 GB · 31 GB RAM": the hardware the "Only models this PC can run" box judges by. */
export function hardwareLine(hw: HardwareReport | null | undefined): string | null {
  if (!hw || hw.role === "client") return null;
  const card = [...hw.gpus].sort((a, b) => b.vramMib - a.vramMib)[0];
  const ram = `${Math.round(hw.ram.totalBytes / GIB)} GB RAM`;
  if (!card) return ram;
  const name = card.name.replace("NVIDIA GeForce ", "").replace("NVIDIA ", "");
  return `${name} ${Math.round(card.vramMib / 1024)} GB · ${ram}`;
}
