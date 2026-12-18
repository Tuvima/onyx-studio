import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import * as api from "../../lib/api";
import type { GpuModePreview, MoreSpeedInfo, Settings, TuneResult } from "../../lib/api";
import { MoreSpeed, withAllCards, withRequests } from "./MoreSpeed";
import { AutoTuneCard } from "../dashboard/AutoTune";
import { PerCard } from "../dashboard";

afterEach(() => vi.restoreAllMocks());

const base: Settings = { simple: { conversationLength: "long", thinking: "deep", saveMemory: false }, advanced: {}, presets: [], trustedLinkSites: [] } as unknown as Settings;

const info = (over: Partial<MoreSpeedInfo> = {}): MoreSpeedInfo => ({
  gpus: {
    cards: [
      { index: 0, name: "GeForce RTX 5090", vramMib: 32607, supported: true },
      { index: 1, name: "GeForce RTX 5080", vramMib: 16303, supported: true },
    ],
    offer: true,
    gpu: "0,1",
    explanation: "",
  },
  gpu: "",
  gpuMode: "",
  maxRunning: 1,
  suggestedRequests: 1,
  pairedDevices: 0,
  codingApp: false,
  ...over,
});

const fit = (sentence: string) => ({ badge: "fits-gpu" as const, estimate: false, why: "", largestContext: {}, split: { gpuModel: 1, ramModel: 0, conversation: 1, free: 1, sentence, fromSsd: false } });
const modes: GpuModePreview[] = [
  { mode: "peer", title: "Share the work", plain: "Second card helps.", available: true, fit: fit("Across your 2 graphics cards peer sentence."), unavailableWhy: "", recommended: true },
  { mode: "split", title: "Split the model in layers", plain: "Layers.", available: true, fit: fit("split sentence"), unavailableWhy: "", recommended: false },
  { mode: "pool", title: "A copy on each card", plain: "Copies.", available: false, fit: null, unavailableWhy: "too big for these cards", recommended: false },
];

function Host({ onSettings }: { onSettings?: (s: Settings) => void }) {
  const [s, setS] = useState(base);
  return (
    <MoreSpeed
      settings={s}
      onChange={(n) => {
        setS(n);
        onSettings?.(n);
      }}
    />
  );
}

describe("P38: use all graphics cards", () => {
  it("lists every card, previews each mode, recommends one and writes gpu and gpu-mode when switched on", async () => {
    vi.spyOn(api, "getMoreSpeedInfo").mockResolvedValue(info());
    vi.spyOn(api, "previewGpuModes").mockResolvedValue(modes);
    vi.spyOn(api, "getRouter").mockResolvedValue({ enabled: false, models: [], plan: null } as never);
    let last: Settings | undefined;
    renderWithProviders(<Host onSettings={(s) => (last = s)} />);
    expect(await screen.findByText(/2 NVIDIA cards: GeForce RTX 5090 \(32 GB\), GeForce RTX 5080 \(16 GB\)/)).toBeTruthy();
    expect(await screen.findByText("Recommended")).toBeTruthy();
    expect(screen.getByText(/Not possible: too big for these cards/)).toBeTruthy();
    expect((screen.getByRole("radio", { name: /A copy on each card/ }) as HTMLInputElement).disabled).toBe(true);
    await userEvent.click(screen.getByRole("switch", { name: "Use all graphics cards" }));
    expect(last?.advanced).toEqual({ gpu: "0,1", "gpu-mode": "peer" });
    await userEvent.click(screen.getByRole("radio", { name: /Split the model in layers/ }));
    expect(last?.advanced["gpu-mode"]).toBe("split");
    await userEvent.click(screen.getByRole("switch", { name: "Use all graphics cards" }));
    expect(last?.advanced).toEqual({});
  });

  it("explains mixed cards and doesn't offer them", async () => {
    vi.spyOn(api, "getMoreSpeedInfo").mockResolvedValue(
      info({ gpus: { cards: [{ index: 0, name: "GeForce RTX 5080", vramMib: 16303, supported: true }, { index: 1, name: "GeForce RTX 4090", vramMib: 24564, supported: false }], offer: false, gpu: "", explanation: "Only one of your graphics cards is an RTX 50-series card." } }),
    );
    const previews = vi.spyOn(api, "previewGpuModes");
    vi.spyOn(api, "getRouter").mockResolvedValue({ enabled: false, models: [], plan: null } as never);
    renderWithProviders(<Host />);
    expect(await screen.findByText(/Only one of your graphics cards is an RTX 50-series card/)).toBeTruthy();
    expect(screen.queryByRole("switch", { name: "Use all graphics cards" })).toBeNull();
    expect(previews).not.toHaveBeenCalled();
  });
});

describe("P38: answer several requests at once", () => {
  it("defaults to one, shows the memory cost, and suggests 2 to 4 when devices are paired", async () => {
    vi.spyOn(api, "getMoreSpeedInfo").mockResolvedValue(info({ gpus: { cards: [], offer: false, gpu: "", explanation: "" }, suggestedRequests: 3, pairedDevices: 2 }));
    vi.spyOn(api, "getRouter").mockResolvedValue({ enabled: false, models: [], plan: null } as never);
    const cost = vi.spyOn(api, "previewMaxRunning").mockImplementation(async (n) => ({ requests: n, extraBytes: n * 4e8, badge: "fits-gpu", sentence: `cost for ${n}` }));
    let last: Settings | undefined;
    renderWithProviders(<Host onSettings={(s) => (last = s)} />);
    expect(await screen.findByText("cost for 1")).toBeTruthy();
    expect(screen.getByText(/Devices are paired, so 3 is suggested/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Use the suggested 3" }));
    expect(last?.advanced["max-running"]).toBe(3);
    await waitFor(() => expect(cost).toHaveBeenCalledWith(3));
    expect(await screen.findByText("cost for 3")).toBeTruthy();
  });

  it("writes 1 as no override and caps at 8", () => {
    expect(withRequests(base, 1).advanced).toEqual({});
    expect(withRequests(base, 12).advanced["max-running"]).toBe(8);
    expect(withAllCards(base, true, "0,1", "pool").advanced).toEqual({ gpu: "0,1", "gpu-mode": "pool" });
  });
});

const found: TuneResult = {
  model: "qwen4",
  beforeTokensPerSecond: 100,
  afterTokensPerSecond: 120,
  faster: true,
  trials: [{ label: "Use the plain speed-up helper", key: "drafter", value: "mtp", tokensPerSecond: 120, passesPlanner: true, kept: true }],
  changes: [{ key: "drafter", value: "mtp", plain: "Use the plain speed-up helper." }],
};

describe("P38: Auto-tune", () => {
  it("shows before and after and only saves on Keep", async () => {
    vi.spyOn(api, "getAutotuneState").mockResolvedValue({ pending: null, kept: null });
    vi.spyOn(api, "getServerStatus").mockResolvedValue({ state: "stopped", percent: null, model: null, port: null } as never);
    vi.spyOn(api, "startAutotune").mockResolvedValue(found);
    const keep = vi.spyOn(api, "keepAutotune").mockResolvedValue({ result: found, before: {} });
    renderWithProviders(<AutoTuneCard />);
    await userEvent.click(await screen.findByRole("button", { name: "Auto-tune" }));
    expect(await screen.findByText(/100\.0 tokens per second before, 120\.0 tokens per second after/)).toBeTruthy();
    expect(keep).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Keep these settings" }));
    await waitFor(() => expect(keep).toHaveBeenCalled());
  });

  it("can be undone after Keep, and Undo before Keep changes nothing", async () => {
    vi.spyOn(api, "getAutotuneState").mockResolvedValue({ pending: null, kept: { result: found, before: { drafter: null } } });
    vi.spyOn(api, "getServerStatus").mockResolvedValue({ state: "stopped", percent: null, model: null, port: null } as never);
    const undo = vi.spyOn(api, "undoAutotune").mockResolvedValue({ model: "qwen4", restored: [], keptChanged: ["spec"], message: "Kept as they are now, because they changed after Auto-tune: spec." });
    renderWithProviders(<AutoTuneCard />);
    expect(await screen.findByText(/Auto-tune is on for /)).toBeTruthy();
    await userEvent.click(await screen.findByRole("button", { name: "Undo Auto-tune" }));
    await waitFor(() => expect(undo).toHaveBeenCalled());
    expect(await screen.findByText(/changed after Auto-tune: spec/)).toBeTruthy();
  });

  it("offers Cancel while it runs", async () => {
    vi.spyOn(api, "getAutotuneState").mockResolvedValue({ pending: null, kept: null });
    vi.spyOn(api, "getServerStatus").mockResolvedValue({ state: "stopped", percent: null, model: null, port: null } as never);
    vi.spyOn(api, "startAutotune").mockImplementation(() => new Promise(() => undefined));
    const cancel = vi.spyOn(api, "cancelAutotune").mockResolvedValue();
    renderWithProviders(<AutoTuneCard />);
    await userEvent.click(await screen.findByRole("button", { name: "Auto-tune" }));
    await userEvent.click(await screen.findByRole("button", { name: "Cancel" }));
    expect(cancel).toHaveBeenCalled();
  });
});

describe("P38: per-card numbers", () => {
  it("shows memory and how busy each card is", () => {
    renderWithProviders(
      <PerCard
        cards={[
          { index: 0, name: "GeForce RTX 5090", vramUsedMib: 20_000, vramTotalMib: 32_000, utilPercent: 80 },
          { index: 1, name: "GeForce RTX 5080", vramUsedMib: 8_000, vramTotalMib: 16_000, utilPercent: null },
        ]}
      />,
    );
    const list = screen.getByRole("list", { name: "Each graphics card" });
    expect(within(list).getByText("Card 1: GeForce RTX 5090")).toBeTruthy();
    expect(within(list).getByText(/80% busy/)).toBeTruthy();
    expect(within(list).getAllByRole("listitem")).toHaveLength(2);
  });
});
