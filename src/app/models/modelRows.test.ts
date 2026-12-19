import { describe, expect, it } from "vitest";
import { referenceCatalog, referenceFits } from "../../lib/api";
import type { Ability, DownloadItem, LocalModel, ServerStatus, Sources } from "../../lib/api";
import { FILTER_GROUPS, buildRows, countFor, matchesSearch, passesFilters, passesQuick, sortRows } from "./modelRows";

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

describe("filters, search and sort", () => {
  it("counts per option and filters like the mockup (every ticked option in a group is an OR)", () => {
    const r = rows();
    const onPc = FILTER_GROUPS[0].options[0];
    expect(countFor(r, onPc)).toBe(1);
    expect(r.filter((x) => passesFilters(x, {}))).toHaveLength(r.length);
    expect(r.filter((x) => passesFilters(x, { "show:not-downloaded": true })).map((x) => x.id)).toEqual(["Qwen4-35B-A3B"]);
    expect(r.filter((x) => passesFilters(x, { "fit:wont-run": true })).map((x) => x.id)).not.toContain("ERNIE-5.5-Flash");
    expect(r.filter((x) => passesFilters(x, { "source:onyx-pick": true })).map((x) => x.id)).toEqual(["ERNIE-5.5-Flash"]);
  });

  it("searches name, maker and repository", () => {
    const [q] = rows();
    expect(matchesSearch(q, "alibaba")).toBe(true);
    expect(matchesSearch(q, "jesdga")).toBe(true);
    expect(matchesSearch(q, "zzz")).toBe(false);
  });

  it("sorts best-for-this-PC first: loaded, then easiest fit, with 'won't run' last", () => {
    const ids = sortRows(rows(), "best").map((x) => x.id);
    expect(ids[0]).toBe("Qwen4-35B-A3B");
    expect(ids[ids.length - 1]).toBe("ERNIE-5.5-Flash");
    // downloaded models stay first, then the smallest
    const bySize = sortRows(rows(), "size").map((x) => x.id);
    expect(bySize[0]).toBe("Qwen4-35B-A3B");
    expect(bySize[1]).toBe("Gemma-4-12B");
  });

  it("marks only the engine's pick as the best fit, and puts it first among models not yet downloaded", () => {
    const r = rows({ bestId: "Gemma-4-12B" });
    expect(r.filter((x) => x.best).map((x) => x.id)).toEqual(["Gemma-4-12B"]);
    const ids = sortRows(r, "best").map((x) => x.id);
    expect(ids.indexOf("Gemma-4-12B")).toBe(1);
  });

  it("quick filters: every ticked feature is required, and Fits my PC hides what won't run", () => {
    const r = rows();
    const q = (features: Ability[], fitsOnly = false) => r.filter((x) => passesQuick(x, { features, fitsOnly })).map((x) => x.id);
    expect(q(["video"])).not.toContain("Gemma-4-12B");
    expect(q(["video"])).toContain("Qwen4-35B-A3B");
    expect(q(["pictures", "video"])).toEqual(q(["video"]).filter((id) => r.find((x) => x.id === id)?.abilities.includes("pictures")));
    expect(q([], true)).not.toContain("ERNIE-5.5-Flash");
  });
});

// INVESTIGATION (fails today): community uploads of one repo name by different uploaders share one catalog id,
// so one download marks every copy "downloading" and the list reuses the same React key.
describe("investigate: duplicate ids", () => {
  it("gives each uploader's copy its own id and its own download state", () => {
    const base = referenceCatalog.find((m) => m.id === "Gemma-4-12B")!;
    const mk = (owner: string) => ({ ...base, id: "DeepSeek-V4.1-Flash-1017-Basalt", name: "DeepSeek V4.1 Flash", source: "community" as const, repo: `${owner}/DeepSeek-V4.1-Flash-1017-Basalt`, maker: owner });
    const catalog = ["jesdga", "J", "mirror1"].map(mk);
    const dl = { id: "d", modelId: "DeepSeek-V4.1-Flash-1017-Basalt", state: "downloading", doneBytes: 1, totalSize: 100, error: null } as DownloadItem;
    const r = buildRows({ catalog, local: [], downloads: [dl], fits: {}, sources: allOn, status: undefined });
    expect(new Set(r.map((x) => x.id)).size).toBe(r.length);
    expect(r.filter((x) => x.state === "downloading")).toHaveLength(1);
  });
});
