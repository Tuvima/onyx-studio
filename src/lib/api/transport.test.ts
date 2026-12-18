import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invokeMock(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import { answerToolCall, getPendingToolCalls, connectProvider, getToolSettings, saveToolSettings, getServerStatus, initTransport, getTransportMode, listChats, setTransportMode } from "./index";

describe("client transport switch", () => {
  beforeEach(() => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockReset();
    setTransportMode("local");
  });
  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    setTransportMode("local");
  });

  it("runs commands locally on a host", async () => {
    invokeMock.mockResolvedValue([]);
    await listChats();
    expect(invokeMock).toHaveBeenCalledWith("list_chats", undefined);
  });

  it("sends commands to the paired host when this device is a client", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "get_role") return "client";
      if (cmd === "get_paired_host") return { address: "10.0.0.2:47600", fingerprint: "ab", hostName: "PC", deviceName: "Phone" };
      return null;
    });
    expect(await initTransport()).toBe("remote");
    expect(invokeMock).toHaveBeenCalledWith("remote_events", { enabled: true });
    invokeMock.mockClear();
    await getServerStatus();
    expect(invokeMock).toHaveBeenCalledWith("remote_call", { command: "get_server_status", args: null });
  });

  it("keeps device commands local and refuses cloud keys on a client", async () => {
    setTransportMode("remote");
    invokeMock.mockResolvedValue(null);
    await expect(connectProvider("openai", "sk-x")).rejects.toMatchObject({ code: "host-only" });
    expect(invokeMock).not.toHaveBeenCalled();
    const { getPairedHost } = await import("./index");
    await getPairedHost();
    expect(invokeMock).toHaveBeenCalledWith("get_paired_host", undefined);
  });

  it("keeps the trusted link sites on this device when it is a client", async () => {
    setTransportMode("remote");
    invokeMock.mockResolvedValue(["huggingface.co"]);
    const { loadTrustedSites, trustSite, clearTrustedSites } = await import("./index");
    await loadTrustedSites();
    await trustSite("huggingface.co");
    await clearTrustedSites();
    expect(invokeMock.mock.calls.map((c) => c[0])).toEqual(["get_trusted_link_sites", "add_trusted_link_site", "reset_trusted_link_sites"]);
  });

  it("pairs from a scanned code on this device, never through a host", async () => {
    setTransportMode("remote");
    invokeMock.mockResolvedValue({ address: "10.0.0.2:47600", fingerprint: "ab", hostName: "PC", deviceName: "Phone" });
    const { pairWithQr } = await import("./index");
    await pairWithQr("onyx://pair?host=10.0.0.2&port=47600&fp=" + "ab".repeat(32) + "&code=123456", "Phone");
    expect(invokeMock.mock.calls[0][0]).toBe("pair_with_qr");
    expect(invokeMock.mock.calls.some((c) => c[0] === "remote_call")).toBe(false);
  });

  it("stays local without a paired host", async () => {
    invokeMock.mockImplementation(async (cmd: string) => (cmd === "get_role" ? "client" : null));
    expect(await initTransport()).toBe("local");
    expect(getTransportMode()).toBe("local");
    expect(invokeMock).toHaveBeenCalledWith("remote_events", { enabled: false });
  });

  it("P33: a phone answers the tool card and reads tool settings through the PC; folders are never changed from it", async () => {
    setTransportMode("remote");
    invokeMock.mockResolvedValue(null);
    await answerToolCall("c1", "k1", "once");
    expect(invokeMock).toHaveBeenCalledWith("remote_call", { command: "answer_tool_call", args: { chatId: "c1", callId: "k1", decision: "once" } });
    await getToolSettings();
    expect(invokeMock).toHaveBeenCalledWith("remote_call", { command: "get_tool_settings", args: null });
    // a reopened phone asks the PC which cards are still waiting
    await getPendingToolCalls("c1");
    expect(invokeMock).toHaveBeenCalledWith("remote_call", { command: "pending_tool_calls", args: { chatId: "c1" } });
    invokeMock.mockClear();
    await saveToolSettings({ readFile: true, listFolder: false, calculator: false, currentTime: false, runPython: false, makePicture: false, imageProvider: "", imageModel: "", folders: ["C:\\x"] });
    expect(invokeMock.mock.calls.some((c) => c[0] === "remote_call")).toBe(false);
    expect(invokeMock.mock.calls[0][0]).toBe("save_tool_settings");
  });
});

describe("P40: managing the host from a client", () => {
  beforeEach(() => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    invokeMock.mockReset();
  });
  afterEach(() => {
    delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
    setTransportMode("local");
  });

  it("sends the owner-only actions to the host from a client, and runs them here on a host", async () => {
    const api = await import("./index");
    invokeMock.mockResolvedValue(null);
    setTransportMode("remote");
    await api.checkBasaltUpdate();
    await api.updateBasalt(false);
    await api.rollbackBasalt();
    await api.listDevices();
    await api.removeDevice("d1");
    await api.startBench("me");
    await api.cancelBench();
    expect(invokeMock.mock.calls.map((c) => [c[0], c[1].command])).toEqual(
      ["check_basalt_update", "update_basalt", "rollback_basalt", "list_devices", "remove_device", "start_bench", "cancel_bench"].map((c) => ["remote_call", c]),
    );
    // marks, sharing and this device's own update state never go to the host
    invokeMock.mockClear();
    await api.getBasaltUpdateState();
    await api.setDeviceManage("d1", true);
    expect(invokeMock.mock.calls.map((c) => c[0])).toEqual(["get_basalt_update_state", "set_device_manage"]);
    // on a host they run here
    invokeMock.mockClear();
    setTransportMode("local");
    await api.listDevices();
    expect(invokeMock).toHaveBeenCalledWith("list_devices", undefined);
  });

  it("every owner-only action is reachable from a client", async () => {
    const api = await import("./index");
    setTransportMode("remote");
    for (const c of api.MANAGE_REMOTELY) expect(api.runsOnThisDevice(c)).toBe(false);
    expect(api.runsOnThisDevice("get_paired_host")).toBe(true);
  });

  it("turns the host's refusal into a plain message, and leaves other errors alone", async () => {
    const api = await import("./index");
    setTransportMode("remote");
    invokeMock.mockRejectedValueOnce({ code: "manage-refused", message: "This PC's owner hasn't allowed this device to manage it.", fix: "x" });
    await expect(api.listDevices()).rejects.toEqual({ code: "manage-refused", message: "Ask the owner to turn on 'Can manage this PC' for this device on the PC." });
    const other = { code: "boom", message: "No." };
    invokeMock.mockRejectedValueOnce(other);
    await expect(api.listDevices()).rejects.toBe(other);
  });
});
