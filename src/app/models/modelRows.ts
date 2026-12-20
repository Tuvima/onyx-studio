// Pure helpers for the Models screen: turn the catalog, local files and downloads into rows, then filter and sort them.
import type { Ability, CatalogModel, DownloadItem, Fit, FitBadge, LocalModel, ModelSource, ModelUpdate, ServerStatus, Sources, Upload } from "../../lib/api";
import { idMatches, shortId } from "../../lib/catalogIds";
import { estimateFit, estimatePacks } from "./fit";
import type { Budget } from "./fit";

export type RowState = "loaded" | "downloaded" | "downloading" | "paused" | "failed" | "new";

export interface ModelRow {
  /** Catalog id, or the local model id for files that are not in the catalog. */
  id: string;
  name: string;
  maker: string;
  source: ModelSource;
  abilities: Ability[];
  bytes: number;
  /** Null only when nothing is known yet (no hardware report and no answer from the app). */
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
  /** 0.9.1: the part that doesn't fit on the card is read from the SSD ("Graphics card + SSD"). */
  fitSsd: boolean;
}

/** On this PC, or on its way (downloading or paused). */
export const onThisPc = (r: ModelRow) => r.local !== null || r.state === "downloading" || r.state === "paused";

/** 0.9.1: the three tabs of the list. */
export type ModelTab = "recommended" | "downloaded" | "others";

export const TAB_LABELS: Record<ModelTab, string> = {
  recommended: "Recommended",
  downloaded: "Downloaded",
  others: "Made by others",
};

/** Recommended: Onyx's picks and Basalt's own models. Downloaded: on this PC, any source. Made by others: community uploads. */
export function inTab(r: ModelRow, tab: ModelTab): boolean {
  if (tab === "downloaded") return onThisPc(r);
  if (tab === "others") return r.source === "community";
  return r.source === "onyx-pick" || r.source === "basalt-official";
}

/** The model a community copy was made from (its list id or original repository, lower case), or null. */
export function copyOf(r: ModelRow): string | null {
  return r.source === "community" && r.catalog?.family ? r.catalog.family.toLowerCase() : null;
}

/** The copies other people made of the model `id`. */
export function copiesOf(rows: ModelRow[], id: string): ModelRow[] {
  const key = id.toLowerCase();
  return rows.filter((r) => r.id.toLowerCase() !== key && copyOf(r) === key);
}

/** What kind of copy an upload is, from words in its name ("Uncensored copy"), else just "Copy". */
function copyKind(r: ModelRow): string {
  const t = `${r.name} ${r.catalog?.repo ?? r.id}`.toLowerCase();
  if (/abliterat|uncensor|heretic/.test(t)) return "Uncensored copy";
  if (/distill/.test(t)) return "Distilled copy";
  if (/fine-?tun/.test(t)) return "Fine-tuned copy";
  return "Copy";
}

/** The model's short name for a copy line: "Qwen4" from "Qwen4 (35B)", or the repository's name. */
function baseName(catalog: CatalogModel[], family: string): string {
  const m = catalog.find((c) => c.id.toLowerCase() === family);
  const name = m ? m.name : (family.split("/").pop() ?? family);
  return name.replace(/\s*\([^)]*\)\s*$/, "") || name;
}

/** One line saying whose copy a community upload is: "Uncensored copy of Qwen4 by johnlockejrr". */
export function copyLine(r: ModelRow, catalog: CatalogModel[]): string {
  const by = r.maker ? ` by ${r.maker}` : "";
  const family = copyOf(r);
  if (!family) return `Uploaded${by || " by someone else"}`;
  return `${copyKind(r)} of ${baseName(catalog, family)}${by}`;
}

/** Whether the "Only models this PC can run" box keeps the row: its verdict must be known and not too big. */
/** Kept by "Only models this PC can run": models that run here, and every model already on this PC (judged too big or
 * not, it can still be started or deleted). */
export function keptByFitFilter(r: ModelRow): boolean {
  return runsHere(r) || onThisPc(r);
}

export function runsHere(r: ModelRow): boolean {
  if (r.state === "loaded") return true;
  return r.fit !== null && r.fit !== "wont-run";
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
  /** 0.9.1: this PC's hardware budget, for an immediate size estimate before the app's own answer arrives. */
  budget?: Budget | null;
}

/** One row per catalog model from a source that is switched on, plus downloaded files the catalog does not know. */
export function buildRows({ catalog, local, downloads: all, fits, sources, status, bestId = null, updates = [], budget = null }: BuildInput): ModelRow[] {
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
    // Every row has a verdict at once: the app's answer when it has arrived, else the size estimate for this PC.
    const est = fit ? null : budget ? (file ? estimateFit(file.size, budget, m.kind === "dense") : estimatePacks(m.packs, budget, m.kind === "dense")) : null;
    const state = rowState(download, file, isLoaded(status, m.id, file?.file));
    rows.push({
      id: m.id,
      name: m.name,
      maker: m.maker,
      source: m.source,
      abilities: m.abilities,
      bytes: file?.size ?? pack?.totalSize ?? 0,
      fit: fit?.badge ?? est?.badge ?? null,
      fitEstimate: fit ? fit.estimate : est !== null,
      fitWhy: fit?.why ?? "",
      fitSsd: fit ? fit.fromSsd === true || fit.split?.fromSsd === true : (est?.fromSsd ?? false),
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
    const est = budget ? estimateFit(l.size, budget) : null;
    rows.push({
      id: l.id,
      name: l.name || l.file.replace(/\.basalt$/i, ""),
      maker: "On this PC",
      source: "added-by-me",
      abilities: ["text"],
      bytes: l.size,
      fit: est?.badge ?? null,
      fitEstimate: est !== null,
      fitWhy: "",
      fitSsd: est?.fromSsd ?? false,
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
