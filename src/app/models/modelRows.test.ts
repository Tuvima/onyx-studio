import { describe, expect, it } from "vitest";
import { referenceCatalog, referenceFits, referenceHardwareReport } from "../../lib/api";
import { VERDICT_WORDS, budgetOf, estimateFit, hardwareLine, verdictOf } from "./fit";
import type { Verdict } from "./fit";
import type { DownloadItem, LocalModel, ServerStatus, Sources } from "../../lib/api";
import { buildRows, copiesOf, copyLine, inTab, runsHere, keptByFitFilter } from "./modelRows";
import type { ModelRow } from "./modelRows";
import { DEFAULT_FILTERS, SORT_OPTIONS, activePills, nextSort, passesFilters, removePill, sanitizeView, sortBest, sortBy, sortChoice, sortFromChoice, useModelsView } from "./modelFilters";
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

  it("size filter: at most 8/16/32 GB", () => {
    const all = rows();
    expect(pass({ size: "s16" }).every((id) => (all.find((r) => r.id === id)?.bytes ?? 0) <= 16e9)).toBe(true);
    expect(pass({ size: "s16" })).toContain("Gemma-4-12B");
    expect(pass({ size: "s16" })).not.toContain("Qwen4-35B-A3B");
    expect(pass({ size: "s8" })).not.toContain("Gemma-4-12B");
  });

  it("fit filter: only models that fit the graphics card", () => {
    const f = (fit: Filters["fit"]) => withFits.filter((x) => passesFilters(x, { ...DEFAULT_FILTERS, fit }, "")).map((x) => x.id);
    expect(f("gpu")).toEqual(["Gemma-4-12B"]);
  });

  it("capability filter needs every ticked ability", () => {
    expect(pass({ caps: ["video"] })).toContain("Qwen4-35B-A3B");
    expect(pass({ caps: ["video"] })).not.toContain("Gemma-4-12B");
    expect(pass({ caps: ["video", "reasoning"] })).toEqual(["Qwen4-35B-A3B"]);
  });

  it("maker filter", () => {
    expect(pass({ maker: "Google" })).toEqual(["Gemma-4-12B"]);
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

  it("saves the filters, the sort order, the tab, the fit box and the list width per device", () => {
    const v = useModelsView.getState();
    v.setFilters({ ...DEFAULT_FILTERS, size: "s8" });
    const saved = JSON.parse(localStorage.getItem("onyx.models.view") ?? "{}").state;
    expect(saved.filters.size).toBe("s8");
    expect(saved.widths).toBeUndefined();
    v.setTab("others");
    v.setFitOnly(false);
    v.setSplit(9999);
    const after = JSON.parse(localStorage.getItem("onyx.models.view") ?? "{}").state;
    expect([after.tab, after.fitOnly, after.split]).toEqual(["others", false, 640]);
    v.setTab("recommended");
    v.setFitOnly(true);
    v.setSplit(420);
    v.setSort({ col: "downloads", dir: -1 });
    expect(JSON.parse(localStorage.getItem("onyx.models.view") ?? "{}").state.sort).toEqual({ col: "downloads", dir: -1 });
    useModelsView.getState().setSort(null);
  });

  it("the sort menu maps to sorts: best is the default order, popularity and dates go newest first", () => {
    expect(SORT_OPTIONS.map((o) => o.label)).toEqual(["Best for this PC", "Most downloaded", "Recently updated", "Size", "Name"]);
    expect(sortFromChoice("best")).toBeNull();
    expect(sortFromChoice("downloads")).toEqual({ col: "downloads", dir: -1 });
    expect(sortFromChoice("name")).toEqual({ col: "name", dir: 1 });
    expect(sortChoice(null)).toBe("best");
    expect(sortChoice({ col: "size", dir: 1 })).toBe("size");
  });

  it("a saved view that is broken or from another version falls back field by field", () => {
    const bad = sanitizeView({
      filters: { size: "huge", fit: 3, source: "community", maker: 7, caps: "vision", hideCopies: "yes" },
      widths: { name: "wide" },
      split: "740",
      sort: { col: "colour", dir: 2 },
    });
    expect(bad.filters).toEqual(DEFAULT_FILTERS);
    expect(bad.sort).toBeNull();
    expect([bad.tab, bad.fitOnly, bad.split]).toEqual(["recommended", true, 420]);
    expect(sanitizeView({ tab: "others", fitOnly: false, split: 100 })).toMatchObject({ tab: "others", fitOnly: false, split: 320 });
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

describe("0.9.1: tabs and copies made by other people", () => {
  const base = rows({ local: [], status: undefined });
  const official = base.find((x) => x.id === "Qwen4-35B-A3B") as ModelRow;
  const copy = (id: string, family: string | null, extra: Partial<ModelRow> = {}): ModelRow => ({
    ...official,
    id,
    name: id.split("/")[1],
    maker: id.split("/")[0],
    source: "community",
    local: null,
    state: "new",
    catalog: { ...(official.catalog as NonNullable<ModelRow["catalog"]>), id, repo: id, family },
    ...extra,
  });

  it("Recommended holds Onyx's picks, Downloaded what is on this PC, Made by others the community uploads, one row each", () => {
    const a = copy("johnlockejrr/Qwen4-35B-A3B-abliterated-Basalt", "Qwen4-35B-A3B");
    const b = copy("other/Qwen4-35B-A3B-NVFP4", "qwen4-35b-a3b", { state: "downloaded", local: { id: "z", file: "z.basalt", path: "z", size: 1, catalogId: "other/Qwen4-35B-A3B-NVFP4" } });
    const all = [...rows(), a, b];
    const ids = (t: Parameters<typeof inTab>[1]) => all.filter((r) => inTab(r, t)).map((r) => r.id);
    expect(ids("recommended")).toContain("Qwen4-35B-A3B");
    expect(ids("recommended")).not.toContain(a.id);
    expect(ids("downloaded")).toEqual(["Qwen4-35B-A3B", b.id]);
    expect(ids("others")).toEqual([a.id, b.id]);
    expect(copiesOf(all, "Qwen4-35B-A3B").map((r) => r.id)).toEqual([a.id, b.id]);
  });

  it("says whose copy each upload is in one line", () => {
    expect(copyLine(copy("johnlockejrr/Qwen4-35B-A3B-abliterated-Basalt", "Qwen4-35B-A3B"), referenceCatalog)).toBe("Uncensored copy of Qwen4 by johnlockejrr");
    expect(copyLine(copy("ann/Qwen4-NVFP4", "qwen4-35b-a3b"), referenceCatalog)).toBe("Copy of Qwen4 by ann");
    expect(copyLine(copy("bo/Mystery-7B-Basalt", "someone/mystery-7b"), referenceCatalog)).toBe("Copy of mystery-7b by bo");
    expect(copyLine(copy("cy/Lone-Basalt", null), referenceCatalog)).toBe("Uploaded by cy");
  });
});

describe("0.9.1: a verdict for every row, from the hardware alone", () => {
  const budget = budgetOf(referenceHardwareReport);

  it("estimates every row at once from the file sizes and this PC's card and RAM, and the app's answer replaces it", () => {
    const r = buildRows({ catalog: referenceCatalog, local: [qwenFile], downloads: [], fits: {}, sources: allOn, status: undefined, budget });
    expect(r.every((x) => x.fit !== null)).toBe(true);
    expect(r.find((x) => x.id === "ERNIE-5.5-Flash")?.fit).toBe("wont-run");
    expect(r.find((x) => x.id === "Qwen4-35B-A3B")?.fit).toBe("ram-help");
    const measured = buildRows({ catalog: referenceCatalog, local: [qwenFile], downloads: [], fits: { "Qwen4-35B-A3B": { ...referenceFits["Qwen4-35B-A3B"], badge: "fits-gpu" } }, sources: allOn, status: undefined, budget });
    expect(measured.find((x) => x.id === "Qwen4-35B-A3B")?.fit).toBe("fits-gpu");
  });

  it("the same PC gets the same budget whatever is free this minute", () => {
    const busy = { ...referenceHardwareReport, ram: { ...referenceHardwareReport.ram, availableBytes: 1 }, gpus: referenceHardwareReport.gpus.map((g) => ({ ...g, usedMib: 15_000 })) };
    expect(budgetOf(busy)).toEqual(budget);
  });

  it("'Only models this PC can run' drops rows that are too big and rows not judged yet; the running model stays", () => {
    const r = rows({ fits: { ...referenceFits, "Gemma-4-12B": undefined } });
    const kept = r.filter(runsHere).map((x) => x.id);
    expect(kept).toContain("Qwen4-35B-A3B");
    expect(kept).not.toContain("ERNIE-5.5-Flash");
    expect(kept).not.toContain("Gemma-4-12B");
    const tooBigButRunning = { ...(r.find((x) => x.id === "Qwen4-35B-A3B") as ModelRow), fit: "wont-run" as const };
    expect(runsHere(tooBigButRunning)).toBe(true);
  });

  it("keeps a downloaded model under the filter even when it is judged too big, so it can be started or deleted", () => {
    const r = rows({ fits: referenceFits });
    const qwen = r.find((x) => x.id === "Qwen4-35B-A3B") as ModelRow;
    const downloadedTooBig = { ...qwen, state: "downloaded" as const, fit: "wont-run" as const };
    expect(runsHere(downloadedTooBig)).toBe(false);
    expect(keptByFitFilter(downloadedTooBig)).toBe(true);
    const ernie = r.find((x) => x.id === "ERNIE-5.5-Flash") as ModelRow;
    expect(keptByFitFilter(ernie)).toBe(false);
  });

  it("names the four verdicts plainly, SSD when the rest is read from the drive", () => {
    expect(verdictOf("fits-gpu")).toBe("gpu");
    expect(VERDICT_WORDS[verdictOf("ram-help") as Verdict]).toBe("Graphics card + RAM");
    expect(VERDICT_WORDS[verdictOf("ram-help", true) as Verdict]).toBe("Graphics card + SSD");
    expect(VERDICT_WORDS[verdictOf("wont-run") as Verdict]).toBe("Too big for this PC");
    expect(verdictOf(null)).toBeNull();
    expect(hardwareLine(referenceHardwareReport)).toBe("RTX 5080 16 GB · 31 GB RAM");
  });
});

describe("dense models", () => {
  it("are too big when they don't fit the card, however much RAM there is", () => {
    const b = { vram: 14.8 * 1024 ** 3, ram: 27 * 1024 ** 3, ssd: true };
    expect(estimateFit(15.4e9, b).badge).toBe("ram-help");
    expect(estimateFit(15.4e9, b, true).badge).toBe("wont-run");
    expect(estimateFit(8e9, b, true).badge).toBe("fits-gpu");
  });
});
