// Pure helpers for Settings > General: the Advanced rows, presets and the guard-rail wording.
import type { FitBadge, MemorySplit, Settings } from "../../lib/api";

export interface RowOption {
  value: unknown;
  label: string;
}

export interface AdvancedRow {
  /** Basalt's own setting name (the key saved under `advanced`). */
  key: string;
  name: string;
  help: string;
  options: RowOption[];
}

const CONTEXTS = [32_768, 65_536, 131_072, 262_144, 524_288, 1_048_576];

export const ADVANCED_ROWS: AdvancedRow[] = [
  {
    key: "max-context",
    name: "Conversation length",
    help: "Tokens the model can hold. Longer uses more graphics memory.",
    options: CONTEXTS.map((n) => ({ value: n, label: n.toLocaleString("en-US") })),
  },
  {
    key: "kv",
    name: "Conversation memory format",
    help: "int8 halves memory with no measured quality loss.",
    options: [
      { value: "fp16", label: "fp16" },
      { value: "int8", label: "int8" },
      { value: "nvfp4", label: "nvfp4" },
    ],
  },
  {
    key: "drafter",
    name: "Speed-up helper",
    help: "A small helper guesses ahead; the model checks its guesses.",
    options: [
      { value: "mtp", label: "MTP drafting" },
      { value: "dflash2", label: "DFlash 2 drafting" },
      { value: "dmtp", label: "Double MTP drafting" },
    ],
  },
  {
    key: "vision",
    name: "Pictures and video",
    help: "Reads images on the graphics card, only while needed.",
    options: [
      { value: "dynamic", label: "On (dynamic)" },
      { value: null, label: "Off" },
    ],
  },
  {
    key: "mmap-experts",
    name: "Where model parts live",
    help: "Parts that don't fit on the card are read from your SSD.",
    options: [
      { value: true, label: "Read from SSD" },
      { value: false, label: "Keep in RAM" },
    ],
  },
  {
    key: "max-running",
    name: "Chats at once",
    help: "Serve several apps or people at the same time.",
    options: [1, 2, 4, 8].map((n) => ({ value: n, label: String(n) })),
  },
];

export const same = (a: unknown, b: unknown): boolean => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

/** Basalt's own value for a key, read from the config Onyx Studio writes (model entry first, then server). */
export function configValue(config: Record<string, unknown> | undefined, key: string): unknown {
  if (!config) return undefined;
  const models = config.models;
  const entry = Array.isArray(models) ? (models[0] as Record<string, unknown> | undefined) : undefined;
  if (entry && key in entry) return entry[key];
  const server = config.server as Record<string, unknown> | undefined;
  if (server && key in server) return server[key];
  return undefined;
}

export interface ShownRow {
  row: AdvancedRow;
  /** Options, plus the current value when Basalt chose one that is not in the list. */
  options: RowOption[];
  /** Index into `options`, or -1 when not known. */
  selected: number;
  changed: boolean;
}

/** What one Advanced row shows: the user's override if there is one, otherwise what Onyx Studio chose. */
export function showRow(row: AdvancedRow, advanced: Record<string, unknown>, config: Record<string, unknown> | undefined): ShownRow {
  const changed = row.key in advanced;
  const current = changed ? advanced[row.key] : configValue(config, row.key);
  const options = [...row.options];
  let selected = current === undefined ? -1 : options.findIndex((o) => same(o.value, current));
  if (selected === -1 && current !== undefined) {
    options.push({ value: current, label: typeof current === "number" ? current.toLocaleString("en-US") : String(current) });
    selected = options.length - 1;
  }
  return { row, options, selected, changed };
}

/** Sets or clears (back to recommended) one Advanced override. */
export function withOverride(settings: Settings, key: string, value: unknown, clear = false): Settings {
  const advanced = { ...settings.advanced };
  if (clear) delete advanced[key];
  else advanced[key] = value;
  return { ...settings, advanced };
}

export interface PresetChoice {
  name: string;
  simple: Settings["simple"];
  advanced: Record<string, unknown>;
}

export const BUILT_IN_PRESETS: PresetChoice[] = [
  { name: "Recommended", simple: { conversationLength: "long", thinking: "deep", saveMemory: false }, advanced: {} },
  { name: "Longest memory", simple: { conversationLength: "longest", thinking: "deep", saveMemory: true }, advanced: {} },
  { name: "Fastest replies", simple: { conversationLength: "standard", thinking: "off", saveMemory: false }, advanced: {} },
];

export function applyPreset(settings: Settings, p: PresetChoice): Settings {
  return { ...settings, simple: p.simple, advanced: { ...p.advanced } };
}

export const PRESET_NAME_MAX = 40;

/** Why a preset name can't be used (plain words), or null when it is fine. Mirrors the core's rules. */
export function presetNameError(raw: string, existing: { name: string }[]): string | null {
  const name = raw.trim();
  if (name.length === 0) return "Give the preset a name.";
  if ([...name].length > PRESET_NAME_MAX) return `Use ${PRESET_NAME_MAX} characters or fewer.`;
  const lower = name.toLowerCase();
  if (BUILT_IN_PRESETS.some((p) => p.name.toLowerCase() === lower)) return `“${name}” is already a built-in preset.`;
  if (existing.some((p) => p.name.toLowerCase() === lower)) return `You already have a preset called “${name}”.`;
  return null;
}

/** Stores the current simple and advanced values as a named preset (the name is trimmed). */
export function addUserPreset(settings: Settings, rawName: string): Settings {
  const error = presetNameError(rawName, settings.presets);
  if (error) throw new Error(error);
  return { ...settings, presets: [...settings.presets, { name: rawName.trim(), simple: { ...settings.simple }, advanced: { ...settings.advanced } }] };
}

/** Removes a saved preset by name. Built-in presets are never stored, so they can't be removed. */
export function removeUserPreset(settings: Settings, name: string): Settings {
  return { ...settings, presets: settings.presets.filter((p) => p.name !== name) };
}

/** Puts a deleted preset back where it was (undo). */
export function restoreUserPreset(settings: Settings, preset: Settings["presets"][number], index: number): Settings {
  if (settings.presets.some((p) => p.name.toLowerCase() === preset.name.toLowerCase())) return settings;
  const presets = [...settings.presets];
  presets.splice(Math.min(index, presets.length), 0, preset);
  return { ...settings, presets };
}

export function isDirty(a: Settings, b: Settings): boolean {
  return !same(a.simple, b.simple) || !same(a.advanced, b.advanced);
}

export interface GuardRail {
  badge: FitBadge;
  title: string;
  tone: "ok" | "warn" | "error";
  /** Whether saving is allowed. */
  canSave: boolean;
}

export const GUARD_RAILS: Record<FitBadge, GuardRail> = {
  "fits-gpu": { badge: "fits-gpu", title: "Will start, fully on the graphics card", tone: "ok", canSave: true },
  "ram-help": { badge: "ram-help", title: "Will start, with RAM help", tone: "warn", canSave: true },
  "wont-run": { badge: "wont-run", title: "Won't start with these settings", tone: "error", canSave: false },
};

export const GUARD_BORDER = { ok: "border-ok", warn: "border-ember-300", error: "border-error" } as const;
export const GUARD_TEXT = { ok: "text-ok", warn: "text-ember-300", error: "text-error" } as const;

/** "Starts at 378,880 tokens" style lines for "Show details". */
export function contextLines(largest: Record<string, { starts: number; fits: number }>): string[] {
  return Object.entries(largest).map(([kv, v]) => `${kv}: up to ${v.starts.toLocaleString("en-US")} tokens`);
}

export interface SplitSegment {
  key: "gpuModel" | "ramModel" | "conversation" | "free";
  label: string;
  bytes: number;
  /** Share of the whole bar, 0 to 100; the four add up to 100. */
  percent: number;
  /** "12.9 GB", one decimal. */
  gb: string;
}

const SPLIT_LABELS: Record<SplitSegment["key"], string> = {
  gpuModel: "Model on the graphics card",
  ramModel: "Model in RAM",
  conversation: "Conversation memory",
  free: "Free",
};

/** The stacked bar's four parts, in order, with the sizes in GB (one decimal) and shares that add up to 100. */
export function splitSegments(split: MemorySplit): SplitSegment[] {
  const keys: SplitSegment["key"][] = ["gpuModel", "ramModel", "conversation", "free"];
  const total = keys.reduce((n, k) => n + split[k], 0);
  return keys.map((key) => ({
    key,
    label: key === "ramModel" && split.fromSsd ? "Model read from your SSD" : SPLIT_LABELS[key],
    bytes: split[key],
    percent: total > 0 ? (split[key] / total) * 100 : 0,
    gb: `${(split[key] / 1_000_000_000).toFixed(1)} GB`,
  }));
}
