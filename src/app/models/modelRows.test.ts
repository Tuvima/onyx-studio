import { describe, expect, it } from "vitest";
import { referenceCatalog, referenceFits } from "../../lib/api";
import type { DownloadItem, LocalModel, ServerStatus, Sources } from "../../lib/api";
import { buildRows, groupFamilies } from "./modelRows";
import type { ModelRow } from "./modelRows";
import { DEFAULT_FILTERS, DEFAULT_WIDTHS, SPLIT_DEFAULT, activePills, clampCol, clampSplit, nextSort, passesFilters, removePill, sanitizeView, sortBest, sortBy, useModelsView } from "./modelFilters";
import type { Filters } from "./modelFilters";

const allOn: Sources = { onyxPicks: true, basaltOfficial: true, community: true, addedByMe: true };
const qwenFile: LocalModel = { id: "q/qwen.basalt", file: "qwen.basalt", path: "E:\\M\\q\\qwen.basalt", size: 34_384_266_513, catalogId: "Qwen4-35B-A3B" };
const running: ServerStatus = { state: "running", percent: null, model: "qwen4", port: 8080, lastLines: [], message: null };

function rows(over: Partial<Parameters<typeof buildRows>[0]> = {}) {
  return buildRows({ catalog: referenceCatalog, local: [qwenFile], downloads: [], fits: referenceFits, sources: allOn, status: running, ...over });
}

describe("buildRows", () => {
  it("marks the running model Loaded and the others not downloaded", () => {
    const r = rows();
    expect(r.find((x) => x.id === "Qwen4-35B-A3B")?.state).toBe("loaded");
    expect(r.find((x) => x.id === "Gemma-4-12B")?.state).toBe("new");
  });

  it("shows a downloaded, stopped model as ready to Load", () => {
    const r = rows({ status: { ...running, state: "stopped", model: null } });
    expect(r.find((x) => x.id === "Qwen4-35B-A3B")?.state).toBe("downloaded");
  });

  it("turns a download into a percentage", () => {
    const dl = { id: "d", modelId: "Gemma-4-12B", state: "downloading", doneBytes: 43, totalSize: 100, error: null } as DownloadItem;
    const g = rows({ downloads: [dl] }).find((x) => x.id === "Gemma-4-12B");
    expect(g?.state).toBe("downloading");
    expect(g?.percent).toBe(43);
  });

  it("hides sources that are switched off, but keeps models already on this PC", () => {
    const r = rows({ sources: { ...allOn, onyxPicks: false } });
    expect(r.find((x) => x.id === "Gemma-4-12B")).toBeUndefined();
    expect(r.find((x) => x.id === "Qwen4-35B-A3B")).toBeDefined();
  });

  it("adds files the catalog does not know as 'Added by me'", () => {
    const odd: LocalModel = { id: "x/odd.basalt", file: "odd.basalt", path: "E:\\odd.basalt", size: 5, catalogId: null };
    const r = rows({ local: [qwenFile, odd] }).find((x) => x.id === "x/odd.basalt");
    expect(r?.source).toBe("added-by-me");
    expect(r?.name).toBe("odd");
  });
});

const pass = (f: Partial<Filters>, q = "") => rows().filter((x) => passesFilters(x, { ...DEFAULT_FILTERS, ...f }, q)).map((x) => x.id);
const withFits = rows({ fits: { ...referenceFits, "Gemma-4-12B": { ...referenceFits["Qwen4-35B-A3B"], badge: "fits-gpu" } } });

describe("filters, search and sort", () => {
  it("searches name, maker and repository", () => {
    expect(pass({}, "alibaba")).toContain("Qwen4-35B-A3B");
    expect(pass({}, "jesdga")).toContain("Qwen4-35B-A3B");
    expect(pass({}, "zzz")).toEqual([]);
  });

  it("size filter: at most 8/16/32 GB, and Fits this PC hides what won't run", () => {
    const all = rows();
    expect(pass({ size: "s16" }).every((id) => (all.find((r) => r.id === id)?.bytes ?? 0) <= 16e9)).toBe(true);
    expect(pass({ size: "s16" })).toContain("Gemma-4-12B");
    expect(pass({ size: "s16" })).not.toContain("Qwen4-35B-A3B");
    expect(pass({ size: "s8" })).not.toContain("Gemma-4-12B");
    expect(pass({ size: "fits" })).not.toContain("ERNIE-5.5-Flash");
  });

  it("fit filter: full speed only, or anything that runs", () => {
    const f = (fit: Filters["fit"]) => withFits.filter((x) => passesFilters(x, { ...DEFAULT_FILTERS, fit }, "")).map((x) => x.id);
    expect(f("gpu")).toEqual(["Gemma-4-12B"]);
    expect(f("run")).not.toContain("ERNIE-5.5-Flash");
  });

  it("capability filter needs every ticked ability", () => {
    expect(pass({ caps: ["video"] })).toContain("Qwen4-35B-A3B");
    expect(pass({ caps: ["video"] })).not.toContain("Gemma-4-12B");
    expect(pass({ caps: ["video", "reasoning"] })).toEqual(["Qwen4-35B-A3B"]);
  });

  it("source filter: Onyx picks, community, on this PC; maker", () => {
    expect(pass({ source: "local" })).toEqual(["Qwen4-35B-A3B"]);
    expect(pass({ source: "community" })).toEqual([]);
    expect(pass({ source: "picks" })).toContain("ERNIE-5.5-Flash");
    expect(pass({ maker: "Google" })).toEqual(["Gemma-4-12B"]);
  });

  it("'Hide community copies' hides uploads that have copies, never one on this PC", () => {
    const base = referenceCatalog[1];
    const copy = { ...base, id: "a/Tiny-Basalt", source: "community" as const, repo: "a/Tiny-Basalt", uploads: [{ repo: "a/Tiny-Basalt", uploader: "a", downloads: 5, updated: null }, { repo: "b/Tiny-Basalt", uploader: "b", downloads: 1, updated: null }] };
    const r = buildRows({ catalog: [...referenceCatalog, copy], local: [], downloads: [], fits: {}, sources: allOn, status: undefined });
    const ids = (hide: boolean) => r.filter((x) => passesFilters(x, { ...DEFAULT_FILTERS, hideCopies: hide }, "")).map((x) => x.id);
    expect(ids(false)).toContain("a/Tiny-Basalt");
    expect(ids(true)).not.toContain("a/Tiny-Basalt");
  });

  it("pills describe what is on and each × removes only its own filter", () => {
    const f: Filters = { ...DEFAULT_FILTERS, size: "s16", caps: ["pictures", "video"], maker: "Google" };
    const pills = activePills(f, "gem");
    expect(pills.map((p) => p.label)).toEqual(["Search: gem", "Size: ≤ 16 GB", "Maker: Google", "Vision", "Video"]);
    expect(removePill(f, "cap:video").caps).toEqual(["pictures"]);
    expect(removePill(f, "size").size).toBe("any");
  });

  it("sorts by a header, with rows that have no value last, and flips on a second click", () => {
    const base = rows();
    const r = base.map((x, i) => ({ ...x, downloads: i === 0 ? null : i * 10, updated: i === 1 ? "2026-12-01T00:00:00Z" : null }));
    const s1 = nextSort(null, "downloads");
    expect(s1).toEqual({ col: "downloads", dir: -1 });
    expect(sortBy(r, s1).at(-1)?.downloads).toBeNull();
    expect(sortBy(r, nextSort(s1, "downloads"))[0].downloads).toBe(10);
    expect(sortBy(r, { col: "name", dir: 1 })[0].name <= sortBy(r, { col: "name", dir: 1 })[1].name).toBe(true);
    expect(sortBy(r, { col: "updated", dir: -1 })[0].id).toBe(r[1].id);
    expect(sortBy(rows(), { col: "size", dir: 1 })[0].bytes).toBeLessThanOrEqual(sortBy(rows(), { col: "size", dir: 1 })[1].bytes);
  });

  it("the default order puts the loaded model first and 'won't run' last", () => {
    const ids = sortBest(rows()).map((x) => x.id);
    expect(ids[0]).toBe("Qwen4-35B-A3B");
    expect(ids[ids.length - 1]).toBe("ERNIE-5.5-Flash");
    const best = sortBest(rows({ bestId: "Gemma-4-12B" })).map((x) => x.id);
    expect(best.indexOf("Gemma-4-12B")).toBe(1);
  });

  it("saves filters, column widths and the split per device, with limits", () => {
    const v = useModelsView.getState();
    v.setWidth("name", 10);
    v.setWidth("size", 200);
    v.setSplit(5000);
    v.setFilters({ ...DEFAULT_FILTERS, size: "s8" });
    const saved = JSON.parse(localStorage.getItem("onyx.models.view") ?? "{}").state;
    expect(saved.widths.name).toBe(clampCol("name", 0));
    expect(saved.widths.size).toBe(200);
    expect(saved.split).toBe(clampSplit(5000));
    expect(saved.filters.size).toBe("s8");
    v.setSort({ col: "downloads", dir: -1 });
    expect(JSON.parse(localStorage.getItem("onyx.models.view") ?? "{}").state.sort).toEqual({ col: "downloads", dir: -1 });
    useModelsView.getState().resetWidths();
    expect(useModelsView.getState().widths.size).toBe(DEFAULT_WIDTHS.size);
    useModelsView.getState().setSort(null);
  });

  it("a saved view that is broken or from another version falls back field by field", () => {
    const bad = sanitizeView({
      filters: { size: "huge", fit: 3, source: "community", maker: 7, caps: "vision", hideCopies: "yes" },
      widths: { name: "wide", size: -5, fit: Infinity, tags: 99999 },
      split: "740",
      sort: { col: "colour", dir: 2 },
    });
    expect(bad.filters).toEqual({ ...DEFAULT_FILTERS, source: "community" });
    expect(bad.widths.name).toBe(DEFAULT_WIDTHS.name);
    expect(bad.widths.size).toBe(clampCol("size", 0));
    expect(bad.widths.fit).toBe(DEFAULT_WIDTHS.fit);
    expect(bad.widths.tags).toBe(1200);
    expect(bad.widths.updated).toBe(DEFAULT_WIDTHS.updated);
    expect(bad.split).toBe(SPLIT_DEFAULT);
    expect(bad.sort).toBeNull();
    expect(sanitizeView(null).filters).toEqual(DEFAULT_FILTERS);
    expect(sanitizeView({ filters: { caps: ["pictures", "nope", "pictures"] } }).filters.caps).toEqual(["pictures"]);
    // the screen still filters with what came back
    expect(() => passesFilters(rows({})[0], bad.filters, "")).not.toThrow();
  });
});

// INVESTIGATION (fails today): community uploads of one repo name by different uploaders share one catalog id,
// so one download marks every copy "downloading" and the list reuses the same React key.
describe("investigate: duplicate ids", () => {
  it("gives each uploader's copy its own id and its own download state", () => {
    const base = referenceCatalog.find((m) => m.id === "Gemma-4-12B")!;
    const mk = (owner: string) => ({ ...base, id: `${owner}/DeepSeek-V4.1-Flash-1017-Basalt`, name: "DeepSeek V4.1 Flash", source: "community" as const, repo: `${owner}/DeepSeek-V4.1-Flash-1017-Basalt`, maker: owner });
    const catalog = ["jesdga", "J", "mirror1"].map(mk);
    const dl = { id: "d", modelId: "jesdga/DeepSeek-V4.1-Flash-1017-Basalt", state: "downloading", doneBytes: 1, totalSize: 100, error: null } as DownloadItem;
    const r = buildRows({ catalog, local: [], downloads: [dl], fits: {}, sources: allOn, status: undefined });
    expect(new Set(r.map((x) => x.id)).size).toBe(r.length);
    expect(r.filter((x) => x.state === "downloading")).toHaveLength(1);
    // an old saved download (just the repository name) matches none of three repos that share the name, but one of one
    const old = { ...dl, modelId: "DeepSeek-V4.1-Flash-1017-Basalt" } as DownloadItem;
    const none = buildRows({ catalog, local: [], downloads: [old], fits: {}, sources: allOn, status: undefined });
    expect(none.filter((x) => x.state === "downloading")).toHaveLength(0);
    const single = buildRows({ catalog: [catalog[0]], local: [], downloads: [old], fits: {}, sources: allOn, status: undefined });
    expect(single[0].state).toBe("downloading");
  });
});

describe("0.8.3: one row per model, community versions folded under it", () => {
  const base = rows({ local: [], status: undefined });
  const official = base.find((x) => x.id === "Qwen4-35B-A3B") as ModelRow;
  const version = (id: string, family: string | null, extra: Partial<ModelRow> = {}): ModelRow => ({
    ...official,
    id,
    name: id,
    source: "community",
    local: null,
    state: "new",
    catalog: { ...(official.catalog as NonNullable<ModelRow["catalog"]>), id, family },
    ...extra,
  });

  it("folds versions under their model, keeps the list order and leaves other models alone", () => {
    const other = base.find((x) => x.id === "Gemma-4-12B") as ModelRow;
    const a = version("a/Abl", "Qwen4-35B-A3B");
    const b = version("b/Heretic", "qwen4-35b-a3b");
    const out = groupFamilies([a, other, official, b]);
    expect(out.map((r) => r.id)).toEqual(["Qwen4-35B-A3B", "Gemma-4-12B"]);
    expect(out[0].versions?.map((r) => r.id)).toEqual(["a/Abl", "b/Heretic"]);
  });

  it("versions of a model that isn't shown fold under the first of them; a downloaded version stays its own row", () => {
    const a = version("a/X", "someone/mystery-7b");
    const b = version("b/Y", "someone/mystery-7b");
    const mine = version("c/Z", "someone/mystery-7b", { state: "downloaded", local: { id: "z", file: "z.basalt", path: "z", size: 1, catalogId: "c/Z" } });
    const lone = version("d/Lone", null);
    const out = groupFamilies([a, mine, b, lone]);
    expect(out.map((r) => r.id)).toEqual(["a/X", "c/Z", "d/Lone"]);
    expect(out[0].versions?.map((r) => r.id)).toEqual(["b/Y"]);
  });
});
