import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import * as api from "../../lib/api";
import type { CatalogModel, ModelUpdate } from "../../lib/api";
import { ModelsPage } from "./index";
import { buildRows } from "./modelRows";
import { DEFAULT_FILTERS, useModelsView } from "./modelFilters";

const pack = (sha = "a".repeat(64)) => ({ file: "Tiny-Chat-NVFP4.basalt", quant: "NVFP4", totalSize: 4_200_000_000, parts: [{ name: "Tiny-Chat-NVFP4.basalt", size: 4_200_000_000, sha256: sha }] });
const community = (sha?: string): CatalogModel => ({
  id: "Tiny-Chat-Basalt",
  name: "Tiny Chat",
  maker: "sample-uploader",
  description: "Shared by the community.",
  source: "community",
  repo: "sample-uploader/Tiny-Chat-Basalt",
  abilities: ["text"],
  maxContext: 8192,
  kind: "moe",
  packs: [pack(sha)],
  recommendedForVramGib: null,
  guideUrl: null,
});
const update: ModelUpdate = { modelId: "Qwen4-35B-A3B", repo: "jesdga/Qwen4-35B-A3B-Basalt", firstFile: "Qwen4-35B-A3B-NVFP4.basalt", newPack: { ...pack("b".repeat(64)), file: "Qwen4-35B-A3B-NVFP4.basalt", totalSize: 34_500_000_000 }, detectedAt: 1, status: "available", message: null };

afterEach(() => vi.restoreAllMocks());
beforeEach(() => useModelsView.setState({ filters: DEFAULT_FILTERS, sort: null, tab: "recommended", fitOnly: true, split: 420 }));

describe("P37: model rows", () => {
  it("shows an update on a downloaded model only, and keeps its row out of 'downloading' while the new version downloads", async () => {
    const catalog = await api.getCatalog();
    const local = await api.listLocalModels();
    const upd = [update, { ...update, modelId: "Gemma-4-12B" }];
    const sources = { onyxPicks: true, basaltOfficial: true, community: true, addedByMe: true };
    const rows = buildRows({
      catalog,
      local,
      downloads: [
        { id: "update:jesdga/Qwen4-35B-A3B-Basalt/Qwen4-35B-A3B-NVFP4.basalt", modelId: "Qwen4-35B-A3B", repo: "jesdga/Qwen4-35B-A3B-Basalt", file: "x", parts: [], totalSize: 10, doneBytes: 5, state: "downloading", speedBps: 0, etaSecs: null, fileIndex: 1, fileCount: 1, error: null, destDir: "d" },
      ],
      fits: {},
      sources,
      status: undefined,
      updates: upd,
    });
    const qwen = rows.find((r) => r.id === "Qwen4-35B-A3B");
    expect(qwen?.update?.modelId).toBe("Qwen4-35B-A3B");
    expect(qwen?.state).toBe("downloaded");
    expect(rows.find((r) => r.id === "Gemma-4-12B")?.update ?? null).toBeNull();
  });
});

describe("P37: community uploads and the one-time warning", () => {
  it("labels the upload, warns once before the first download and never again", async () => {
    vi.spyOn(api, "getCatalog").mockResolvedValue([...api.referenceCatalog, community()]);
    const accepted = vi.spyOn(api, "acceptCommunityWarning");
    const started = vi.spyOn(api, "startDownload").mockResolvedValue({} as never);
    let warned = false;
    vi.spyOn(api, "getCommunityWarning").mockImplementation(async () => warned);
    accepted.mockImplementation(async () => {
      warned = true;
    });
    renderWithProviders(<ModelsPage />, "/models");
    const list = await screen.findByRole("list", { name: "Models list" });
    await userEvent.click(screen.getByRole("button", { name: "Made by others" }));
    await userEvent.click(await within(list).findByText("Tiny Chat"));
    const page = await screen.findByRole("article", { name: "Tiny Chat" });
    expect(within(page).getByText("Community upload · not checked by Onyx Studio")).toBeTruthy();
    expect(within(page).getByText("Community")).toBeTruthy();
    expect(within(page).getByText(/Uploaded by sample-uploader/)).toBeTruthy();
    expect(within(page).getByText(/verifies each file's size and the SHA-256/)).toBeTruthy();

    await userEvent.click(within(page).getByRole("button", { name: "Download Tiny Chat" }));
    const dialog = await screen.findByRole("dialog", { name: "This is a community upload" });
    expect(started).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Not now" }));
    expect(started).not.toHaveBeenCalled();

    await userEvent.click(within(page).getByRole("button", { name: "Download Tiny Chat" }));
    await userEvent.click(within(await screen.findByRole("dialog", { name: "This is a community upload" })).getByRole("button", { name: /I understand/ }));
    await waitFor(() => expect(started).toHaveBeenCalledWith("Tiny-Chat-Basalt", "Tiny-Chat-NVFP4.basalt"));
    expect(accepted).toHaveBeenCalledTimes(1);

    // The second time, the download starts straight away.
    started.mockClear();
    await waitFor(() => expect(within(page).getByRole("button", { name: "Download Tiny Chat" })).toBeTruthy());
    await userEvent.click(within(page).getByRole("button", { name: "Download Tiny Chat" }));
    expect(screen.queryByRole("dialog", { name: "This is a community upload" })).toBeNull();
    await waitFor(() => expect(started).toHaveBeenCalledTimes(1));
    expect(accepted).toHaveBeenCalledTimes(1);
  });

  it("says plainly when Hugging Face lists no checksum and doesn't offer that download", async () => {
    vi.spyOn(api, "getCatalog").mockResolvedValue([...api.referenceCatalog, community("")]);
    renderWithProviders(<ModelsPage />, "/models");
    const list = await screen.findByRole("list", { name: "Models list" });
    await userEvent.click(screen.getByRole("button", { name: "Made by others" }));
    await userEvent.click(await within(list).findByText("Tiny Chat"));
    const page = await screen.findByRole("article", { name: "Tiny Chat" });
    expect(within(page).getByText(/doesn't list a checksum for this file/)).toBeTruthy();
    expect((within(page).getByRole("button", { name: "Download Tiny Chat" }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("P37: Search Hugging Face", () => {
  it("lists what it found with the uploader and the 'not checked' words, and opens a result", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await screen.findByRole("list", { name: "Models list" });
    await userEvent.click(await screen.findByRole("button", { name: /Search Hugging Face/ }));
    const results = await screen.findByRole("region", { name: "Hugging Face results" });
    expect(within(results).getByText("Tiny-Chat-Basalt")).toBeTruthy();
    expect(within(results).getByText(/Community upload · not checked by Onyx Studio · Uploaded by sample-uploader/)).toBeTruthy();
    expect(within(results).getByText(/1 size · from 4\.2 GB · 1,204 downloads/)).toBeTruthy();
    expect(within(results).getByRole("button", { name: "Open Tiny-Chat-Basalt" })).toBeTruthy();
  });

  it("says so when nothing is found", async () => {
    vi.spyOn(api, "searchHfModels").mockResolvedValue([]);
    renderWithProviders(<ModelsPage />, "/models");
    await screen.findByRole("list", { name: "Models list" });
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "zzz");
    await userEvent.click(await screen.findByRole("button", { name: /Search Hugging Face for “zzz”/ }));
    expect(await screen.findByText(/No Basalt models found/)).toBeTruthy();
  });
});

describe("P37: an update for a downloaded model", () => {
  it("shows 'An update is out' with Update, and starts the update beside the old copy", async () => {
    vi.spyOn(api, "getModelUpdates").mockResolvedValue({ checkedAt: 1_800_000_000, updates: [update] });
    const start = vi.spyOn(api, "updateModel").mockResolvedValue({ checkedAt: 1, updates: [{ ...update, status: "downloading" }] });
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    const notice = await within(page).findByRole("region", { name: "An update is out" });
    expect(within(notice).getByText("An update for this model is out")).toBeTruthy();
    expect(within(notice).getByText(/Your current copy keeps working, and it is only replaced once the new one is checked and has started once/)).toBeTruthy();
    expect(screen.getByText(/An update for 1 model is out\./)).toBeTruthy();
    expect(within(await screen.findByRole("list", { name: "Models list" })).getByText("Update")).toBeTruthy();
    await userEvent.click(within(notice).getByRole("button", { name: "Update Qwen4 (35B)" }));
    await waitFor(() => expect(start).toHaveBeenCalledWith("Qwen4-35B-A3B"));
  });

  it("tells the person when an update could not be finished and the old copy stays", async () => {
    vi.spyOn(api, "getModelUpdates").mockResolvedValue({ checkedAt: 1, updates: [{ ...update, status: "failed", message: "The update didn't start, so your current copy stays in use. It doesn't fit on this PC." }] });
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(await within(page).findByText(/your current copy stays in use/)).toBeTruthy();
    expect(within(page).getByRole("button", { name: "Update Qwen4 (35B)" }).textContent).toBe("Try the update again");
  });
});
