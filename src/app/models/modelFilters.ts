// Filtering, sorting and the saved view (tab, filters, sort order and list width) of the Models screen.
import { create } from "zustand";
import { persist } from "zustand/middleware";
import type { Ability } from "../../lib/api";
import { ABILITY_LABELS } from "./modelRows";
import type { ModelRow, ModelTab } from "./modelRows";

export type SizeFilter = "any" | "s8" | "s16" | "s32";
export type FitFilter = "any" | "gpu";

/** The Filters panel. 0.9.1: where a model comes from is the tab; whether it runs here is the checkbox under the tabs. */
export interface Filters {
  size: SizeFilter;
  fit: FitFilter;
  maker: string;
  caps: Ability[];
}

export const DEFAULT_FILTERS: Filters = { size: "any", fit: "any", maker: "any", caps: [] };

export const SIZE_OPTIONS: { id: SizeFilter; label: string }[] = [
  { id: "any", label: "Any" },
  { id: "s8", label: "≤ 8 GB" },
  { id: "s16", label: "≤ 16 GB" },
  { id: "s32", label: "≤ 32 GB" },
];
export const FIT_OPTIONS: { id: FitFilter; label: string }[] = [
  { id: "any", label: "Any" },
  { id: "gpu", label: "Fits the graphics card" },
];
export const CAPABILITIES: Ability[] = ["pictures", "video", "reasoning", "tools", "long-documents"];

const GB = 1_000_000_000;
const SIZE_MAX: Record<SizeFilter, number> = { any: Infinity, s8: 8 * GB, s16: 16 * GB, s32: 32 * GB };

export function passesFilters(r: ModelRow, f: Filters, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (q && ![r.name, r.maker, r.catalog?.repo ?? "", r.id].some((t) => t.toLowerCase().includes(q))) return false;
  if (r.bytes > SIZE_MAX[f.size]) return false;
  if (f.fit === "gpu" && r.fit !== "fits-gpu") return false;
  if (f.maker !== "any" && r.maker !== f.maker) return false;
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
  if (f.size !== "any") out.push({ id: "size", label: phone ? (SIZE_OPTIONS.find((o) => o.id === f.size)?.label ?? "") : `Size: ${SIZE_OPTIONS.find((o) => o.id === f.size)?.label}` });
  if (f.fit !== "any") out.push({ id: "fit", label: FIT_OPTIONS.find((o) => o.id === f.fit)?.label ?? "" });
  if (f.maker !== "any") out.push({ id: "maker", label: `Maker: ${f.maker}` });
  for (const c of f.caps) out.push({ id: `cap:${c}`, label: ABILITY_LABELS[c] });
  return out;
}

export function removePill(f: Filters, id: string): Filters {
  if (id === "size") return { ...f, size: "any" };
  if (id === "fit") return { ...f, fit: "any" };
  if (id === "maker") return { ...f, maker: "any" };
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

// ---- the sort menu ----

export type SortChoice = "best" | SortCol;
export const SORT_OPTIONS: { id: SortChoice; label: string }[] = [
  { id: "best", label: "Best for this PC" },
  { id: "downloads", label: "Most downloaded" },
  { id: "updated", label: "Recently updated" },
  { id: "size", label: "Size" },
  { id: "name", label: "Name" },
];

/** The menu choice a sort stands for (null is the default order). */
export const sortChoice = (s: Sort | null): SortChoice => s?.col ?? "best";
/** The sort a menu choice stands for: words and sizes go up, popularity and dates go newest/most first. */
export const sortFromChoice = (c: SortChoice): Sort | null => (c === "best" ? null : { col: c, dir: firstDir(c) });

// ---- the saved view ----

const oneOf = <T extends string>(v: unknown, list: readonly { id: T }[], fallback: T): T => (list.some((o) => o.id === v) ? (v as T) : fallback);
const SORT_COLS: readonly { id: SortCol }[] = [{ id: "name" }, { id: "size" }, { id: "fit" }, { id: "downloads" }, { id: "updated" }];
const TABS: readonly { id: ModelTab }[] = [{ id: "recommended" }, { id: "downloaded" }, { id: "others" }];

/** The list's width beside the model page (px): dragged between these, remembered per device. */
export const SPLIT_MIN = 320;
export const SPLIT_MAX = 640;
export const SPLIT_DEFAULT = 420;

export function clampSplit(w: number): number {
  return Math.max(SPLIT_MIN, Math.min(SPLIT_MAX, Math.round(w)));
}

export interface SavedView {
  filters: Filters;
  sort: Sort | null;
  tab: ModelTab;
  fitOnly: boolean;
  split: number;
}

/** What was saved on this device, checked field by field: anything missing or not understood falls back to the default. */
export function sanitizeView(saved: unknown): SavedView {
  const s = (saved && typeof saved === "object" ? saved : {}) as Record<string, unknown>;
  const f = (s.filters && typeof s.filters === "object" ? s.filters : {}) as Record<string, unknown>;
  const filters: Filters = {
    size: oneOf(f.size, SIZE_OPTIONS, "any"),
    fit: oneOf(f.fit, FIT_OPTIONS, "any"),
    maker: typeof f.maker === "string" && f.maker !== "" ? f.maker : "any",
    caps: Array.isArray(f.caps) ? [...new Set(f.caps.filter((c): c is Ability => CAPABILITIES.includes(c as Ability)))] : [],
  };
  const so = (s.sort && typeof s.sort === "object" ? s.sort : null) as Record<string, unknown> | null;
  const sort: Sort | null = so && SORT_COLS.some((c) => c.id === so.col) && (so.dir === 1 || so.dir === -1) ? { col: so.col as SortCol, dir: so.dir } : null;
  return {
    filters,
    sort,
    tab: oneOf(s.tab, TABS, "recommended"),
    fitOnly: s.fitOnly !== false,
    split: typeof s.split === "number" && Number.isFinite(s.split) ? clampSplit(s.split) : SPLIT_DEFAULT,
  };
}

interface View extends SavedView {
  setFilters: (f: Filters) => void;
  /** null: the default order (best for this PC first). */
  setSort: (s: Sort | null) => void;
  setTab: (t: ModelTab) => void;
  setFitOnly: (on: boolean) => void;
  setSplit: (w: number) => void;
}

/** The tab, filters, sort order and list width are kept per device. */
export const useModelsView = create<View>()(
  persist(
    (set) => ({
      filters: DEFAULT_FILTERS,
      setFilters: (filters) => set({ filters }),
      sort: null,
      setSort: (sort) => set({ sort }),
      tab: "recommended",
      setTab: (tab) => set({ tab }),
      fitOnly: true,
      setFitOnly: (fitOnly) => set({ fitOnly }),
      split: SPLIT_DEFAULT,
      setSplit: (w) => set({ split: clampSplit(w) }),
    }),
    {
      name: "onyx.models.view",
      partialize: (s) => ({ filters: s.filters, sort: s.sort, tab: s.tab, fitOnly: s.fitOnly, split: s.split }),
      // Stored values are never trusted as they are (an older version, or a hand-edited file, can't break the screen).
      merge: (saved, cur) => ({ ...cur, ...sanitizeView(saved) }),
    },
  ),
);
