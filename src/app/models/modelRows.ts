// Pure helpers for the Models screen: turn the catalog, local files and downloads into rows, then filter and sort them.
import type { Ability, CatalogModel, DownloadItem, Fit, FitBadge, LocalModel, ModelSource, ModelUpdate, ServerStatus, Sources } from "../../lib/api";

export type RowState = "loaded" | "downloaded" | "downloading" | "paused" | "failed" | "new";

export interface ModelRow {
  /** Catalog id, or the local model id for files that are not in the catalog. */
  id: string;
  name: string;
  maker: string;
  source: ModelSource;
  abilities: Ability[];
  bytes: number;
  /** Null while the fit is still being worked out. */
  fit: FitBadge | null;
  fitEstimate: boolean;
  fitWhy: string;
  state: RowState;
  /** 0 to 100 while a download is going. */
  percent: number | null;
  /** The pack to download (first pack). Null for files that are not in the catalog. */
  packFile: string | null;
  catalog: CatalogModel | null;
  local: LocalModel | null;
  download: DownloadItem | null;
  /** Download error message, for failed rows. */
  error: string | null;
  /** The engine's pick for this PC (no goals): shown as "Best fit for this PC". */
  best: boolean;
  /** P37: a newer version of this downloaded model is out on Hugging Face. */
  update?: ModelUpdate | null;
}

/** The id the download manager gives to a model update (it is kept apart from the copy already on this PC). */
export function updateDownloadId(u: ModelUpdate): string {
  return `update:${u.repo}/${u.newPack.parts[0]?.name ?? u.firstFile}`;
}

export const SOURCE_LABELS: Record<ModelSource, string> = {
  "onyx-pick": "Onyx pick",
  "basalt-official": "Basalt official",
  community: "Community",
  "added-by-me": "Added by me",
};

/** Hugging Face's own words for what a model can do (P28). */
export const ABILITY_LABELS: Record<Ability, string> = {
  text: "Text",
  pictures: "Vision",
  video: "Video",
  reasoning: "Reasoning",
  tools: "Tools",
  "long-documents": "Long context",
};

/** One plain sentence per chip, shown as its tooltip. */
export const ABILITY_HELP: Record<Ability, string> = {
  text: "Reads and writes text",
  pictures: "Understands pictures you attach",
  video: "Can watch short video clips you attach",
  reasoning: "Thinks step by step before it answers, which helps with harder questions",
  tools: "Can use tools, such as a calculator or search, when an app gives them to it",
  "long-documents": "Can read very long documents and keep very long chats in mind",
};

/** The chips worth showing (every ability but plain text), in Hugging Face order, without repeats. */
export function chipAbilities(...lists: (Ability[] | undefined)[]): Ability[] {
  const all = new Set(lists.flatMap((l) => l ?? []));
  return (Object.keys(ABILITY_LABELS) as Ability[]).filter((a) => a !== "text" && all.has(a));
}

export const FIT_LABELS: Record<FitBadge, string> = {
  "fits-gpu": "Fits on GPU",
  "ram-help": "Runs with RAM help",
  "wont-run": "Won't run",
};

const SOURCE_TO_SWITCH: Record<ModelSource, keyof Sources> = {
  "onyx-pick": "onyxPicks",
  "basalt-official": "basaltOfficial",
  community: "community",
  "added-by-me": "addedByMe",
};

/** True when the Basalt server is running this model (the server reports a short alias such as "qwen4"). */
export function isLoaded(status: ServerStatus | undefined, id: string, localFile?: string | null): boolean {
  if (!status || !status.model || (status.state !== "running" && status.state !== "asleep" && status.state !== "external")) return false;
  const alias = status.model.toLowerCase();
  return id.toLowerCase().startsWith(alias) || (localFile ?? "").toLowerCase().startsWith(alias);
}

function rowState(download: DownloadItem | null, local: LocalModel | null, loaded: boolean): RowState {
  if (download && (download.state === "queued" || download.state === "downloading" || download.state === "verifying")) return "downloading";
  if (download?.state === "paused") return "paused";
  if (download?.state === "failed") return "failed";
  if (local) return loaded ? "loaded" : "downloaded";
  return "new";
}

export interface BuildInput {
  catalog: CatalogModel[];
  local: LocalModel[];
  downloads: DownloadItem[];
  fits: Record<string, Fit | undefined>;
  sources: Sources;
  status: ServerStatus | undefined;
  /** Catalog id of the model recommended for this PC. */
  bestId?: string | null;
  /** P37: models with a newer version on Hugging Face. */
  updates?: ModelUpdate[];
}

/** One row per catalog model from a source that is switched on, plus downloaded files the catalog does not know. */
export function buildRows({ catalog, local, downloads: all, fits, sources, status, bestId = null, updates = [] }: BuildInput): ModelRow[] {
  // A newer version downloading beside the old one is not the model itself being downloaded: the row keeps its
  // "on this PC" state and the update has its own progress.
  const downloads = all.filter((d) => !d.id.startsWith("update:"));
  const active = (d: DownloadItem) => d.state !== "done" && d.state !== "cancelled";
  const rows: ModelRow[] = [];
  const usedLocal = new Set<string>();
  for (const m of catalog) {
    const file = local.find((l) => l.catalogId === m.id) ?? null;
    if (file) usedLocal.add(file.id);
    // Models already on this PC stay visible even if their source is switched off.
    if (!sources[SOURCE_TO_SWITCH[m.source]] && !file) continue;
    const download = downloads.find((d) => d.modelId === m.id && active(d)) ?? downloads.find((d) => d.modelId === m.id && d.state === "failed") ?? null;
    const pack = m.packs[0];
    const fit = fits[m.id];
    const state = rowState(download, file, isLoaded(status, m.id, file?.file));
    rows.push({
      id: m.id,
      name: m.name,
      maker: m.maker,
      source: m.source,
      abilities: m.abilities,
      bytes: file?.size ?? pack?.totalSize ?? 0,
      fit: fit?.badge ?? null,
      fitEstimate: fit?.estimate ?? false,
      fitWhy: fit?.why ?? "",
      state,
      percent: download && download.totalSize > 0 ? Math.min(100, Math.floor((download.doneBytes / download.totalSize) * 100)) : null,
      packFile: pack?.file ?? null,
      catalog: m,
      local: file,
      download,
      error: download?.error ?? null,
      best: m.id === bestId,
      update: file ? (updates.find((u) => u.modelId === m.id) ?? null) : null,
    });
  }
  for (const l of local) {
    if (usedLocal.has(l.id)) continue;
    rows.push({
      id: l.id,
      name: l.name || l.file.replace(/\.basalt$/i, ""),
      maker: "On this PC",
      source: "added-by-me",
      abilities: ["text"],
      bytes: l.size,
      fit: null,
      fitEstimate: false,
      fitWhy: "",
      state: isLoaded(status, l.id, l.file) ? "loaded" : "downloaded",
      percent: null,
      packFile: null,
      catalog: null,
      local: l,
      download: null,
      error: null,
      best: false,
    });
  }
  return rows;
}

// ---- filters ----

export type FilterGroupId = "show" | "source" | "can" | "fit";

export interface FilterOption {
  id: string;
  label: string;
  matches: (r: ModelRow) => boolean;
}

export interface FilterGroup {
  id: FilterGroupId;
  title: string;
  options: FilterOption[];
}

export const FILTER_GROUPS: FilterGroup[] = [
  {
    id: "show",
    title: "Show",
    options: [
      { id: "on-pc", label: "On this PC", matches: (r) => r.local !== null },
      { id: "not-downloaded", label: "Not downloaded", matches: (r) => r.local === null },
    ],
  },
  {
    id: "source",
    title: "Source",
    options: (Object.keys(SOURCE_LABELS) as ModelSource[]).map((s) => ({ id: s, label: SOURCE_LABELS[s], matches: (r: ModelRow) => r.source === s })),
  },
  {
    id: "can",
    title: "Can do",
    options: (Object.keys(ABILITY_LABELS) as Ability[]).map((a) => ({ id: a, label: ABILITY_LABELS[a], matches: (r: ModelRow) => r.abilities.includes(a) })),
  },
  {
    id: "fit",
    title: "Fit",
    options: [
      { id: "fits-gpu", label: "Fits on GPU", matches: (r) => r.fit === "fits-gpu" },
      { id: "ram-help", label: "Runs with RAM help", matches: (r) => r.fit === "ram-help" },
      // Rows whose fit is not known yet stay visible so nothing flickers away while fits load.
      { id: "wont-run", label: "Won't run", matches: (r) => r.fit === "wont-run" || r.fit === null },
    ],
  },
];

/** Options switched off, by id (everything is on at first, as in the mockup). */
export type FilterOff = Record<string, boolean>;

/** A row shows when, in every group, at least one ticked option applies to it. */
export function passesFilters(row: ModelRow, off: FilterOff): boolean {
  return FILTER_GROUPS.every((g) => g.options.filter((o) => !off[`${g.id}:${o.id}`]).some((o) => o.matches(row)));
}

/** How many rows each option would show (counted over all rows, as in the mockup). */
export function countFor(rows: ModelRow[], option: FilterOption): number {
  return rows.filter(option.matches).length;
}

export function matchesSearch(row: ModelRow, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return [row.name, row.maker, row.catalog?.repo ?? "", row.id].some((t) => t.toLowerCase().includes(q));
}

// ---- sorting ----

export type SortKey = "best" | "name" | "size";

export const SORT_LABELS: Record<SortKey, string> = {
  best: "Best for this PC",
  name: "Name",
  size: "Size, smallest first",
};

const FIT_RANK: Record<string, number> = { "fits-gpu": 0, "ram-help": 1, null: 2, "wont-run": 3 };
const SOURCE_RANK: Record<ModelSource, number> = { "onyx-pick": 0, "basalt-official": 1, "added-by-me": 2, community: 3 };

export function sortRows(rows: ModelRow[], key: SortKey): ModelRow[] {
  // Downloaded models always come first.
  const first = (a: ModelRow, b: ModelRow) => Number(b.local !== null) - Number(a.local !== null);
  const out = [...rows];
  if (key === "name") return out.sort((a, b) => first(a, b) || a.name.localeCompare(b.name));
  if (key === "size") return out.sort((a, b) => first(a, b) || a.bytes - b.bytes);
  return out.sort(
    (a, b) =>
      first(a, b) ||
      Number(b.state === "loaded") - Number(a.state === "loaded") ||
      Number(b.best) - Number(a.best) ||
      (FIT_RANK[String(a.fit)] ?? 2) - (FIT_RANK[String(b.fit)] ?? 2) ||
      SOURCE_RANK[a.source] - SOURCE_RANK[b.source] ||
      a.name.localeCompare(b.name),
  );
}

// ---- quick filters (the chips above the list) ----

/** Feature chips (a model must have every ticked one) and "Fits my PC". */
export interface QuickFilter {
  features: Ability[];
  fitsOnly: boolean;
}

export function passesQuick(row: ModelRow, q: QuickFilter): boolean {
  if (!q.features.every((a) => row.abilities.includes(a))) return false;
  // Unknown fits stay visible while they load, like the sidebar's fit group.
  return !q.fitsOnly || row.fit === "fits-gpu" || row.fit === "ram-help" || row.fit === null;
}
