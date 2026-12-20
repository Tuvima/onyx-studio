import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useLocation } from "react-router";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import App from "../../App";
import { decideLanding } from "../launch/firstLaunch";
import { SettingsPage } from "../settings";
import { childPath, folderChoices, parentPath } from "./setupState";

function Where() {
  return <span data-testid="where">{useLocation().pathname}</span>;
}

beforeEach(() => {
  localStorage.clear();
});
afterEach(() => vi.restoreAllMocks());

const drive = (mount: string, free: number, label = "Data") => ({ mount, label, kind: "ssd" as const, totalBytes: 2e12, freeBytes: free, speed: "fast" as const });

describe("simplified setup", () => {
  it("suggests the drive with the most free space and builds folders with its own separators", () => {
    const c = folderChoices([drive("C:\\", 2e11, "Windows"), drive("D:\\", 1.6e12), drive("E:\\", 6e11, "Games")]);
    expect(c[0]).toMatchObject({ path: "D:\\Onyx", recommended: true });
    expect(c.filter((x) => x.recommended)).toHaveLength(1);
    expect(childPath("D:\\Onyx", "models")).toBe("D:\\Onyx\\models");
    expect(childPath("/home/me/Onyx/", "models")).toBe("/home/me/Onyx/models");
  });

  it("running setup again starts from the current folder and the installed engine", async () => {
    expect(parentPath("E:\\LocalAI\\temp\\stuff\\models")).toBe("E:\\LocalAI\\temp\\stuff");
    expect(parentPath("E:\\models")).toBe("E:\\");
    expect(parentPath("/home/me/Onyx/models/")).toBe("/home/me/Onyx");
    vi.spyOn(api, "getInstallStatus").mockResolvedValue({ installed: true, version: "0.8.0", path: "E:\\Mine\\basalt", doctorOk: true });
    vi.spyOn(api, "getLocations").mockResolvedValue({ basalt: "E:\\Mine\\basalt", models: "E:\\Mine\\my-models" } as never);
    const set = vi.spyOn(api, "setLocations").mockResolvedValue({} as never);
    await api.saveSetupStateRaw({ done: true, setup: "done" });
    renderWithProviders(<><Where /><App /></>, "/setup");
    expect(await screen.findByText("E:\\Mine")).toBeTruthy();
    await waitFor(() => expect((screen.getByRole("checkbox", { name: /Install the Basalt engine here/ }) as HTMLInputElement).checked).toBe(false));
    await userEvent.click(screen.getByRole("button", { name: "Next" }));
    await waitFor(() => expect(set).toHaveBeenCalledWith("E:\\Mine\\basalt", "E:\\Mine\\my-models"));
  });

  it("a pick that is already on this PC is used, not downloaded again", async () => {
    vi.spyOn(api, "listLocalModels").mockResolvedValue([{ id: "q", file: "Qwen4-35B-A3B-NVFP4.basalt", path: "E:\\LocalAI\\basalt\\models\\Qwen4-35B-A3B-NVFP4.basalt", size: 34_384_266_513, catalogId: "Qwen4-35B-A3B" }]);
    const start = vi.spyOn(api, "startDownload");
    renderWithProviders(<><Where /><App /></>, "/");
    await screen.findByRole("heading", { name: "Where should Onyx keep things?" });
    await userEvent.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByRole("heading", { name: "Pick your first model" });
    const group = await screen.findByRole("radiogroup", { name: "First model" });
    await waitFor(() => expect(within(group).getAllByRole("radio").length).toBeGreaterThan(0));
    const qwen = within(group).getAllByRole("radio").find((r) => r.textContent?.includes("Qwen4"));
    expect(qwen?.textContent).toContain("On this PC");
    await userEvent.click(qwen as HTMLElement);
    await userEvent.click(await screen.findByRole("button", { name: /^Start chatting with/ }));
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/chat"));
    expect(start).not.toHaveBeenCalled();
    const { usePrefs } = await import("../chat/prefs");
    expect(usePrefs.getState().lastModel).toEqual({ provider: "local", model: "Qwen4-35B-A3B" });
  });

  it("shows on a first launch only, and Skip is remembered", async () => {
    renderWithProviders(<><Where /><App /></>, "/");
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/setup"));
    await userEvent.click(await screen.findByRole("button", { name: "Skip setup" }));
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/models"));
    expect(await decideLanding()).toBeNull();
    const saved = (await api.getSetupStateRaw()) as { done: boolean; setup: string };
    expect(saved).toMatchObject({ done: true, setup: "skipped" });
  });

  it("an install that already finished setup never sees it", async () => {
    await api.saveSetupStateRaw({ done: true, step: 6 });
    renderWithProviders(<><Where /><App /></>, "/");
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/chat"));
  });

  it("'Use them' adopts the Basalt and models it found, without copying", async () => {
    vi.spyOn(api, "scanExisting").mockResolvedValue({
      basalt: [{ dir: "E:\\LocalAI\\basalt", exe: "basalt.exe", via: "home" }],
      modelFolders: [{ folder: "E:\\LocalAI\\basalt\\models", models: [{ id: "E:\\LocalAI\\basalt\\models\\a.basalt", name: "A", files: ["a.basalt"], size: 5e9, catalogId: null }] }],
      incomplete: false,
    });
    const adoptB = vi.spyOn(api, "adoptBasalt").mockResolvedValue({ kind: "adopted", version: "0.8.0", path: "E:\\LocalAI\\basalt" });
    const adoptM = vi.spyOn(api, "adoptModels").mockResolvedValue([]);
    renderWithProviders(<><Where /><App /></>, "/");
    await screen.findByRole("heading", { name: "Where should Onyx keep things?" });
    await userEvent.click(await screen.findByRole("button", { name: "Use them" }));
    await waitFor(() => expect(adoptB).toHaveBeenCalledWith("E:\\LocalAI\\basalt"));
    expect(adoptM).toHaveBeenCalledWith("E:\\LocalAI\\basalt\\models", ["E:\\LocalAI\\basalt\\models\\a.basalt"]);
    expect(await screen.findByText(/Nothing is copied or moved/)).toBeTruthy();
    // The found folder is listed once, in the list (no separate banner above it), with its Undo.
    expect(screen.getAllByText("E:\\LocalAI\\basalt").length).toBe(1);
    expect(screen.queryByText(/Using what you have in/)).toBeNull();
    expect(screen.getByRole("button", { name: "Undo" })).toBeTruthy();
    expect((screen.getByRole("checkbox", { name: /Install the Basalt engine here/ }) as HTMLInputElement).checked).toBe(false);
  });

  it("while it checks what is already on this PC, the main button waits instead of saying Download", async () => {
    let release: (v: never[]) => void = () => {};
    vi.spyOn(api, "listLocalModels").mockImplementation(() => new Promise((r) => { release = r as never; }));
    vi.spyOn(api, "startDownload");
    renderWithProviders(<><Where /><App /></>, "/");
    await screen.findByRole("heading", { name: "Where should Onyx keep things?" });
    await userEvent.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByRole("heading", { name: "Pick your first model" });
    const wait = await screen.findByRole("button", { name: "Checking…" });
    expect((wait as HTMLButtonElement).disabled).toBe(true);
    expect(screen.queryByRole("button", { name: /^Download / })).toBeNull();
    release([]);
    expect(await screen.findByRole("button", { name: /^Download / })).toBeTruthy();
  });

  it("walks the three steps: folder, first model, download in the background", async () => {
    const start = vi.spyOn(api, "startDownload").mockResolvedValue({} as never);
    vi.spyOn(api, "listDrives").mockResolvedValue([drive("D:\\", 1.6e12)]);
    vi.spyOn(api, "listLocalModels").mockResolvedValue([]);
    renderWithProviders(<><Where /><App /></>, "/");
    await screen.findByRole("heading", { name: "Where should Onyx keep things?" });
    expect(await screen.findByText("D:\\Onyx")).toBeTruthy();
    expect(screen.getByText("Recommended")).toBeTruthy();
    expect((screen.getByRole("checkbox", { name: /Install the Basalt engine here/ }) as HTMLInputElement).checked).toBe(true);
    await userEvent.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByRole("heading", { name: "Pick your first model" });
    const group = await screen.findByRole("radiogroup", { name: "First model" });
    await waitFor(() => expect(within(group).getAllByRole("radio").length).toBeGreaterThan(0));
    expect(within(group).getAllByRole("radio").length).toBeLessThanOrEqual(3);
    await userEvent.click(screen.getByRole("button", { name: /^Download / }));
    await waitFor(() => expect(start).toHaveBeenCalled());
    await screen.findByRole("heading", { name: /Downloading/ });
    await userEvent.click(screen.getByRole("button", { name: "Open Onyx Studio" }));
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/models"));
    expect(await decideLanding()).toBeNull();
  });

  it("an unticked engine install is remembered on every way out, so the engine bar waits", async () => {
    vi.spyOn(api, "listDrives").mockResolvedValue([drive("D:\\", 1.6e12)]);
    renderWithProviders(<><Where /><App /></>, "/");
    await screen.findByRole("heading", { name: "Where should Onyx keep things?" });
    await userEvent.click(screen.getByRole("checkbox", { name: /Install the Basalt engine here/ }));
    await userEvent.click(screen.getByRole("button", { name: "Next" }));
    await screen.findByRole("heading", { name: "Pick your first model" });
    await userEvent.click(screen.getByRole("button", { name: "Skip for now" }));
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/models"));
    expect(await api.getSetupStateRaw()).toMatchObject({ done: true, engineLater: true });
  });

  it("Settings › This computer can run setup again", async () => {
    await api.saveSetupStateRaw({ done: true });
    vi.spyOn(api, "getRole").mockResolvedValue("host");
    renderWithProviders(<><Where /><SettingsPage /></>, "/settings?tab=computer");
    await userEvent.click(await screen.findByRole("button", { name: "Run setup again" }));
    expect(screen.getByTestId("where").textContent).toBe("/setup");
  });
});
