import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import type { Progress, UpdateResult, UpdateState } from "../../lib/api";
import { SettingsPage } from "../settings";
import { DashboardPage } from "./index";

const h = vi.hoisted(() => ({
  state: null as unknown as UpdateState,
  update: vi.fn(),
  rollback: vi.fn(),
  autoCheck: vi.fn(),
  progress: null as null | ((p: Progress) => void),
}));

const ready: UpdateState = {
  applicable: true,
  autoCheck: true,
  current: "0.8.0",
  latest: "0.9.0",
  status: "ready",
  notes: "Faster long chats.",
  notesUrl: "https://github.com/jesdga95/basalt/releases/tag/v0.9.0",
  previous: null,
  lastChecked: null,
  unverified: false,
  startFailed: false,
};

vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return {
    ...actual,
    getBasaltUpdateState: vi.fn(async () => h.state),
    checkBasaltUpdate: vi.fn(async () => h.state),
    updateBasalt: (...a: unknown[]) => h.update(...a),
    rollbackBasalt: () => h.rollback(),
    setBasaltAutoCheck: (on: boolean) => h.autoCheck(on),
    onProgress: vi.fn(async (fn: (p: Progress) => void) => {
      h.progress = fn;
      return () => {};
    }),
  };
});

const ok = (version: string): UpdateResult => ({ ok: true, version, message: `Updated to v${version}.`, details: [] });

beforeEach(() => {
  h.state = ready;
  h.update.mockReset();
  h.rollback.mockReset();
  h.autoCheck.mockReset();
});

describe("Basalt update banner (Dashboard)", () => {
  it("offers a ready update with What's new notes", async () => {
    renderWithProviders(<DashboardPage />, "/dashboard");
    expect(await screen.findByText("A Basalt update is ready: v0.9.0")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Update" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "What's new" }));
    expect(screen.getByText("Faster long chats.")).toBeTruthy();
  });

  it("links to the release page when the release has no notes text", async () => {
    h.state = { ...ready, notes: null };
    renderWithProviders(<DashboardPage />, "/dashboard");
    const link = await screen.findByRole("link", { name: "What's new" });
    expect(link.getAttribute("href")).toBe("https://github.com/jesdga95/basalt/releases/tag/v0.9.0");
  });

  it("shows progress while updating, then the success line", async () => {
    let finish: (r: UpdateResult) => void = () => {};
    h.update.mockImplementation(() => new Promise<UpdateResult>((res) => (finish = res)));
    renderWithProviders(<DashboardPage />, "/dashboard");
    await userEvent.click(await screen.findByRole("button", { name: "Update" }));
    expect(h.update).toHaveBeenCalledWith(false);
    await waitFor(() => expect(h.progress).not.toBeNull());
    act(() => h.progress?.({ job: "update", stage: "download", done: 50, total: 100, message: "Downloading Basalt v0.9.0" }));
    expect(await screen.findByText("Downloading Basalt v0.9.0")).toBeTruthy();
    expect(screen.getByRole("progressbar", { name: "Basalt update" }).getAttribute("aria-valuenow")).toBe("50");
    act(() => h.progress?.({ job: "update", stage: "restart", done: 0, total: 1, message: "Restarting the AI…" }));
    expect(await screen.findByText("Restarting the AI…")).toBeTruthy();
    // other jobs are ignored
    act(() => h.progress?.({ job: "install", stage: "download", done: 1, total: 2, message: "Not ours" }));
    expect(screen.queryByText("Not ours")).toBeNull();
    h.state = { ...ready, current: "0.9.0", status: "up-to-date", previous: "0.8.0" };
    await act(async () => finish(ok("0.9.0")));
    expect(await screen.findByText("Updated to v0.9.0.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Update" })).toBeNull();
  });

  it("keeps the old version on failure, with details and Try again", async () => {
    h.update.mockResolvedValueOnce({
      ok: false,
      version: "0.8.0",
      message: "The update didn't work, so Onyx Studio kept v0.8.0. Your AI is running as before.",
      details: ["never became ready", "log line"],
    } satisfies UpdateResult);
    renderWithProviders(<DashboardPage />, "/dashboard");
    await userEvent.click(await screen.findByRole("button", { name: "Update" }));
    expect(await screen.findByText(/kept v0\.8\.0\. Your AI is running as before\./)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText(/log line/)).toBeTruthy();
    h.update.mockResolvedValueOnce(ok("0.9.0"));
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(await screen.findByText("Updated to v0.9.0.")).toBeTruthy();
    expect(h.update).toHaveBeenCalledTimes(2);
  });

  it("offers a one-click way back when the first start of a new version failed", async () => {
    h.state = { ...ready, current: "0.8.1", status: "up-to-date", previous: "0.8.0", unverified: true, startFailed: true };
    h.rollback.mockResolvedValue({ ok: true, version: "0.8.0", message: "Went back to v0.8.0.", details: [] });
    renderWithProviders(<DashboardPage />, "/dashboard");
    expect(await screen.findByText("The new Basalt didn't start. Go back to v0.8.0?")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Go back to v0.8.0" }));
    expect(h.rollback).toHaveBeenCalled();
    expect(await screen.findByText("Went back to v0.8.0.")).toBeTruthy();
  });

  it("shows nothing on a client, when up to date, or for an untested release", async () => {
    for (const s of [{ ...ready, applicable: false }, { ...ready, status: "up-to-date" as const }, { ...ready, status: "not-tested" as const }]) {
      h.state = s;
      const { unmount } = renderWithProviders(<DashboardPage />, "/dashboard");
      await screen.findByRole("heading", { name: "Dashboard" });
      await new Promise((r) => setTimeout(r, 20));
      expect(screen.queryByText(/A Basalt update is ready/)).toBeNull();
      unmount();
    }
  });
});

describe("Basalt update in Settings", () => {
  it("shows the engine row with a check button on This computer", async () => {
    h.state = { ...ready, status: "up-to-date", latest: "0.8.0" };
    renderWithProviders(<SettingsPage />, "/settings?tab=computer");
    expect(await screen.findByRole("heading", { name: "Basalt engine" })).toBeTruthy();
    expect(await screen.findByText("Basalt v0.8.0 is the latest version we know of.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Check for updates" })).toBeTruthy();
  });

  it("Advanced: turns automatic checks off, goes back, and offers Install anyway for untested releases", async () => {
    h.state = { ...ready, current: "0.9.0", latest: "0.10.0", status: "not-tested", previous: "0.8.0" };
    h.autoCheck.mockResolvedValue({ ...h.state, autoCheck: false });
    h.rollback.mockResolvedValue({ ok: true, version: "0.8.0", message: "Went back to v0.8.0.", details: [] });
    h.update.mockResolvedValue(ok("0.10.0"));
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await userEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    const sw = await screen.findByRole("switch", { name: "Check for Basalt updates automatically" });
    expect(sw.getAttribute("aria-checked")).toBe("true");
    await userEvent.click(sw);
    expect(h.autoCheck).toHaveBeenCalledWith(false);

    expect(screen.getByText("Available, not yet tested with this version of Onyx Studio")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Install anyway" }));
    expect(h.update).toHaveBeenCalledWith(true);

    await userEvent.click(await screen.findByRole("button", { name: "Go back to v0.8.0" }));
    expect(h.rollback).toHaveBeenCalled();
  });

  it("Advanced: shows no update rows on a client", async () => {
    h.state = { ...ready, applicable: false };
    renderWithProviders(<SettingsPage />, "/settings?tab=general");
    await userEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    await screen.findByText("Sharing on your network");
    expect(screen.queryByText("Check for Basalt updates automatically")).toBeNull();
  });
});
