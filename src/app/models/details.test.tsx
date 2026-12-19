import { describe, expect, it, vi, beforeEach } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import { ModelsPage } from "./index";
import { VersionPicker, parameterText } from "./ModelDetail";
import { ABILITY_HELP, ABILITY_LABELS, chipAbilities } from "./modelRows";
import type { PackFit } from "../../lib/api";
import * as api from "../../lib/api";

const fit = (badge: "fits-gpu" | "ram-help" | "wont-run") => ({ badge, estimate: false, why: "", largestContext: {} });
const packs = [
  { file: "a.basalt", quant: "Q4", totalSize: 10e9 },
  { file: "b.basalt", quant: "NVFP4", totalSize: 34e9 },
  { file: "c.basalt", quant: "BF16", totalSize: 200e9 },
];
const fits: PackFit[] = [
  { file: "a.basalt", quant: "Q4", totalSize: 10e9, fit: fit("fits-gpu"), recommended: false },
  { file: "b.basalt", quant: "NVFP4", totalSize: 34e9, fit: fit("ram-help"), recommended: true },
  { file: "c.basalt", quant: "BF16", totalSize: 200e9, fit: fit("wont-run"), recommended: false },
];

describe("tags (P28)", () => {
  it("uses Hugging Face's words, each with a plain tooltip text", () => {
    expect(Object.values(ABILITY_LABELS)).toEqual(["Text", "Vision", "Video", "Reasoning", "Tools", "Long context"]);
    for (const a of Object.keys(ABILITY_LABELS) as (keyof typeof ABILITY_LABELS)[]) expect(ABILITY_HELP[a].length).toBeGreaterThan(10);
    expect(ABILITY_HELP.pictures).toBe("Understands pictures you attach");
  });
  it("merges the catalog's and Hugging Face's abilities without repeats or plain text", () => {
    expect(chipAbilities(["text", "tools", "pictures"], ["pictures", "reasoning"])).toEqual(["pictures", "reasoning", "tools"]);
    expect(chipAbilities(undefined, undefined)).toEqual([]);
  });
  it("writes parameter counts in plain words", () => {
    expect(parameterText(35_100_000_000)).toBe("35.1B parameters");
    expect(parameterText(12_000_000_000)).toBe("12B parameters");
    expect(parameterText(null)).toBeNull();
  });
});

describe("version picker with fit dots", () => {
  it("shows a coloured dot per version, a Recommended tag and the key", async () => {
    const onChange = vi.fn();
    render(<VersionPicker packs={packs} fits={fits} value="b.basalt" onChange={onChange} />);
    const group = screen.getByRole("radiogroup", { name: "Version" });
    expect(within(group).getByTestId("dot-Q4").getAttribute("data-fit")).toBe("fits-gpu");
    expect(within(group).getByTestId("dot-NVFP4").getAttribute("data-fit")).toBe("ram-help");
    expect(within(group).getByTestId("dot-BF16").getAttribute("data-fit")).toBe("wont-run");
    expect(within(group).getAllByText("Recommended")).toHaveLength(1);
    // words as well as colour
    expect(within(group).getByRole("radio", { name: /NVFP4.*Runs with RAM help.*recommended/ }).getAttribute("aria-checked")).toBe("true");
    expect(within(group).getByRole("radio", { name: /BF16.*Too big for this PC/ })).toBeTruthy();
    const key = screen.getByRole("list", { name: "Key" });
    for (const t of ["Fits on your graphics card", "Runs with RAM help (slower)", "Too big for this PC"]) expect(within(key).getByText(t)).toBeTruthy();
    await userEvent.click(within(group).getByRole("radio", { name: /Q4/ }));
    expect(onChange).toHaveBeenCalledWith("a.basalt");
  });
  it("lists the versions straight away while the fits are still being worked out", () => {
    render(<VersionPicker packs={packs} fits={undefined} value="a.basalt" onChange={() => {}} />);
    expect(screen.getAllByRole("radio")).toHaveLength(3);
    expect(screen.getByTestId("dot-Q4").getAttribute("data-fit")).toBe("checking");
  });
});

describe("Models detail (browser preview API)", () => {
  beforeEach(async () => {
    localStorage.clear();
    await api.clearTrustedSites();
  });

  it("shows the Hugging Face tags, facts and a link that asks before leaving", async () => {
    const open = vi.spyOn(api, "openExternalUrl").mockResolvedValue();
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    const tags = within(page).getByRole("list", { name: "Tags" });
    expect(within(tags).getByText("Image-Text-to-Text")).toBeTruthy();
    expect(within(tags).getByText("Base")).toBeTruthy();
    expect(await within(page).findByText("48,213")).toBeTruthy();
    expect(within(page).getByText("apache-2.0")).toBeTruthy();
    expect(within(page).getByText("35.1B parameters", { selector: "dd" })).toBeTruthy();

    await userEvent.click(within(page).getByRole("button", { name: "Open on Hugging Face" }));
    const dialog = await screen.findByRole("dialog", { name: "Open this page in your browser?" });
    expect(within(dialog).getByTestId("link-address").textContent).toBe("https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt");
    expect(open).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
    expect(open).not.toHaveBeenCalled();
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("remembers 'Don't ask again' per site and Settings can forget it", async () => {
    const open = vi.spyOn(api, "openExternalUrl").mockResolvedValue();
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    await userEvent.click(within(page).getByRole("button", { name: "Open on Hugging Face" }));
    await userEvent.click(screen.getByRole("checkbox", { name: "Don't ask again for huggingface.co" }));
    await userEvent.click(screen.getByRole("button", { name: "Open page" }));
    expect(open).toHaveBeenCalledWith("https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt");
    expect(api.getTrustedSites()).toEqual(["huggingface.co"]);
    // next time: no question for that site
    open.mockClear();
    await userEvent.click(within(page).getByRole("button", { name: "Open on Hugging Face" }));
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(open).toHaveBeenCalledTimes(1);
    await api.clearTrustedSites();
    expect(api.getTrustedSites()).toEqual([]);
  });

  it("renders the model card safely and sends its links through the question", async () => {
    vi.spyOn(api, "getHfDetails").mockResolvedValue({
      info: null,
      fetchedAt: 0,
      stale: false,
      card: "# Hello\n\n<script>window.__pwned = 1</script>\n\n[site](https://example.com/x)\n\n![ok](https://huggingface.co/a/b/resolve/main/c.png)\n\n![evil](https://evil.example/t.png)",
    });
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    // The card is the main body: shown at once, with no toggle to open it.
    const card = await within(page).findByLabelText("Model card");
    expect(within(page).queryByRole("button", { name: "Model card" })).toBeNull();
    expect(card.querySelector("script")).toBeNull();
    expect((window as unknown as { __pwned?: number }).__pwned).toBeUndefined();
    expect(card.querySelectorAll("img")).toHaveLength(1);
    expect(card.querySelector("img")?.getAttribute("src")).toBe("https://huggingface.co/a/b/resolve/main/c.png");
    await userEvent.click(within(card).getByRole("link", { name: "site" }));
    const dialog = await screen.findByRole("dialog", { name: "Open this page in your browser?" });
    expect(within(dialog).getByTestId("link-address").textContent).toBe("https://example.com/x");
  });

  it("puts the summary and Hugging Face facts first, then the model card, with Technical details still closed", async () => {
    vi.spyOn(api, "getHfDetails").mockResolvedValue({
      info: { downloads: 48213, likes: 321, lastModified: "2026-11-02T10:00:00Z", license: "apache-2.0", parameters: 35_100_000_000, baseModel: "Qwen/Qwen4-35B-A3B", task: "Image-Text-to-Text", abilities: [] },
      fetchedAt: 0,
      stale: false,
      card: "# About this model\n\nIt is good.",
    } as never);
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    const facts = await within(page).findByLabelText("Hugging Face facts");
    for (const label of ["Downloads", "Likes", "Updated", "Licence", "Base model"]) expect(within(facts).getByText(label)).toBeTruthy();
    const card = within(page).getByLabelText("Model card");
    expect(within(card).getByRole("heading", { name: "About this model" })).toBeTruthy();
    // Order on the page: facts, then the download card, then the model card, then Technical details.
    const pos = (el: Element) => Array.from(page.querySelectorAll("*")).indexOf(el);
    expect(pos(facts)).toBeLessThan(pos(within(page).getByLabelText("Download")));
    expect(pos(within(page).getByLabelText("Download"))).toBeLessThan(pos(card));
    expect(pos(card)).toBeLessThan(pos(within(page).getByLabelText("Technical details")));
    expect(within(page).getByRole("button", { name: "Technical details" }).getAttribute("aria-expanded")).toBe("false");
  });

  it("falls back to the catalog text when Hugging Face can't be reached", async () => {
    vi.spyOn(api, "getHfDetails").mockRejectedValue(new Error("offline"));
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(await within(page).findByText(/Hugging Face details aren't available right now/)).toBeTruthy();
    expect(within(page).getByText(/Our pick for a 16 GB card/)).toBeTruthy();
  });
});

describe("0.8.4: dense models say RAM can't help", async () => {
  const { denseNote } = await import("./ModelDetail");
  const { buildRows } = await import("./modelRows");
  const { referenceCatalog, referenceFits } = await import("../../lib/api");
  const rows = buildRows({ catalog: referenceCatalog, local: [], downloads: [], fits: referenceFits, sources: { onyxPicks: true, basaltOfficial: true, community: true, addedByMe: true }, status: undefined });
  it("shows the line for a dense model from the list and not for a mixture-of-experts one", () => {
    const gemma = rows.find((r) => r.id === "Gemma-4-12B");
    const qwen = rows.find((r) => r.id === "Qwen4-35B-A3B");
    expect(gemma?.catalog?.kind).toBe("dense");
    expect(denseNote(gemma!)).toContain("has to fit on your graphics card");
    expect(denseNote(qwen!)).toBeNull();
  });
});
