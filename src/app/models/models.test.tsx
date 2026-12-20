import { beforeEach, describe, expect, it } from "vitest";
import { fireEvent, screen, waitFor, within } from "@testing-library/react";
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
  useModelsView.setState({ filters: DEFAULT_FILTERS, sort: null, tab: "recommended", fitOnly: true, split: 420 });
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
  it("lists one row per model: tile, name, status, description and how it runs here, beside the selected model's page", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(screen.queryByRole("table")).toBeNull();
    const qwen = rowOf(l, "Qwen4 (35B)");
    expect(within(qwen).getByText("Downloaded")).toBeTruthy();
    expect(within(qwen).getByText(/Our pick for a 16 GB card/)).toBeTruthy();
    expect(within(qwen).getByText("Graphics card + RAM")).toBeTruthy();
    expect(within(rowOf(l, "Gemma 4 (12B)")).getByText("Fits the graphics card")).toBeTruthy();
    expect(rowOf(l, "Gemma 4 (12B)").textContent).not.toMatch(/Downloaded|Running/);
    // no "versions" anywhere on the screen
    expect(document.body.textContent).not.toMatch(/version/i);
    // models on this PC come first
    expect(within(within(l).getAllByRole("listitem")[0]).getByText("Qwen4 (35B)")).toBeTruthy();
  });

  it("never scrolls sideways: no table or column resizers, and the list clips what is too wide", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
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

    expect(names.indexOf("Gemma 4 (12B)")).toBeGreaterThanOrEqual(0);
    expect(names.indexOf("Gemma 4 (12B)")).toBeLessThan(names.indexOf("Qwen4 (35B)"));
  });

  it("selects the best fit for this PC at first and keeps the page to the model, one Size box and its details", async () => {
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
    expect(within(box).getByRole("heading", { name: "Size" })).toBeTruthy();
    expect(within(box).getByText(/Best quality · 34\.4 GB/)).toBeTruthy();
    expect(within(box).queryByText(/NVFP4/)).toBeNull();
    expect(within(box).getByRole("button", { name: "Start chat with Qwen4 (35B)" }).textContent).toBe("Start a chat");
    const details = within(page).getByRole("region", { name: "Details" });
    for (const t of ["Licence", "Longest chat", "Can do"]) expect(within(details).getByText(t)).toBeTruthy();
    expect(within(details).getByText(/Vision, Video, Reasoning, Tools, Long context/)).toBeTruthy();
  });

  it("opens another model's page: the recommended size is preselected, one plain fit line, Download with its size", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    await userEvent.click(within(l).getByText("Gemma 4 (12B)"));
    const page = await screen.findByRole("article", { name: "Gemma 4 (12B)" });
    const picker = await within(page).findByRole("button", { name: /^Size: .*recommended/ });
    expect(within(picker).getByText("Recommended")).toBeTruthy();
    expect(await within(page).findByText(/Fits the graphics card|Graphics card \+ (RAM|SSD)|Too big for this PC/)).toBeTruthy();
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

  it("filters with the search box, the Filters panel (Size, Can), the tabs and the fit box, with a count and pills with ×", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(screen.getByRole("button", { name: "Filters, 0 on" })).toBeTruthy();
    await userEvent.click(filtersButton());
    let panel = await openFilters();
    expect(panel.queryByRole("radiogroup", { name: "Source" })).toBeNull();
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
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog", { name: "Filters" })).toBeNull();
    // "Only models this PC can run" is on at first, with the hardware it judges by; ticking it off shows what won't run
    const box = screen.getByRole("checkbox", { name: "Only models this PC can run" }) as HTMLInputElement;
    expect(box.checked).toBe(true);
    expect(screen.getByText("RTX 5080 16 GB · 31 GB RAM")).toBeTruthy();
    expect(within(l).queryByText("ERNIE 5.5 Flash")).toBeNull();
    await userEvent.click(box);
    expect(within(l).getByText("ERNIE 5.5 Flash")).toBeTruthy();
    expect(within(rowOf(l, "ERNIE 5.5 Flash")).getByText("Too big for this PC")).toBeTruthy();
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "baidu");
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("ERNIE 5.5 Flash")).toBeTruthy();
    await userEvent.clear(screen.getByRole("searchbox", { name: "Search models" }));
    // the tabs: Recommended at first, then Downloaded (remembered)
    expect(screen.getByRole("button", { name: "Recommended", pressed: true })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Downloaded" }));
    expect(within(l).queryByText("Gemma 4 (12B)")).toBeNull();
    expect(within(l).getByText("Qwen4 (35B)")).toBeTruthy();
    expect(useModelsView.getState().tab).toBe("downloaded");
    await userEvent.type(screen.getByRole("searchbox", { name: "Search models" }), "nothing like this");
    expect(await screen.findByText("No models match")).toBeTruthy();
  });

  it("brings back the bar between the list and the page: arrows and dragging change the width, which is remembered", async () => {
    renderWithProviders(<ModelsPage />, "/models");
    await list();
    const bar = screen.getByRole("separator", { name: /Resize the list/ });
    expect(bar.getAttribute("aria-orientation")).toBe("vertical");
    expect(bar.getAttribute("aria-valuenow")).toBe("420");
    bar.focus();
    await userEvent.keyboard("{ArrowRight}");
    expect(bar.getAttribute("aria-valuenow")).toBe("444");
    await userEvent.keyboard("{End}");
    expect(bar.getAttribute("aria-valuenow")).toBe("640");
    expect(JSON.parse(localStorage.getItem("onyx.models.view") ?? "{}").state.split).toBe(640);
    // jsdom has no PointerEvent: a MouseEvent carries clientX the same way.
    if (!("PointerEvent" in window)) vi.stubGlobal("PointerEvent", MouseEvent);
    fireEvent.pointerDown(bar, { clientX: 500, pointerId: 1 });
    fireEvent.pointerMove(bar, { clientX: 300, pointerId: 1 });
    fireEvent.pointerUp(bar, { pointerId: 1 });
    expect(bar.getAttribute("aria-valuenow")).toBe("440");
    // the list's width follows, never wider than leaves room for the page
    const listPane = screen.getByRole("list", { name: "Models list" }).closest("div[style]") as HTMLElement;
    expect(listPane.style.width).toBe("440px");
    expect(listPane.style.maxWidth).toMatch(/calc\(100% - /);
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

describe("0.9.1: Made by others", () => {
  it("lists each copy on its own row saying whose it is, and the model page opens only that model's copies", async () => {
    vi.spyOn(api, "getCatalog").mockResolvedValue([...api.referenceCatalog, upload()]);
    renderWithProviders(<ModelsPage />, "/models");
    const l = await list();
    expect(within(l).queryByText("Qwen4 35B NVIDIA NVFP4")).toBeNull();
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    await userEvent.click(within(page).getByRole("button", { name: "1 copy of this model made by other people ›" }));
    expect(screen.getByRole("button", { name: "Made by others", pressed: true })).toBeTruthy();
    const row = rowOf(l, "Qwen4 35B NVIDIA NVFP4");
    expect(within(row).getByText("Copy of Qwen4 by ncls-p")).toBeTruthy();
    expect(screen.getByText("Copies of Qwen4 (35B)")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /Show all copies/ }));
    expect(screen.queryByText("Copies of Qwen4 (35B)")).toBeNull();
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
