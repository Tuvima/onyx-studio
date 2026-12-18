import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const invokeMock = vi.fn();
vi.mock("@tauri-apps/api/core", () => ({ invoke: (...a: unknown[]) => invokeMock(...a) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: vi.fn(async () => () => {}) }));

import { connectProvider, getServerStatus, initTransport, getTransportMode, listChats, setTransportMode } from "./index";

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
});
