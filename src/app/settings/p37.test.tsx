import { afterEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import * as api from "../../lib/api";
import type { CleanupItem, LocalModel, RouterSettings } from "../../lib/api";
import { plannerIds, routerAliases, routerStatusOf } from "../../components/routerModels";
import { SettingsPage } from "./index";

afterEach(() => vi.restoreAllMocks());

const rows: CleanupItem[] = [
  { id: "model:Old-Basalt/Old.basalt", kind: "unused-model", title: "Old model", detail: "Not used for 41 days · 6.1 GB", size: 6_100_000_000, lastUsed: 1_760_000_000, confirm: "This permanently deletes Old model (6.1 GB) from E:/Models/Old-Basalt/Old.basalt. You can download it again later." },
  { id: "basalt:0.7.0", kind: "old-basalt", title: "Basalt 0.7.0", detail: "An older version of the engine · 2.3 GB", size: 2_300_000_000, lastUsed: null, confirm: "This deletes the old Basalt 0.7.0 folder (2.3 GB). The version you use and the one kept for “Go back” stay." },
];

describe("P37: Free up space", () => {
  it("lists what can go with sizes and last-used dates, and removes a row only after a confirm that says what is deleted", async () => {
    vi.spyOn(api, "listCleanup").mockResolvedValue(rows);
    const remove = vi.spyOn(api, "removeCleanup").mockResolvedValue(6_100_000_000);
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    const list = await screen.findByRole("list", { name: "Things you can remove" });
    expect(screen.getByText(/You could free up to 8\.\d GB/)).toBeTruthy();
    const old = within(list).getByText("Old model").closest("li") as HTMLElement;
    expect(within(old).getByText(/Not used for 41 days/)).toBeTruthy();
    expect(within(old).getByText(/Last used .*2025/)).toBeTruthy();

    await userEvent.click(within(old).getByRole("button", { name: "Remove Old model" }));
    const dialog = await screen.findByRole("dialog", { name: "Remove Old model?" });
    expect(within(dialog).getByText(/permanently deletes Old model \(6\.1 GB\) from E:\/Models\/Old-Basalt\/Old\.basalt/)).toBeTruthy();
    expect(remove).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Keep it" }));
    expect(remove).not.toHaveBeenCalled();

    await userEvent.click(within(old).getByRole("button", { name: "Remove Old model" }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Remove" }));
    await waitFor(() => expect(remove).toHaveBeenCalledWith("model:Old-Basalt/Old.basalt", true));
    expect(await screen.findByText(/Freed 6\.1 GB/)).toBeTruthy();
  });

  it("says when there is nothing to clean up", async () => {
    vi.spyOn(api, "listCleanup").mockResolvedValue([]);
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    expect(await screen.findByText("Nothing to clean up right now.")).toBeTruthy();
  });
});

const two: LocalModel[] = [
  { id: "Qwen4-35B-A3B-Basalt/Qwen4-35B-A3B-NVFP4.basalt", file: "Qwen4-35B-A3B-NVFP4.basalt", path: "p1", size: 34e9, catalogId: "Qwen4-35B-A3B" },
  { id: "Gemma-4-12B-Basalt/Gemma-4-12B-NVFP4.basalt", file: "Gemma-4-12B-NVFP4.basalt", path: "p2", size: 9e9, catalogId: "Gemma-4-12B" },
];

describe("P39: keep more than one model ready", () => {
  it("lets you pick models and says which fit together and which one sleeps", async () => {
    vi.spyOn(api, "listLocalModels").mockResolvedValue(two);
    const save = vi.spyOn(api, "saveRouter");
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await userEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    await screen.findByRole("switch", { name: "Keep more than one model ready" });
    // the default is one model: nothing is switched on until two are picked
    await userEvent.click(await screen.findByRole("checkbox", { name: /Qwen4/ }));
    await waitFor(() => expect(save).toHaveBeenCalledWith(false, ["Qwen4-35B-A3B-Basalt/Qwen4-35B-A3B-NVFP4.basalt"]));
    await userEvent.click(screen.getByRole("checkbox", { name: /Gemma/ }));
    await waitFor(() => expect(save).toHaveBeenLastCalledWith(false, [two[0].id, two[1].id]));
    const verdict = await screen.findByText("They don't all fit together");
    const box = verdict.closest("div") as HTMLElement;
    expect(within(box).getByText(/never share a graphics card/)).toBeTruthy();
    expect(within(box).getByText(/sleeps on the drive and loads when you pick it/)).toBeTruthy();
    await userEvent.click(screen.getByRole("switch", { name: "Keep more than one model ready" }));
    await waitFor(() => expect(save).toHaveBeenLastCalledWith(true, [two[0].id, two[1].id]));
  });
});

describe("P39: the model picker knows which models are kept ready", () => {
  const router: RouterSettings = {
    enabled: true,
    models: [two[0].id, two[1].id],
    plan: {
      fitsTogether: false,
      ready: [{ id: "Qwen4-35B-A3B", name: "Qwen4", alias: "qwen4", gpu: 0 }],
      sleeping: [
        { id: "Gemma-4-12B", name: "Gemma 4", alias: "gemma-4", why: "x", parkedInRam: false, canRun: true },
        { id: "Huge", name: "Huge", alias: "huge", why: "x", parkedInRam: false, canRun: false },
      ],
      maxLoaded: 1,
      parkMib: 0,
      message: "m",
    },
  };
  it("maps a local model to its router name, ready or sleeping, only while the AI is up", () => {
    expect(plannerIds(two[0])).toEqual(["Qwen4-35B-A3B", "Qwen4-35B-A3B-NVFP4"]);
    expect(routerStatusOf(router, two[0], true)).toEqual({ alias: "qwen4", ready: true });
    expect(routerStatusOf(router, two[1], true)).toEqual({ alias: "gemma-4", ready: false });
    expect(routerStatusOf(router, two[1], false)).toBeNull();
    expect(routerStatusOf({ ...router, enabled: false }, two[0], true)).toBeNull();
    expect(routerStatusOf(router, { id: "other", catalogId: null, file: "o.basalt" }, true)).toBeNull();
    expect(routerAliases(router)).toEqual(["qwen4", "gemma-4"]);
    expect(routerAliases(undefined)).toEqual([]);
  });
});
