import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import * as api from "../../lib/api";
import { SettingsPage, tabFromParam } from "./index";

describe("Settings navigation", () => {
  it("falls back to General for a missing or unknown tab", () => {
    expect(tabFromParam(null)).toBe("general");
    expect(tabFromParam("nope")).toBe("general");
    expect(tabFromParam("cloud")).toBe("cloud");
  });

  it("opens the tab named in ?tab=", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=cloud");
    expect(await screen.findByRole("heading", { level: 1, name: "Cloud models" })).toBeTruthy();
    expect(screen.getByRole("link", { name: "Cloud models" }).getAttribute("aria-current")).toBe("page");
    expect(await screen.findByRole("heading", { name: "Providers" })).toBeTruthy();
  });

  it("switches tabs with the sub-navigation", async () => {
    renderWithProviders(<SettingsPage />, "/settings");
    await userEvent.click(await screen.findByRole("link", { name: "Engine and folders" }));
    expect(await screen.findByRole("heading", { level: 1, name: "Engine and folders" })).toBeTruthy();
    expect(await screen.findByRole("heading", { name: "Where things are kept" })).toBeTruthy();
  });

  it("lists the sections down the left in three groups, with smaller rows", async () => {
    renderWithProviders(<SettingsPage />, "/settings");
    const nav = within(await screen.findByRole("navigation", { name: "Settings sections" }));
    const group = (name: string) => within(nav.getByRole("group", { name })).getAllByRole("link").map((l) => l.textContent);
    expect(group("This app")).toEqual(["General", "Instructions", "Tools", "Connect an app"]);
    expect(group("Models")).toEqual(["Where models come from", "When it runs", "Cloud models"]);
    expect(group("This computer")).toEqual(["Devices", "Engine and folders"]);
    expect(nav.getByRole("link", { name: "General" }).getAttribute("aria-current")).toBe("page");
  });

  it("every page has its own heading and one-line description, General included", async () => {
    renderWithProviders(<SettingsPage />, "/settings");
    expect(await screen.findByRole("heading", { level: 1, name: "General" })).toBeTruthy();
    expect(screen.getByText("How your AI runs on this PC, and app updates.")).toBeTruthy();
    for (const [id, name] of [["instructions", "Instructions"], ["sources", "Where models come from"], ["power", "When it runs"], ["devices", "Devices"]]) {
      const view = renderWithProviders(<SettingsPage />, `/settings?tab=${id}`);
      expect(await within(view.container).findByRole("heading", { level: 1, name })).toBeTruthy();
      view.unmount();
    }
  });

  it("on a narrow screen the sections are a list you tap into, with a way back", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=cloud");
    const back = await screen.findByRole("link", { name: "Settings" });
    expect(back.getAttribute("href")).toBe("/settings");
    await userEvent.click(back);
    expect(await screen.findByRole("heading", { level: 2, name: "Settings" })).toBeTruthy();
  });
});

describe("General: guard rail", () => {
  it("shows the Simple view first and checks it against this PC", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    expect(await screen.findByText("Conversation length")).toBeTruthy();
    expect(await screen.findByText("Will start, with RAM help")).toBeTruthy();
    expect(screen.getByRole("radio", { name: "Long" }).getAttribute("aria-checked")).toBe("true");
  });

  it("puts the check in one compact row inside the card with small Use recommended and Save buttons", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    const row = within(await screen.findByLabelText("Memory check"));
    expect(row.getByText("Will start, with RAM help")).toBeTruthy();
    expect(row.getByRole("button", { name: "Use recommended settings" }).textContent).toBe("Use recommended");
    expect(row.getByRole("button", { name: "Save settings" }).textContent).toBe("Save");
    expect(row.getByRole("button", { name: "Show details" })).toBeTruthy();
    expect(screen.getByRole("group", { name: "Settings view" })).toBeTruthy();
  });

  it("shows the cautious picks and the reason when little memory is free, until the person chooses by hand", async () => {
    api.setBrowserMemoryAdvice({ freeMib: 2000, applied: true, message: "Only about 2 GB of memory is free right now. So Onyx Studio picked a standard conversation length and Save memory for now." });
    try {
      renderWithProviders(<SettingsPage />, "/settings?tab=general");
      expect(await screen.findByText(/Only about 2 GB of memory is free right now/)).toBeTruthy();
      expect(screen.getByRole("radio", { name: "Standard" }).getAttribute("aria-checked")).toBe("true");
      expect(screen.getByRole("switch", { name: "Save memory" }).getAttribute("aria-checked")).toBe("true");
      // Choosing by hand is kept: the person picks Long again and it stays Long.
      await userEvent.click(screen.getByRole("radio", { name: "Long" }));
      expect(screen.getByRole("radio", { name: "Long" }).getAttribute("aria-checked")).toBe("true");
    } finally {
      api.setBrowserMemoryAdvice(null);
    }
  });

  it("blocks saving when the settings won't run", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await screen.findByText("Will start, with RAM help");
    await userEvent.click(screen.getByRole("radio", { name: "Longest" }));
    expect(await screen.findByText("Won't start with these settings")).toBeTruthy();
    expect((screen.getByRole("button", { name: /Save/ }) as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(screen.getByRole("switch", { name: "Save memory" }));
    expect(await screen.findByText("Will start, with RAM help")).toBeTruthy();
    await waitFor(() => expect((screen.getByRole("button", { name: /Save/ }) as HTMLButtonElement).disabled).toBe(false));
  });

  it("saves the simple settings", async () => {
    const spy = vi.spyOn(api, "saveSettings");
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await screen.findByText("Will start, with RAM help");
    await userEvent.click(screen.getByRole("radio", { name: "Quick" }));
    await userEvent.click(screen.getByRole("button", { name: "Save settings" }));
    await waitFor(() => expect(api.getSettings()).resolves.toMatchObject({ simple: { thinking: "quick" } }));
    spy.mockRestore();
  });

  it("Advanced: saves a preset, deletes it with an undo, and the list survives a reload", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await screen.findByText("Will start, with RAM help");
    await userEvent.click(screen.getByRole("button", { name: "Advanced" }));
    await userEvent.click(await screen.findByRole("button", { name: "Save as preset…" }));
    const dialog = await screen.findByRole("dialog", { name: "Save as preset" });
    const save = within(dialog).getByRole("button", { name: "Save preset" }) as HTMLButtonElement;
    expect(save.disabled).toBe(true);
    await userEvent.type(within(dialog).getByLabelText("Preset name"), "recommended");
    expect(within(dialog).getByText(/already a built-in preset/)).toBeTruthy();
    expect(save.disabled).toBe(true);
    await userEvent.clear(within(dialog).getByLabelText("Preset name"));
    await userEvent.type(within(dialog).getByLabelText("Preset name"), "  Night mode ");
    await userEvent.click(save);
    expect(await screen.findByRole("button", { name: "Night mode" })).toBeTruthy();
    expect((await api.getSettings()).presets.map((p) => p.name)).toEqual(["Night mode"]);

    await userEvent.click(screen.getByRole("button", { name: "Delete preset Night mode" }));
    expect(await screen.findByText("Deleted preset “Night mode”.")).toBeTruthy();
    expect((await api.getSettings()).presets).toEqual([]);
    await userEvent.click(screen.getByRole("button", { name: "Undo" }));
    expect(await screen.findByRole("button", { name: "Night mode" })).toBeTruthy();
    expect((await api.getSettings()).presets.map((p) => p.name)).toEqual(["Night mode"]);

    // Built-in presets have no delete button.
    expect(screen.queryByRole("button", { name: "Delete preset Recommended" })).toBeNull();

    // The undo toast goes away after five seconds.
    await userEvent.click(screen.getByRole("button", { name: "Delete preset Night mode" }));
    expect(await screen.findByText("Deleted preset “Night mode”.")).toBeTruthy();
    await waitFor(() => expect(screen.queryByText("Deleted preset “Night mode”.")).toBeNull(), { timeout: 7000 });
    expect((await api.getSettings()).presets).toEqual([]);
  }, 20000);

  it("Advanced: shows how memory is split, in plain words", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await screen.findByText("Will start, with RAM help");
    expect(screen.queryByTestId("memory-split")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Advanced" }));
    const bar = await screen.findByTestId("memory-split");
    expect(within(bar).getByText(/leaving 4\.0 GB free\. Another 8\.6 GB of the model sits in RAM\./)).toBeTruthy();
    expect(within(bar).getByText("Model on the graphics card 13.0 GB")).toBeTruthy();
    expect(within(bar).getByText("Conversation memory 0.1 GB")).toBeTruthy();
  });

  it("Advanced: shows rows, marks a change and resets it, and shows the Basalt config", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await screen.findByText("Will start, with RAM help");
    await userEvent.click(screen.getByRole("button", { name: "Advanced" }));
    expect(await screen.findByRole("combobox", { name: "Conversation memory format" })).toBeTruthy();
    expect((await screen.findAllByText("Recommended")).length).toBeGreaterThan(3);
    await userEvent.selectOptions(screen.getByLabelText("Conversation memory format"), "fp16");
    const reset = screen.getByRole("button", { name: "Reset Conversation memory format to recommended" });
    expect(reset.textContent).toBe("Changed · Reset");
    await userEvent.click(reset);
    expect(screen.queryByRole("button", { name: /Reset Conversation memory format/ })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Show the Basalt config" }));
    expect(screen.getByLabelText("Basalt config").textContent).toContain('"version": 2');
    await userEvent.click(screen.getByRole("button", { name: "Fastest replies" }));
    await userEvent.click(screen.getByRole("button", { name: "Simple" }));
    expect(screen.getByRole("radio", { name: "Standard" }).getAttribute("aria-checked")).toBe("true");
  });
});

describe("When it runs", () => {
  it("saves a power setting at once", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=power");
    const sw = await screen.findByRole("switch", { name: "Open the window at start" });
    expect(sw.getAttribute("aria-checked")).toBe("false");
    await userEvent.click(sw);
    await waitFor(async () => expect((await api.getPowerSettings()).openWindowAtStart).toBe(true));
    await userEvent.click(screen.getByRole("radio", { name: /Always ready/ }));
    await waitFor(async () => expect((await api.getPowerSettings()).idleMode).toBe("always"));
    expect(screen.queryByLabelText("Free memory after")).toBeNull();
    await userEvent.click(screen.getByRole("radio", { name: /Free memory when idle/ }));
    await userEvent.selectOptions(await screen.findByLabelText("Free memory after"), "60");
    await waitFor(async () => expect((await api.getPowerSettings()).idleMinutes).toBe(60));
  });

  it("saves device hours and days", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=power");
    await userEvent.click(await screen.findByRole("switch", { name: "Only during these hours" }));
    await userEvent.click(screen.getByRole("button", { name: "Sunday" }));
    await waitFor(async () => {
      const h = (await api.getPowerSettings()).deviceHours;
      expect(h.enabled).toBe(true);
      expect(h.days).not.toContain("sun");
    });
  });
});

describe("Cloud models", () => {
  it("takes the key in a password field and never shows it back", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=cloud");
    const spy = vi.spyOn(api, "connectProvider").mockResolvedValue({ id: "anthropic", kind: "anthropic", label: "Anthropic", baseUrl: null, connected: true });
    const row = (await screen.findByText("Anthropic")).closest("div") as HTMLElement;
    await userEvent.click(within(row.parentElement as HTMLElement).getByRole("button", { name: "Connect" }));
    const field = await screen.findByLabelText("API key");
    expect(field.getAttribute("type")).toBe("password");
    await userEvent.type(field, "sk-secret-123");
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Connect" }));
    await waitFor(() => expect(spy).toHaveBeenCalledWith("anthropic", "sk-secret-123", undefined));
    await waitFor(() => expect(screen.queryByLabelText("API key")).toBeNull());
    expect(document.body.textContent).not.toContain("sk-secret-123");
    spy.mockRestore();
  });

  it("shows a connected provider with Disconnect", async () => {
    const list = vi.spyOn(api, "listProviders").mockResolvedValue([{ id: "openai", kind: "openai", label: "OpenAI", baseUrl: null, connected: true }]);
    const off = vi.spyOn(api, "disconnectProvider").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=cloud");
    await userEvent.click(await screen.findByRole("button", { name: "Disconnect OpenAI" }));
    await waitFor(() => expect(off).toHaveBeenCalledWith("openai"));
    expect(screen.getByText("Connected")).toBeTruthy();
    list.mockRestore();
    off.mockRestore();
  });
});

describe("Devices", () => {
  it("turns sharing on, shows the pairing code and the host fingerprint to compare", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    expect((await screen.findByRole("button", { name: "Show a pairing code" })).hasAttribute("disabled")).toBe(true);
    await userEvent.click(screen.getByRole("switch", { name: "Let other devices use this PC" }));
    await waitFor(() => expect((screen.getByRole("button", { name: "Show a pairing code" }) as HTMLButtonElement).disabled).toBe(false));
    await userEvent.click(screen.getByRole("button", { name: "Show a pairing code" }));
    expect(await screen.findByText("482913")).toBeTruthy();
    expect(screen.getByLabelText("Host certificate fingerprint").textContent).toBe("AB12 CD34 EF56 AB12 CD34 EF56 AB12 CD34 EF56 AB12 CD34 EF56 AB12 CD34 EF56 AB12");
    expect(screen.getByText(/Expires in 5:00/)).toBeTruthy();
    // The same code as a QR code for a phone's camera.
    const qr = screen.getByRole("img", { name: /Pairing QR code/ }) as HTMLImageElement;
    expect(qr.src.startsWith("data:image/svg+xml")).toBe(true);
  });

  it("shows no QR code (only the digits) when this PC's network address is unknown", async () => {
    const spy = vi.spyOn(api, "startPairing").mockResolvedValue({ code: "111222", expiresInSecs: 300, fingerprint: "ab".repeat(32), uri: null, qrSvg: null });
    vi.spyOn(api, "getSharing").mockResolvedValue({ enabled: true, port: 47600, devices: 0, allowDevicesCloud: false, restartAi: false });
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    await userEvent.click(await screen.findByRole("button", { name: "Show a pairing code" }));
    expect(await screen.findByText("111222")).toBeTruthy();
    expect(screen.queryByRole("img", { name: /Pairing QR code/ })).toBeNull();
    expect(screen.getByText(/type the 6 digits instead/)).toBeTruthy();
    spy.mockRestore();
    vi.restoreAllMocks();
  });

  it("keeps cloud models off for paired devices until the owner turns the switch on", async () => {
    const base = { enabled: true, port: 47600, devices: 0, restartAi: false };
    const get = vi.spyOn(api, "getSharing").mockResolvedValue({ ...base, allowDevicesCloud: false });
    const spy = vi.spyOn(api, "setDevicesCloud").mockResolvedValue({ ...base, allowDevicesCloud: true });
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    const name = "Let paired devices use my cloud models (paid)";
    const cloud = await screen.findByRole("switch", { name });
    expect(cloud.getAttribute("aria-checked")).toBe("false");
    await waitFor(() => expect((screen.getByRole("switch", { name }) as HTMLButtonElement).disabled).toBe(false));
    await userEvent.click(screen.getByRole("switch", { name }));
    await waitFor(() => expect(spy).toHaveBeenCalledWith(true));
    get.mockRestore();
    spy.mockRestore();
  });

  it("offers to restart the AI when sharing changes while it runs", async () => {
    const spy = vi.spyOn(api, "setSharing").mockResolvedValue({ enabled: true, port: 47600, devices: 0, allowDevicesCloud: false, restartAi: true });
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    await userEvent.click(await screen.findByRole("switch", { name: "Let other devices use this PC" }));
    expect(await screen.findByRole("button", { name: "Restart the AI" })).toBeTruthy();
    spy.mockRestore();
  });

  it("lists paired devices and removes one", async () => {
    const list = vi.spyOn(api, "listDevices").mockResolvedValue([{ id: "d1", name: "Shy's iPhone", createdAt: 1, lastSeen: 0, canManage: false }]);
    const rm = vi.spyOn(api, "removeDevice").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    await userEvent.click(await screen.findByRole("button", { name: "Remove Shy's iPhone" }));
    await waitFor(() => expect(rm).toHaveBeenCalledWith("d1"));
    list.mockRestore();
    rm.mockRestore();
  });
});

describe("Manage this PC (P40)", () => {
  it("shows 'Can manage this PC' off for a device and lets the owner turn it on", async () => {
    const list = vi.spyOn(api, "listDevices").mockResolvedValue([{ id: "d1", name: "Shy's iPhone", createdAt: 1, lastSeen: 0, canManage: false }]);
    const set = vi.spyOn(api, "setDeviceManage").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    const sw = await screen.findByRole("switch", { name: "Shy's iPhone can manage this PC" });
    expect(sw.getAttribute("aria-checked")).toBe("false");
    await userEvent.click(sw);
    await waitFor(() => expect(set).toHaveBeenCalledWith("d1", true));
    list.mockRestore();
    set.mockRestore();
  });

  it("says plainly when server mode is this PC's host, and changes nothing from this window", async () => {
    const elsewhere = vi.spyOn(api, "getHostElsewhere").mockResolvedValue(true);
    const list = vi.spyOn(api, "listDevices").mockResolvedValue([{ id: "d1", name: "Shy's iPhone", createdAt: 1, lastSeen: 0, canManage: false }]);
    const rm = vi.spyOn(api, "removeDevice").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    expect(await screen.findByText(/already running in server mode on this PC/)).toBeTruthy();
    const share = screen.getByRole("switch", { name: "Let other devices use this PC" }) as HTMLButtonElement;
    expect(share.disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Show a pairing code" }) as HTMLButtonElement).disabled).toBe(true);
    const remove = (await screen.findByRole("button", { name: "Remove Shy's iPhone" })) as HTMLButtonElement;
    expect(remove.disabled).toBe(true);
    expect((screen.getByRole("switch", { name: "Shy's iPhone can manage this PC" }) as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(remove);
    expect(rm).not.toHaveBeenCalled();
    elsewhere.mockRestore();
    list.mockRestore();
    rm.mockRestore();
  });

  it("shows no server-mode notice when this window is the host", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=devices");
    await screen.findByRole("switch", { name: "Let other devices use this PC" });
    expect(screen.queryByText(/already running in server mode/)).toBeNull();
  });

  it("offers the sign-in-without-a-window and onyx-command switches in Advanced", async () => {
    const auto = vi.spyOn(api, "setServerAutostart").mockResolvedValue({ supported: true, enabled: true, note: null });
    const cmd = vi.spyOn(api, "setOnyxCommand").mockResolvedValue({ supported: true, enabled: true, note: null });
    renderWithProviders(<SettingsPage />, "/settings");
    await userEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    const a = await screen.findByRole("switch", { name: "Start at sign-in without a window" });
    expect(a.getAttribute("aria-checked")).toBe("false");
    await userEvent.click(a);
    await waitFor(() => expect(auto).toHaveBeenCalledWith(true));
    await userEvent.click(await screen.findByRole("switch", { name: "Add the onyx command" }));
    await waitFor(() => expect(cmd).toHaveBeenCalledWith(true));
    auto.mockRestore();
    cmd.mockRestore();
  });
});

describe("Model sources", () => {
  it("checks a link and notes GGUF models can't run", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=sources");
    await userEvent.type(await screen.findByLabelText(/Paste a Hugging Face model page/), "https://huggingface.co/someone/model-GGUF");
    await userEvent.click(screen.getByRole("button", { name: "Check link" }));
    expect(await screen.findByText(/made for other apps like LM Studio/)).toBeTruthy();
  });

  it("finds Basalt files for a good link", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=sources");
    await userEvent.type(await screen.findByLabelText(/Paste a Hugging Face model page/), "https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt");
    await userEvent.click(screen.getByRole("button", { name: "Check link" }));
    expect(await screen.findByText("Found Basalt models in this repository")).toBeTruthy();
    expect(screen.getByText("Already on this PC")).toBeTruthy();
  });

  it("turns a source off and saves it", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=sources");
    await userEvent.click(await screen.findByRole("switch", { name: "Hugging Face community" }));
    await waitFor(async () => expect((await api.getSources()).community).toBe(false));
  });

  it("keeps the Hugging Face token in a password field and clears it after saving", async () => {
    const spy = vi.spyOn(api, "setHfToken").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=sources");
    const field = (await screen.findByLabelText("Access token (read only)")) as HTMLInputElement;
    expect(field.type).toBe("password");
    await userEvent.type(field, "hf_abc");
    await userEvent.click(screen.getByRole("button", { name: "Save token" }));
    await waitFor(() => expect(spy).toHaveBeenCalledWith("hf_abc"));
    await waitFor(() => expect(field.value).toBe(""));
    expect(await screen.findByText(/Connected · stored in/)).toBeTruthy();
    spy.mockRestore();
  });
});

describe("This computer", () => {
  it("shows the role and the three locations, and moves the models folder", async () => {
    const move = vi.spyOn(api, "moveModelsFolder").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    expect(await screen.findByText("Host")).toBeTruthy();
    expect(await screen.findByText("E:\\Onyx Studio Models")).toBeTruthy();
    expect(screen.getByText("Basalt (the AI engine)")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Move models folder" }));
    const dialog = await screen.findByRole("dialog", { name: "Move your models" });
    const go = within(dialog).getByRole("button", { name: "Move models" }) as HTMLButtonElement;
    expect(go.disabled).toBe(true);
    await userEvent.type(within(dialog).getByLabelText("New folder"), "D:\\Models");
    await userEvent.click(go);
    await waitFor(() => expect(move).toHaveBeenCalledWith("D:\\Models"));
    expect(await within(dialog).findByText("Your models are in their new folder.")).toBeTruthy();
    move.mockRestore();
  });

  it("cancels a move in progress and says the models stayed where they were", async () => {
    let fail: (e: unknown) => void = () => {};
    const move = vi.spyOn(api, "moveModelsFolder").mockImplementation(() => new Promise<void>((_, reject) => (fail = reject)));
    const cancel = vi.spyOn(api, "cancelMoveModels").mockResolvedValue();
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    await userEvent.click(await screen.findByRole("button", { name: "Move models folder" }));
    const dialog = await screen.findByRole("dialog", { name: "Move your models" });
    await userEvent.type(within(dialog).getByLabelText("New folder"), "D:\\Models");
    await userEvent.click(within(dialog).getByRole("button", { name: "Move models" }));
    await waitFor(() => expect(move).toHaveBeenCalled());
    await userEvent.click(await within(dialog).findByRole("button", { name: "Cancel the move" }));
    expect(cancel).toHaveBeenCalled();
    fail({ code: "cancelled", message: "Cancelled.", fix: null });
    expect(await within(dialog).findByText(/Move cancelled\. Your models are still in/)).toBeTruthy();
    expect(within(dialog).queryByRole("alert")).toBeNull();
    move.mockRestore();
    cancel.mockRestore();
  });

  it("changes the engine folder (keeping the models folder) and says it will be set up again", async () => {
    const set = vi.spyOn(api, "setLocations");
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    await userEvent.click(await screen.findByRole("button", { name: "Change engine folder" }));
    const dialog = await screen.findByRole("dialog", { name: "Change the engine folder" });
    expect(within(dialog).getByText(/set the AI engine up again/)).toBeTruthy();
    await userEvent.type(within(dialog).getByLabelText("New folder"), "D:\\Engine");
    await userEvent.click(within(dialog).getByRole("button", { name: "Use this folder" }));
    await waitFor(() => expect(set).toHaveBeenCalledWith("D:\\Engine", "E:\\Onyx Studio Models"));
    expect(await within(dialog).findByText(/The engine is being set up/)).toBeTruthy();
    set.mockRestore();
  });

  it("shows recent log lines", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    await userEvent.click(await screen.findByRole("button", { name: "Show recent lines" }));
    expect(await screen.findByRole("dialog", { name: "Logs" })).toBeTruthy();
  });
});

describe("General: links (P28)", () => {
  it("lists the sites that open without asking and forgets them on request", async () => {
    await api.clearTrustedSites();
    await api.trustSite("huggingface.co");
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    const card = await screen.findByLabelText("Links");
    expect(within(card).getByText(/Opens without asking: huggingface\.co/)).toBeTruthy();
    await userEvent.click(within(card).getByRole("button", { name: "Ask me again for every site" }));
    expect(within(card).getByText("Every site asks first.")).toBeTruthy();
    expect(api.getTrustedSites()).toEqual([]);
  });
});
