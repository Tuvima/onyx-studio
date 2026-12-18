import { beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Route, Routes } from "react-router";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { SetupRoute } from "./index";
import { ConnectRoute } from "../connect";
import { getSetupState, saveSetupState, driveNote, bestDrive } from "./setupApi";

vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return { ...actual, getHardwareReport: vi.fn(actual.getHardwareReport) };
});

function wizard() {
  return renderWithProviders(
    <Routes>
      <Route path="/setup" element={<SetupRoute />} />
      <Route path="/connect" element={<ConnectRoute />} />
      <Route path="/chat" element={<div>chat screen</div>} />
    </Routes>,
    "/setup",
  );
}

beforeEach(() => {
  localStorage.clear();
});

describe("setup wizard", () => {
  it("walks welcome, check, locations, goals and model", async () => {
    wizard();
    await userEvent.click(await screen.findByRole("button", { name: "Get started" }));
    expect(await screen.findByText("Your PC can run AI models")).toBeTruthy();
    expect(screen.getByText("Host")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Re-check" })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByText("Where should things go?")).toBeTruthy();
    expect(await screen.findByRole("radio", { name: /Data/ })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByText("What would you like to do?")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: /Understand pictures/ }));
    await userEvent.click(await screen.findByRole("button", { name: "Continue" }));
    expect(await screen.findByRole("button", { name: "Download and set up" })).toBeTruthy();
    expect((await getSetupState()).goals).toContain("pictures");
    expect((await getSetupState()).step).toBe(5);
  });

  it("saves the models folder and the Start with Windows choice", async () => {
    await saveSetupState({ step: 3 });
    wizard();
    expect(await screen.findByText("Where should things go?")).toBeTruthy();
    expect(await screen.findByText("E:\\Onyx Studio Models")).toBeTruthy();
    await userEvent.click(screen.getByRole("switch", { name: /Start Onyx Studio with Windows/ }));
    await userEvent.click(screen.getByRole("button", { name: "Continue" }));
    await waitFor(async () => expect((await getSetupState()).step).toBe(4));
    const s = await getSetupState();
    expect(s.startWithOs).toBe(false);
    expect(s.locations?.models).toBe("E:\\Onyx Studio Models");
  });

  it("resumes at the step it was closed on", async () => {
    await saveSetupState({ step: 4, goals: ["chat", "video"] });
    wizard();
    expect(await screen.findByText("What would you like to do?")).toBeTruthy();
    expect(screen.getByRole("button", { name: /Understand videos/ }).getAttribute("aria-pressed")).toBe("true");
  });

  it("sends a client to the Connect screen instead of steps 3 to 6", async () => {
    const real = await vi.importActual<typeof import("../../lib/api")>("../../lib/api");
    const report = await real.getHardwareReport();
    vi.mocked(api.getHardwareReport).mockResolvedValue({ ...report, role: "client", gpus: [], os: { ...report.os, family: "macos", name: "macOS" }, roleReason: "No RTX 50-series card." });
    await saveSetupState({ step: 2 });
    wizard();
    expect(await screen.findByText("This Mac can't run AI models, but it can use them")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Continue" }));
    expect(await screen.findByText("Connect to a host PC on your network")).toBeTruthy();
    expect(screen.queryByText("Where should things go?")).toBeNull();
  });
});

describe("connect screen", () => {
  it("pairs with the found host using a pasted 6-digit code", async () => {
    renderWithProviders(<ConnectRoute />, "/connect");
    expect(await screen.findByText("Desktop PC")).toBeTruthy();
    const connect = screen.getByRole("button", { name: "Connect" });
    expect((connect as HTMLButtonElement).disabled).toBe(true);
    await userEvent.click(screen.getByLabelText("Digit 1"));
    await userEvent.paste("482913");
    expect((connect as HTMLButtonElement).disabled).toBe(false);
    await userEvent.click(connect);
    expect(await screen.findByText("Connected")).toBeTruthy();
    await api.forgetHost();
  });

  it("adds a cloud key with a masked field", async () => {
    renderWithProviders(<ConnectRoute />, "/connect");
    await userEvent.click(await screen.findByRole("button", { name: "Anthropic" }));
    const field = screen.getByLabelText("API key");
    expect(field.getAttribute("type")).toBe("password");
    await userEvent.type(field, "sk-test");
    await userEvent.click(within(screen.getByRole("dialog")).getByRole("button", { name: "Connect" }));
    await waitFor(() => expect(screen.queryByLabelText("API key")).toBeNull());
    expect(await screen.findByText("Connected")).toBeTruthy();
  });
});

describe("drive notes", () => {
  const GB = 1024 ** 3;
  const d = (over: Partial<import("../../lib/api").DriveInfo>) => ({ mount: "E:\\", label: "", kind: "nvme" as const, totalBytes: 2000 * GB, freeBytes: 1600 * GB, speed: "fastest" as const, ...over });
  it("warns on slow drives and small ones, and blocks one that is too full", () => {
    expect(driveNote(d({}), 34 * GB).tone).toBe("ok");
    expect(driveNote(d({ kind: "hdd", speed: "slow" }), 34 * GB).tone).toBe("warn");
    expect(driveNote(d({ freeBytes: 182 * GB }), 34 * GB).text).toMatch(/about 5 models/);
    expect(driveNote(d({ freeBytes: 10 * GB }), 34 * GB).tone).toBe("error");
  });
  it("prefers the fastest, roomiest drive", () => {
    expect(bestDrive([d({ mount: "C:\\", freeBytes: 100 * GB }), d({ mount: "D:\\", speed: "slow", freeBytes: 3000 * GB }), d({})])?.mount).toBe("E:\\");
  });
});
