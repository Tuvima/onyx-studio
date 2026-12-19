import { beforeEach, describe, expect, it } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import { afterEach, vi } from "vitest";
import * as api from "../../lib/api";
import { cancelDownload, listDownloads } from "../../lib/api";
import type { CatalogModel, DownloadItem } from "../../lib/api";
import { ModelsPage } from "./index";
import { DEFAULT_FILTERS, useModelsView } from "./modelFilters";

beforeEach(() => {
  localStorage.clear();
  useModelsView.setState({ filters: DEFAULT_FILTERS, sort: null });
});

afterEach(() => {
  vi.restoreAllMocks();
});

async function list() {
  const l = await screen.findByRole("list", { name: "Models list" });
  await within(l).findByText("Gemma 4 (12B)");
  return l;
}

const rowOf = (l: HTMLElement, name: string) => within(l).getByText(name).closest("li") as HTMLElement;
const openFilters = async () => within(await screen.findByRole("dialog", { name: "Filters" }));
const filtersButton = () => screen.getByRole("button", { name: /^Filters, \d+ on$/ });

describe("Models screen (browser preview API)", () => {
  it("lists one row per model: tile, name, status, description, ability icons and age, beside the selected model's page", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(screen.queryByRole("table")).toBeNull();
    const qwen = rowOf(l, "Qwen4 (35B)");
    expect(within(qwen).getByText(/Running|On this PC/)).toBeTruthy();
    expect(within(qwen).getByText(/Our pick for a 16 GB card/)).toBeTruthy();
    for (const a of ["Vision", "Tools", "Reasoning"]) expect(within(qwen).getByRole("img", { name: a })).toBeTruthy();
    expect(within(qwen).getByText(/ago|–/)).toBeTruthy();
    expect(rowOf(l, "Gemma 4 (12B)").textContent).not.toMatch(/Running|On this PC/);
    // models on this PC come first
    expect(within(within(l).getAllByRole("listitem")[0]).getByText("Qwen4 (35B)")).toBeTruthy();
  });

  it("never scrolls sideways: no table, no column or split resizers, and the list clips what is too wide", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(screen.queryByRole("separator")).toBeNull();
    expect(l.style.width).toBe("");
    expect(l.style.minWidth).toBe("");
    expect(l.parentElement?.className).toMatch(/overflow-x-hidden/);
    expect(l.className).toMatch(/min-w-0/);
  });

  it("sorts from the Sort menu", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    await userEvent.click(screen.getByRole("button", { name: "Sort: Best for this PC" }));
    for (const t of ["Best for this PC", "Most downloaded", "Recently updated", "Size", "Name"]) expect(screen.getByRole("menuitem", { name: new RegExp(t) })).toBeTruthy();
    await userEvent.click(screen.getByRole("menuitem", { name: /Name/ }));
    expect(screen.getByRole("button", { name: "Sort: Name" })).toBeTruthy();
    const names = within(l).getAllByRole("listitem").map((li) => li.querySelector("span.truncate")?.textContent ?? "");

    expect(names.indexOf("ERNIE 5.5 Flash")).toBeLessThan(names.indexOf("Qwen4 (35B)"));
  });

  it("selects the best fit for this PC at first and keeps the page to the model, one Version box and its details", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await list();
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(within(page).getByText(/Alibaba|jesdga/)).toBeTruthy();
    expect(within(page).getByRole("button", { name: "Open on Hugging Face" })).toBeTruthy();
    expect(within(page).getByText("Onyx pick")).toBeTruthy();
    // none of the old summary panels
    expect(within(page).queryByRole("list", { name: "This PC" })).toBeNull();
    expect(within(page).queryByRole("list", { name: "Tags" })).toBeNull();
    expect(within(page).queryByRole("button", { name: "Technical details" })).toBeNull();
    const box = within(page).getByRole("region", { name: "Download" });
    expect(within(box).getByRole("heading", { name: "Version" })).toBeTruthy();
    expect(within(box).getByRole("button", { name: "Start chat with Qwen4 (35B)" }).textContent).toBe("Start a chat");
    const details = within(page).getByRole("region", { name: "Details" });
    for (const t of ["Licence", "Longest chat", "Can do"]) expect(within(details).getByText(t)).toBeTruthy();
    expect(within(details).getByText(/Vision, Video, Reasoning, Tools, Long context/)).toBeTruthy();
  });

  it("opens another model's page: the recommended version is preselected, one plain fit line, Download with its size", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    await userEvent.click(within(l).getByText("Gemma 4 (12B)"));
    const page = await screen.findByRole("article", { name: "Gemma 4 (12B)" });
    const picker = await within(page).findByRole("button", { name: /^Version: .*recommended/ });
    expect(within(picker).getByText("Recommended")).toBeTruthy();
    expect(await within(page).findByText(/Fits on your graphics card|Uses your graphics card and RAM|Too big for this PC/)).toBeTruthy();
    expect(within(page).getByRole("button", { name: "Download Gemma 4 (12B)" }).textContent).toMatch(/Download \d+\.\d GB/);
    // the reason sits behind "Show details"
    expect(within(page).queryByText(/Basalt|estimate|memory/i, { selector: "p" })).toBeNull();
    await userEvent.click(within(page).getByRole("button", { name: "Show details" }));
    expect(within(page).getByRole("button", { name: "Hide details" })).toBeTruthy();
  });

  it("starts a download and shows inline progress, details, and Pause and Cancel", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    await userEvent.click(within(l).getByText("Gemma 4 (12B)"));
    await userEvent.click(await screen.findByRole("button", { name: "Download Gemma 4 (12B)" }));
    await waitFor(async () => expect((await listDownloads()).length).toBeGreaterThan(0));
    const page = await screen.findByRole("article", { name: "Gemma 4 (12B)" });
    expect(await within(page).findByRole("button", { name: "Pause downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(within(page).getByRole("button", { name: "Cancel downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(within(page).getByRole("progressbar", { name: "Downloading Gemma 4 (12B)" })).toBeTruthy();
    expect(within(page).getByText(/of .* GB · 85\.0 MB\/s · about 4 minutes left/)).toBeTruthy();
    expect(within(page).getByText(/Keeps going in the background/)).toBeTruthy();
    expect(within(rowOf(l, "Gemma 4 (12B)")).getByText(/Downloading \d+%/)).toBeTruthy();
    for (const d of await listDownloads()) await cancelDownload(d.id); // the preview keeps downloads between tests
  });

  it("filters with the search box, the Filters panel (Size, Source, Can) and an On this PC tab, with a count and pills with ×", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(screen.getByRole("button", { name: "Filters, 0 on" })).toBeTruthy();
    await userEvent.click(filtersButton());
    let panel = await openFilters();
    await userEvent.click(panel.getByRole("button", { name: "Video" }));
    expect(screen.getByRole("button", { name: "Filters, 1 on" })).toBeTruthy();
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("Qwen4 (35B)")).toBeTruthy();
    expect(screen.getByRole("status").textContent).toMatch(/of \d+ models/);
    await userEvent.click(screen.getByRole("button", { name: "Remove filter Video" }));
    expect(within(l).getByText("Gemma 4 (12B)")).toBeTruthy();
    await userEvent.click(filtersButton()); // clicking outside closed the panel
    panel = await openFilters();
    await userEvent.click(within(panel.getByRole("radiogroup", { name: "Size" })).getByRole("radio", { name: "≤ 16 GB" }));
    expect(within(l).queryByText("Qwen4 (35B)")).toBeNull();
    expect(within(l).getByText("Gemma 4 (12B)")).toBeTruthy();
    await userEvent.click(panel.getByRole("button", { name: "Clear all" }));
    await userEvent.click(within(panel.getByRole("radiogroup", { name: "Source" })).getByRole("radio", { name: "On this PC" }));
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    await userEvent.click(panel.getByRole("button", { name: "Clear all" }));
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Filters" })).toBeNull();
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "baidu");
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("ERNIE 5.5 Flash")).toBeTruthy();
    await userEvent.clear(screen.getByRole("searchbox", { name: "Search models" }));
    await userEvent.click(screen.getByRole("tab", { name: /On this PC/ }));
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("Qwen4 (35B)")).toBeTruthy();
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "nothing like this");
    expect(await screen.findByText("No models match")).toBeTruthy();
  });

  it("asks before deleting a model, from the ⋯ menu", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await list();
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(within(page).getByRole("button", { name: "Start chat with Qwen4 (35B)" })).toBeTruthy();
    await userEvent.click(within(page).getByRole("button", { name: "More for Qwen4 (35B)" }));
    expect(screen.getByRole("menuitem", { name: "Open folder" })).toBeTruthy();
    await userEvent.click(screen.getByRole("menuitem", { name: "Delete" }));
    expect(await screen.findByRole("dialog", { name: /Delete Qwen4/ })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Keep it" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("links to Add from a link in Settings", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const link = await screen.findByRole("link", { name: "Add from a link" });
    expect(link.getAttribute("href")).toBe("/settings?tab=sources");
  });
});

const upload = (): CatalogModel => ({
  id: "ncls-p/Qwen4-35B-NVIDIA-NVFP4",
  name: "Qwen4 35B NVIDIA NVFP4",
  maker: "ncls-p",
  description: "Shared by the community.",
  source: "community",
  repo: "ncls-p/Qwen4-35B-NVIDIA-NVFP4",
  abilities: ["text"],
  maxContext: 8192,
  kind: "moe",
  packs: [{ file: "a.basalt", quant: "NVFP4", totalSize: 1_000_000_000, parts: [{ name: "a.basalt", size: 1_000_000_000, sha256: "a".repeat(64) }] }],
  recommendedForVramGib: null,
  guideUrl: null,
  family: "Qwen4-35B-A3B",
});

describe("community versions folded under their model", () => {
  it("shows '+ N versions' under the model, opens nested rows, and the model page links back to them", async () => {
    vi.spyOn(api, "getCatalog").mockResolvedValue([...api.referenceCatalog, upload()]);
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(within(l).queryByText("Qwen4 35B NVIDIA NVFP4")).toBeNull();
    const toggle = within(rowOf(l, "Qwen4 (35B)")).getByRole("button", { name: /\+ 1 version of Qwen4/ });
    expect(toggle.getAttribute("aria-expanded")).toBe("false");
    await userEvent.click(toggle);
    expect(toggle.getAttribute("aria-expanded")).toBe("true");
    await userEvent.click(within(l).getByText("Qwen4 35B NVIDIA NVFP4"));
    expect(await screen.findByRole("article", { name: "Qwen4 35B NVIDIA NVFP4" })).toBeTruthy();
    await userEvent.click(within(rowOf(l, "Qwen4 (35B)")).getByRole("button", { name: /\+ 1 version of Qwen4/ }));
    await userEvent.click(within(l).getByText("Qwen4 (35B)"));
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    await userEvent.click(within(page).getByRole("button", { name: /1 community version of this model/ }));
    expect(within(l).getByText("Qwen4 35B NVIDIA NVFP4")).toBeTruthy();
  });
});

describe("arriving from the downloads indicator", () => {
  const item = (done: number): DownloadItem => ({ id: "d1", modelId: "Gemma-4-12B", repo: "x/y", file: "f", parts: [], totalSize: 1000, doneBytes: done, state: "downloading", speedBps: 1, etaSecs: 10, fileIndex: 1, fileCount: 1, error: null, destDir: "d" });

  it("shows the downloading model once; picking another model mid-download sticks", async () => {
    const dl = vi.spyOn(api, "listDownloads").mockResolvedValue([item(100)]);
    const { client } = renderWithProviders(<ModelsPage />, "/models#downloads");
    expect(await screen.findByRole("article", { name: "Gemma 4 (12B)" })).toBeTruthy();
    const l = await list();
    await userEvent.click(within(l).getByText("Qwen4 (35B)"));
    expect(await screen.findByRole("article", { name: "Qwen4 (35B)" })).toBeTruthy();
    for (const done of [300, 500]) {
      dl.mockResolvedValue([item(done)]);
      await client.invalidateQueries({ queryKey: ["downloads"] });
      await waitFor(() => expect(within(rowOf(l, "Gemma 4 (12B)")).getByText(`Downloading ${done / 10}%`)).toBeTruthy());
      expect(screen.getByRole("article", { name: "Qwen4 (35B)" })).toBeTruthy();
    }
  });
});
