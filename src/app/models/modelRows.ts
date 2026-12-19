// Pure helpers for the Models screen: turn the catalog, local files and downloads into rows, then filter and sort them.
import type { Ability, CatalogModel, DownloadItem, Fit, FitBadge, LocalModel, ModelSource, ModelUpdate, ServerStatus, Sources, Upload } from "../../lib/api";
import { idMatches, shortId } from "../../lib/catalogIds";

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
  /** 0.8: Hugging Face downloads and last change of the repository (null when not known). */
  downloads: number | null;
  updated: string | null;
  /** 0.8: uploads holding exactly the same files, the shown one first (empty when there is only one). */
  uploads: Upload[];
  /** 0.8.3: other versions of this model (community changes and repackagings), folded under it in the list. */
  versions?: ModelRow[];
}

const onThisPc = (r: ModelRow) => r.local !== null || r.state === "downloading" || r.state === "paused";

/** The family a row belongs to: a community version's model, else the row itself. */
function familyKey(r: ModelRow): string {
  return r.source === "community" && r.catalog?.family ? r.catalog.family.toLowerCase() : r.id.toLowerCase();
}

/**
 * 0.8.3: one row per model. Community versions of a model fold under it (or, when the model itself isn't shown,
 * under the first version in the list's order). Rows on this PC, or downloading, always stay rows of their own.
 */
export function groupFamilies(rows: ModelRow[]): ModelRow[] {
  const heads = new Map<string, ModelRow>();
  const keyOf = new Map<ModelRow, string>();
  for (const r of rows) {
    const k = familyKey(r);
    keyOf.set(r, k);
    if (r.id.toLowerCase() === k && !heads.has(k)) heads.set(k, r);
  }
  const out: ModelRow[] = [];
  const versions = new Map<ModelRow, ModelRow[]>();
  for (const r of rows) {
    const k = keyOf.get(r) ?? r.id;
    if (onThisPc(r)) {
      out.push(r);
      continue;
    }
    let head = heads.get(k);
    if (!head) {
      heads.set(k, r);
      head = r;
    }
    if (head === r) {
      out.push(r);
      continue;
    }
    if (!out.includes(head) && onThisPc(head) === false && rows.indexOf(head) > rows.indexOf(r)) {
      // The head comes later in the list's order: it is placed where its first version would have been.
      out.push(head);
    }
    const v = versions.get(head) ?? [];
    v.push(r);
    versions.set(head, v);
  }
  const seen = new Set<ModelRow>();
  return out
    .filter((r) => (seen.has(r) ? false : (seen.add(r), true)))
    .map((r) => (versions.has(r) ? { ...r, versions: versions.get(r) } : r));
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
  return shortId(id).toLowerCase().startsWith(alias) || (localFile ?? "").toLowerCase().startsWith(alias);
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
    const file = local.find((l) => idMatches(catalog, l.catalogId, m.id)) ?? null;
    if (file) usedLocal.add(file.id);
    // Models already on this PC stay visible even if their source is switched off.
    if (!sources[SOURCE_TO_SWITCH[m.source]] && !file) continue;
    const download = downloads.find((d) => idMatches(catalog, d.modelId, m.id) && active(d)) ?? downloads.find((d) => idMatches(catalog, d.modelId, m.id) && d.state === "failed") ?? null;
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
      update: file ? (updates.find((u) => idMatches(catalog, u.modelId, m.id)) ?? null) : null,
      downloads: m.downloads ?? null,
      updated: m.updated ?? null,
      uploads: m.uploads ?? [],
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
      downloads: null,
      updated: null,
      uploads: [],
    });
  }
  return rows;
}
