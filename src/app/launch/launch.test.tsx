import { beforeEach, describe, expect, it, vi } from "vitest";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Route, Routes, useLocation } from "react-router";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import App from "../../App";
import { EngineBanner } from "./EngineBanner";
import { decideLanding, markLaunchDone } from "./firstLaunch";

vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return {
    ...actual,
    getHardwareReport: vi.fn(actual.getHardwareReport),
    getInstallStatus: vi.fn(actual.getInstallStatus),
    installBasalt: vi.fn(actual.installBasalt),
    getRole: vi.fn(actual.getRole),
  };
});

const notInstalled = { installed: false, version: null, path: null, doctorOk: false };

beforeEach(() => {
  localStorage.clear();
  vi.mocked(api.getRole).mockResolvedValue("host");
});

function Where() {
  return <span data-testid="where">{useLocation().pathname}</span>;
}

describe("first launch", () => {
  it("a new host gets the short setup once and is never asked again", async () => {
    renderWithProviders(<><Where /><App /></>, "/");
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/setup"));
    expect(await screen.findByRole("heading", { name: "Where should Onyx keep things?" })).toBeTruthy();
    expect(await decideLanding()).toBeNull(); // already handled, even if the window was closed mid-way
  });

  it("a new client is sent to Connect, and keeps being sent until it has connected", async () => {
    const real = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
    const report = await real.getHardwareReport();
    vi.mocked(api.getHardwareReport).mockResolvedValue({ ...report, role: "client", gpus: [] });
    expect(await decideLanding()).toBe("/connect");
    expect(await decideLanding()).toBe("/connect");
    await markLaunchDone();
    expect(await decideLanding()).toBeNull();
    vi.mocked(api.getHardwareReport).mockImplementation(real.getHardwareReport);
  });

  it("an install that finished the old setup opens normally, on Chat", async () => {
    await api.saveSetupStateRaw({ done: true, step: 6, goals: ["chat"] });
    renderWithProviders(<><Where /><App /></>, "/");
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/chat"));
  });

  it("a failed PC check never blocks the app", async () => {
    vi.mocked(api.getHardwareReport).mockRejectedValueOnce(new Error("no"));
    expect(await decideLanding()).toBeNull();
  });
});

describe("engine banner", () => {
  it("installs the engine by itself on a host, shows progress and details, and goes away when done", async () => {
    let finish: (v: unknown) => void = () => {};
    vi.mocked(api.getInstallStatus).mockResolvedValue(notInstalled);
    vi.mocked(api.installBasalt).mockReturnValue(new Promise((r) => (finish = r)) as never);
    renderWithProviders(<EngineBanner />);
    expect(await screen.findByText(/Getting the AI engine ready/)).toBeTruthy();
    expect(api.installBasalt).toHaveBeenCalledTimes(1);
    await userEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByRole("button", { name: "Hide details" })).toBeTruthy();
    vi.mocked(api.getInstallStatus).mockResolvedValue({ installed: true, version: "0.8.0", path: "x", doctorOk: true });
    await act(async () => finish({ ok: true, checks: [] }));
    await waitFor(() => expect(screen.queryByText(/Getting the AI engine ready/)).toBeNull());
  });

  it("does nothing on a client or when the engine is already installed", async () => {
    vi.mocked(api.installBasalt).mockClear();
    vi.mocked(api.getRole).mockResolvedValue("client");
    vi.mocked(api.getInstallStatus).mockResolvedValue(notInstalled);
    const a = renderWithProviders(<EngineBanner />);
    await new Promise((r) => setTimeout(r, 50));
    expect(api.installBasalt).not.toHaveBeenCalled();
    a.unmount();
    vi.mocked(api.getRole).mockResolvedValue("host");
    vi.mocked(api.getInstallStatus).mockResolvedValue({ installed: true, version: "0.8.0", path: "x", doctorOk: true });
    renderWithProviders(<EngineBanner />);
    await new Promise((r) => setTimeout(r, 50));
    expect(api.installBasalt).not.toHaveBeenCalled();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("shows a plain message and one Try again button when the install fails", async () => {
    vi.mocked(api.getInstallStatus).mockResolvedValue(notInstalled);
    vi.mocked(api.installBasalt).mockRejectedValueOnce({ code: "x", message: "The download was interrupted.", fix: "Try again" });
    renderWithProviders(<EngineBanner />);
    expect(await screen.findByText(/The download was interrupted/)).toBeTruthy();
    vi.mocked(api.installBasalt).mockReturnValue(new Promise(() => {}) as never);
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await waitFor(() => expect(api.installBasalt).toHaveBeenCalledTimes(2));
    expect(await screen.findByText(/Getting the AI engine ready/)).toBeTruthy();
  });

  it("treats a failed health check as an error", async () => {
    vi.mocked(api.getInstallStatus).mockResolvedValue(notInstalled);
    vi.mocked(api.installBasalt).mockResolvedValueOnce({ ok: false, checks: [{ id: "driver", status: "fail", title: "Graphics driver", detail: "is too old", fix: "Update it", fixUrl: null }] } as never);
    renderWithProviders(<EngineBanner />);
    expect(await screen.findByText(/Graphics driver: is too old/)).toBeTruthy();
  });
});

describe("routing", () => {
  it("keeps Connect as a full page", async () => {
    renderWithProviders(
      <Routes>
        <Route path="*" element={<App />} />
      </Routes>,
      "/connect",
    );
    expect(await screen.findByText("Connect to a host PC on your network")).toBeTruthy();
  });
});
