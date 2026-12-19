// Filtering, sorting and the saved view (filters, column widths, list/detail split) of the Models screen.
import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { Ability } from "../../lib/api";
import { ABILITY_LABELS } from "./modelRows";
import type { ModelRow } from "./modelRows";

export type SizeFilter = "any" | "fits" | "s8" | "s16" | "s32";
export type FitFilter = "any" | "gpu" | "run";
export type SourceFilter = "all" | "picks" | "community" | "local";

export interface Filters {
  size: SizeFilter;
  fit: FitFilter;
  source: SourceFilter;
  maker: string;
  caps: Ability[];
  /** Community uploads that hold the same files as another row stay folded away. */
  hideCopies: boolean;
}

export const DEFAULT_FILTERS: Filters = { size: "any", fit: "any", source: "all", maker: "any", caps: [], hideCopies: false };

export const SIZE_OPTIONS: { id: SizeFilter; label: string }[] = [
  { id: "any", label: "Any" },
  { id: "fits", label: "Fits this PC" },
  { id: "s8", label: "≤ 8 GB" },
  { id: "s16", label: "≤ 16 GB" },
  { id: "s32", label: "≤ 32 GB" },
];
export const FIT_OPTIONS: { id: FitFilter; label: string }[] = [
  { id: "any", label: "Any" },
  { id: "gpu", label: "Full speed only" },
  { id: "run", label: "Runs on this PC" },
];
export const SOURCE_OPTIONS: { id: SourceFilter; label: string }[] = [
  { id: "all", label: "All" },
  { id: "picks", label: "Onyx picks" },
  { id: "community", label: "Community" },
  { id: "local", label: "On this PC" },
];
export const CAPABILITIES: Ability[] = ["pictures", "video", "reasoning", "tools", "long-documents"];

const GB = 1_000_000_000;
const SIZE_MAX: Record<SizeFilter, number> = { any: Infinity, fits: Infinity, s8: 8 * GB, s16: 16 * GB, s32: 32 * GB };

const onPc = (r: ModelRow) => r.local !== null || r.state === "downloading" || r.state === "paused";

export function passesFilters(r: ModelRow, f: Filters, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (q && ![r.name, r.maker, r.catalog?.repo ?? "", r.id].some((t) => t.toLowerCase().includes(q))) return false;
  if (f.size === "fits" && r.fit === "wont-run") return false; // unknown fits stay while they load
  if (r.bytes > SIZE_MAX[f.size]) return false;
  if (f.fit === "gpu" && r.fit !== "fits-gpu") return false;
  if (f.fit === "run" && r.fit === "wont-run") return false;
  if (f.source === "picks" && r.source !== "onyx-pick" && r.source !== "basalt-official") return false;
  if (f.source === "community" && r.source !== "community") return false;
  if (f.source === "local" && !onPc(r)) return false;
  if (f.maker !== "any" && r.maker !== f.maker) return false;
  if (f.hideCopies && r.source === "community" && r.uploads.length > 1 && !onPc(r)) return false;
  return f.caps.every((c) => r.abilities.includes(c));
}

export function makersOf(rows: ModelRow[]): string[] {
  return [...new Set(rows.map((r) => r.maker).filter(Boolean))].sort((a, b) => a.localeCompare(b));
}

export interface Pill {
  id: string;
  label: string;
}

/** The "active filter" pills, in the order they are shown; each can be removed with its ×. */
export function activePills(f: Filters, query: string, phone = false): Pill[] {
  const out: Pill[] = [];
  if (query.trim()) out.push({ id: "q", label: `Search: ${query.trim()}` });
  // A phone's pills are short ("Fits host"), so the count still fits beside them.
  if (f.size !== "any") out.push({ id: "size", label: phone ? (f.size === "fits" ? "Fits host" : (SIZE_OPTIONS.find((o) => o.id === f.size)?.label ?? "")) : `Size: ${SIZE_OPTIONS.find((o) => o.id === f.size)?.label}` });
  if (f.fit !== "any") out.push({ id: "fit", label: FIT_OPTIONS.find((o) => o.id === f.fit)?.label ?? "" });
  if (f.source !== "all") out.push({ id: "source", label: phone && f.source === "local" ? "On host" : (SOURCE_OPTIONS.find((o) => o.id === f.source)?.label ?? "") });
  if (f.maker !== "any") out.push({ id: "maker", label: `Maker: ${f.maker}` });
  for (const c of f.caps) out.push({ id: `cap:${c}`, label: ABILITY_LABELS[c] });
  if (f.hideCopies) out.push({ id: "copies", label: "Community copies hidden" });
  return out;
}

export function removePill(f: Filters, id: string): Filters {
  if (id === "size") return { ...f, size: "any" };
  if (id === "fit") return { ...f, fit: "any" };
  if (id === "source") return { ...f, source: "all" };
  if (id === "maker") return { ...f, maker: "any" };
  if (id === "copies") return { ...f, hideCopies: false };
  if (id.startsWith("cap:")) return { ...f, caps: f.caps.filter((c) => c !== id.slice(4)) };
  return f;
}

// ---- sorting ----

export type SortCol = "name" | "size" | "fit" | "downloads" | "updated";
export interface Sort {
  col: SortCol;
  dir: 1 | -1;
}

const FIT_RANK: Record<string, number> = { "fits-gpu": 0, "ram-help": 1, null: 2, "wont-run": 3 };

/** The first click on a header: words and sizes go up, popularity and dates go newest/most first. */
export function firstDir(col: SortCol): 1 | -1 {
  return col === "downloads" || col === "updated" ? -1 : 1;
}

export function nextSort(cur: Sort | null, col: SortCol): Sort {
  return cur?.col === col ? { col, dir: (cur.dir === 1 ? -1 : 1) as 1 | -1 } : { col, dir: firstDir(col) };
}

/** Sorts by a header. Rows without a value (no download count, say) always go last. */
export function sortBy(rows: ModelRow[], s: Sort): ModelRow[] {
  const val = (r: ModelRow): number | string | null => {
    switch (s.col) {
      case "name":
        return r.name.toLowerCase();
      case "size":
        return r.bytes > 0 ? r.bytes : null;
      case "fit":
        return FIT_RANK[String(r.fit)] ?? 2;
      case "downloads":
        return r.downloads;
      case "updated":
        return r.updated ? Date.parse(r.updated) || null : null;
    }
  };
  return [...rows].sort((a, b) => {
    const x = val(a);
    const y = val(b);
    if (x === null && y === null) return 0;
    if (x === null) return 1;
    if (y === null) return -1;
    return (x > y ? 1 : x < y ? -1 : 0) * s.dir;
  });
}

const SOURCE_RANK = { "onyx-pick": 0, "basalt-official": 1, "added-by-me": 2, community: 3 } as const;

/** The default order: on this PC first, loaded, the engine's pick, easiest fit, Onyx picks before community. */
export function sortBest(rows: ModelRow[]): ModelRow[] {
  const first = (a: ModelRow, b: ModelRow) => Number(b.local !== null) - Number(a.local !== null);
  return [...rows].sort(
    (a, b) =>
      first(a, b) ||
      Number(b.state === "loaded") - Number(a.state === "loaded") ||
      Number(b.best) - Number(a.best) ||
      (FIT_RANK[String(a.fit)] ?? 2) - (FIT_RANK[String(b.fit)] ?? 2) ||
      SOURCE_RANK[a.source] - SOURCE_RANK[b.source] ||
      a.name.localeCompare(b.name),
  );
}

// ---- the saved view ----

export type ColId = "name" | "size" | "fit" | "tags" | "downloads" | "updated";
export const COLUMNS: { id: ColId; label: string; min: number; def: number; align: "left" | "right"; sort?: SortCol }[] = [
  { id: "name", label: "Name", min: 160, def: 262, align: "left", sort: "name" },
  { id: "size", label: "Size", min: 64, def: 76, align: "right", sort: "size" },
  { id: "fit", label: "Fits", min: 72, def: 96, align: "left", sort: "fit" },
  { id: "tags", label: "Tags", min: 80, def: 128, align: "left" },
  { id: "downloads", label: "Downloads", min: 80, def: 92, align: "right", sort: "downloads" },
  { id: "updated", label: "Updated", min: 72, def: 82, align: "right", sort: "updated" },
];
export const DEFAULT_WIDTHS: Record<ColId, number> = Object.fromEntries(COLUMNS.map((c) => [c.id, c.def])) as Record<ColId, number>;
export const SPLIT_MIN = 460;
export const SPLIT_MAX = 940;
export const SPLIT_DEFAULT = 740;

export function clampSplit(w: number): number {
  return Math.max(SPLIT_MIN, Math.min(SPLIT_MAX, Math.round(w)));
}
export function clampCol(id: ColId, w: number): number {
  const c = COLUMNS.find((x) => x.id === id);
  if (!Number.isFinite(w)) return c?.def ?? 96;
  return Math.max(c?.min ?? 48, Math.min(1200, Math.round(w)));
}

const oneOf = <T extends string>(v: unknown, list: readonly { id: T }[], fallback: T): T => (list.some((o) => o.id === v) ? (v as T) : fallback);
const SORT_COLS: readonly { id: SortCol }[] = [{ id: "name" }, { id: "size" }, { id: "fit" }, { id: "downloads" }, { id: "updated" }];

/** What was saved on this device, checked field by field: anything missing or not understood falls back to the default. */
export function sanitizeView(saved: unknown): { filters: Filters; widths: Record<ColId, number>; split: number; sort: Sort | null } {
  const s = (saved && typeof saved === "object" ? saved : {}) as Record<string, unknown>;
  const f = (s.filters && typeof s.filters === "object" ? s.filters : {}) as Record<string, unknown>;
  const filters: Filters = {
    size: oneOf(f.size, SIZE_OPTIONS, "any"),
    fit: oneOf(f.fit, FIT_OPTIONS, "any"),
    source: oneOf(f.source, SOURCE_OPTIONS, "all"),
    maker: typeof f.maker === "string" && f.maker !== "" ? f.maker : "any",
    caps: Array.isArray(f.caps) ? [...new Set(f.caps.filter((c): c is Ability => CAPABILITIES.includes(c as Ability)))] : [],
    hideCopies: f.hideCopies === true,
  };
  const w = (s.widths && typeof s.widths === "object" ? s.widths : {}) as Record<string, unknown>;
  const widths = Object.fromEntries(COLUMNS.map((c) => [c.id, typeof w[c.id] === "number" ? clampCol(c.id, w[c.id] as number) : c.def])) as Record<ColId, number>;
  const split = typeof s.split === "number" && Number.isFinite(s.split) ? clampSplit(s.split) : SPLIT_DEFAULT;
  const so = (s.sort && typeof s.sort === "object" ? s.sort : null) as Record<string, unknown> | null;
  const sort: Sort | null = so && SORT_COLS.some((c) => c.id === so.col) && (so.dir === 1 || so.dir === -1) ? { col: so.col as SortCol, dir: so.dir } : null;
  return { filters, widths, split, sort };
}

interface View {
  filters: Filters;
  setFilters: (f: Filters) => void;
  widths: Record<ColId, number>;
  setWidth: (id: ColId, w: number) => void;
  resetWidths: () => void;
  split: number;
  setSplit: (w: number) => void;
  /** null: the default order (best for this PC first). */
  sort: Sort | null;
  setSort: (s: Sort | null) => void;
}

/** Filters, column widths and the list/detail split are kept per device. */
export const useModelsView = create<View>()(
  persist(
    (set) => ({
      filters: DEFAULT_FILTERS,
      setFilters: (filters) => set({ filters }),
      widths: DEFAULT_WIDTHS,
      setWidth: (id, w) => set((s) => ({ widths: { ...s.widths, [id]: clampCol(id, w) } })),
      resetWidths: () => set({ widths: DEFAULT_WIDTHS }),
      split: SPLIT_DEFAULT,
      setSplit: (w) => set({ split: clampSplit(w) }),
      sort: null,
      setSort: (sort) => set({ sort }),
    }),
    {
      name: "onyx.models.view",
      partialize: (s) => ({ filters: s.filters, widths: s.widths, split: s.split, sort: s.sort }),
      // Stored values are never trusted as they are (an older version, or a hand-edited file, can't break the screen).
      merge: (saved, cur) => ({ ...cur, ...sanitizeView(saved) }),
    },
  ),
);
