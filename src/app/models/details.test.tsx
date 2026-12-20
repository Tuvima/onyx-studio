import { describe, expect, it, vi, beforeEach } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import { ModelsPage } from "./index";
import { SizePicker, hfTroubleText, parameterText, retryHfDetails, sizeWords } from "./ModelDetail";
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

describe("Size box (0.9.1)", () => {
  it("names sizes in plain words, biggest first, never by format code", () => {
    expect(sizeWords(packs)).toEqual({ "c.basalt": "Best quality", "b.basalt": "Balanced", "a.basalt": "Smallest" });
    expect(sizeWords(packs.slice(0, 2))).toEqual({ "b.basalt": "Best quality", "a.basalt": "Smaller" });
    expect(sizeWords(packs.slice(0, 1))).toEqual({ "a.basalt": "Best quality" });
  });
  it("shows the chosen size with a Recommended tag, and lists the others to pick from", async () => {
    const onChange = vi.fn();
    render(<SizePicker packs={packs} fits={fits} value="b.basalt" onChange={onChange} />);
    const trigger = screen.getByRole("button", { name: /^Size: Balanced · 34(\.0)? GB, recommended/ });
    expect(within(trigger).getByText("Recommended")).toBeTruthy();
    expect(screen.queryByText(/NVFP4|BF16|Q4/)).toBeNull();
    await userEvent.click(trigger);
    const list = screen.getByRole("listbox", { name: "Size" });
    expect(within(list).getAllByRole("option")).toHaveLength(3);
    expect(within(list).getAllByText("Recommended")).toHaveLength(1);
    expect(within(list).getByRole("option", { name: /Balanced/ }).getAttribute("aria-selected")).toBe("true");
    expect(within(list).queryByText(/NVFP4|BF16|Q4/)).toBeNull();
    await userEvent.click(within(list).getByRole("option", { name: /Smallest/ }));
    expect(onChange).toHaveBeenCalledWith("a.basalt");
    expect(screen.queryByRole("listbox")).toBeNull();
  });
  it("lists the sizes without tags while the fits are still being worked out, and is plain when there is one", async () => {
    const { rerender } = render(<SizePicker packs={packs} fits={undefined} value="a.basalt" onChange={() => {}} />);
    expect(screen.queryByText("Recommended")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: /^Size: Smallest/ }));
    expect(screen.getAllByRole("option")).toHaveLength(3);
    rerender(<SizePicker packs={packs.slice(0, 1)} fits={undefined} value="a.basalt" onChange={() => {}} />);
    expect((screen.getByRole("button", { name: /^Size: Best quality/ }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("Hugging Face trouble (0.9.1)", () => {
  const err = (code: string, message: string) => ({ code, message, fix: null });
  it("retries once on its own, never for a removed copy or one that needs a sign-in", () => {
    expect(retryHfDetails(0, err("hf-busy", "x"))).toBe(true);
    expect(retryHfDetails(0, err("hf-offline", "x"))).toBe(true);
    expect(retryHfDetails(1, err("hf-busy", "x"))).toBe(false);
    expect(retryHfDetails(0, err("hf-removed", "x"))).toBe(false);
    expect(retryHfDetails(0, err("hf-sign-in", "x"))).toBe(false);
  });
  it("says why, and offers Try again only when it can help", () => {
    expect(hfTroubleText(err("hf-busy", "Hugging Face is busy right now, so the model card didn't load."))).toEqual({ text: "Hugging Face is busy right now, so the model card didn't load.", canRetry: true });
    expect(hfTroubleText(err("hf-removed", "This copy was removed or renamed on Hugging Face.")).canRetry).toBe(false);
    expect(hfTroubleText(err("hf-sign-in", "This model needs a Hugging Face sign-in to see its details.")).canRetry).toBe(false);
    expect(hfTroubleText(new Error("boom"))).toEqual({ text: "The model card didn't load.", canRetry: true });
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
    expect(await within(page).findByText("48,213 downloads")).toBeTruthy();
    expect(within(page).getByText("apache-2.0")).toBeTruthy();
    expect(within(page).getByText("35.1B", { selector: "dd" })).toBeTruthy();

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

  it("puts the facts first, then the Size box, Details and the model card as written", async () => {
    vi.spyOn(api, "getHfDetails").mockResolvedValue({
      info: { downloads: 48213, likes: 321, lastModified: "2026-11-02T10:00:00Z", license: "apache-2.0", parameters: 35_100_000_000, baseModel: "Qwen/Qwen4-35B-A3B", task: "Image-Text-to-Text", abilities: [] },
      fetchedAt: 0,
      stale: false,
      card: "# About this model\n\nIt is good.",
    } as never);
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    const facts = await within(page).findByLabelText("Facts");
    for (const t of ["48,213 downloads", "321 likes", "Onyx pick"]) expect(within(facts).getByText(t)).toBeTruthy();
    expect(within(facts).getByText(/^Updated /)).toBeTruthy();
    const card = within(page).getByLabelText("Model card");
    expect(within(card).getByRole("heading", { name: "About this model" })).toBeTruthy();
    const pos = (el: Element) => Array.from(page.querySelectorAll("*")).indexOf(el);
    const box = within(page).getByLabelText("Download");
    const details = within(page).getByRole("region", { name: "Details" });
    expect(pos(facts)).toBeLessThan(pos(box));
    expect(pos(box)).toBeLessThan(pos(details));
    expect(pos(details)).toBeLessThan(pos(card));
  });

  it("says why Hugging Face details didn't load, keeps the catalog text and offers Try again after one quiet retry", async () => {
    const get = vi.spyOn(api, "getHfDetails").mockRejectedValue({ code: "hf-busy", message: "Hugging Face is busy right now, so the model card didn't load.", fix: null });
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(await within(page).findByText(/Hugging Face is busy right now/, undefined, { timeout: 6000 })).toBeTruthy();
    expect(get).toHaveBeenCalledTimes(2);
    expect(within(page).getByText(/Our pick for a 16 GB card/)).toBeTruthy();
    expect(within(page).queryByText(/downloads$/)).toBeNull();
    get.mockResolvedValue({ info: null, card: "# Back", fetchedAt: 0, stale: false });
    await userEvent.click(within(page).getByRole("button", { name: "Try again" }));
    expect(await within(page).findByRole("heading", { name: "Back" })).toBeTruthy();
  }, 10_000);

  it("a removed copy says so at once, with no Try again", async () => {
    const get = vi.spyOn(api, "getHfDetails").mockRejectedValue({ code: "hf-removed", message: "This copy was removed or renamed on Hugging Face.", fix: null });
    renderWithProviders(<ModelsPage />, "/models");
    const page = await screen.findByRole("article", { name: "Qwen4 (35B)" });
    expect(await within(page).findByText(/This copy was removed or renamed/)).toBeTruthy();
    expect(get).toHaveBeenCalledTimes(1);
    expect(within(page).queryByRole("button", { name: "Try again" })).toBeNull();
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
