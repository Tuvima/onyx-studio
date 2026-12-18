import { beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import { getServerStatus, getSpeedHistory, startServer, stopServer } from "../../lib/api";
import * as api from "../../lib/api";
import { useStreamStore } from "../chat/streamStore";
import type { Metrics } from "../../lib/api";
import { DashboardPage } from "./index";

// Fixture metrics: the dashboard reads these instead of the live Basalt numbers.
const { fixture } = vi.hoisted(() => ({
  fixture: {
    tokSLast: 202.7,
    ttftS: 0.13,
    draftsAcceptRate: 216 / 349,
    vramUsedMib: 15125,
    vramTotalMib: 16303,
    expertsOnGpu: 5343,
    expertsTotal: 10240,
    expertsSpilled: 4897,
    contextUsed: 403,
    contextCapacity: 131072,
    state: "idle",
  } satisfies Metrics,
}));

vi.mock("../../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/api")>();
  return { ...actual, getMetrics: vi.fn(async () => fixture) };
});

describe("dashboard (browser preview API)", () => {
  beforeEach(async () => {
    await startServer();
  });

  it("renders live numbers from the metrics fixture", async () => {
    renderWithProviders(<DashboardPage />, "/dashboard");
    expect(await screen.findByText("203")).toBeTruthy();
    expect(screen.getByText("tokens/s")).toBeTruthy();
    expect(screen.getByText("About 150 words a second")).toBeTruthy();
    expect(screen.getByText("62%")).toBeTruthy();
    expect(screen.getByText("of its guesses were kept")).toBeTruthy();
    expect(screen.getByText(/<1%/)).toBeTruthy();
    expect(screen.getByText("403 of 131,072 tokens")).toBeTruthy();
    expect(screen.getByText("Where the model's 10,240 experts are")).toBeTruthy();
    expect(screen.getByText("5,343 · 52%")).toBeTruthy();
    expect(screen.getByText("4,897 · 48%")).toBeTruthy();
  });

  it("shows the address other apps can use, with a copy button", async () => {
    renderWithProviders(<DashboardPage />, "/dashboard");
    expect(await screen.findByText("http://127.0.0.1:8080/v1")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Copy curl example" })).toBeTruthy();
  });

  it("stops the AI from the header and shows the stopped state", async () => {
    renderWithProviders(<DashboardPage />, "/dashboard");
    await userEvent.click(await screen.findByRole("button", { name: "Free the graphics card" }));
    await waitFor(async () => expect((await getServerStatus()).state).toBe("stopped"));
    expect(await screen.findByRole("button", { name: "Start the AI" })).toBeTruthy();
    expect(screen.queryByText("tokens/s")).toBeNull();
    expect(screen.getByText("Your AI isn't running")).toBeTruthy();
  });

  it("offers Start and hides live numbers when the AI is stopped", async () => {
    await stopServer();
    renderWithProviders(<DashboardPage />, "/dashboard");
    expect(await screen.findByRole("button", { name: "Start the AI" })).toBeTruthy();
    expect(screen.queryByText("tokens/s")).toBeNull();
  });

  it("tests the speed, shows tokens/s and words a second, and lists the last results", async () => {
    renderWithProviders(<DashboardPage />, "/dashboard");
    const button = (await screen.findByRole("button", { name: "Test my speed" })) as HTMLButtonElement;
    await waitFor(() => expect(button.disabled).toBe(false));
    await userEvent.click(button);
    const status = await screen.findByRole("status");
    expect(status.textContent).toContain("203");
    expect(status.textContent).toContain("About 150 words a second");
    const list = await screen.findByRole("list", { name: "Last speed tests" });
    expect(list.textContent).toContain("Recommended");
    expect((await getSpeedHistory()).length).toBeGreaterThan(0);
  });

  it("disables the speed test with a reason while a reply is streaming", async () => {
    renderWithProviders(<DashboardPage />, "/dashboard");
    const button = (await screen.findByRole("button", { name: "Test my speed" })) as HTMLButtonElement;
    await waitFor(() => expect(button.disabled).toBe(false));
    useStreamStore.getState().begin("chat-1");
    await waitFor(() => expect(button.disabled).toBe(true));
    expect(screen.getByText("Wait for the reply that is being written to finish.")).toBeTruthy();
    useStreamStore.getState().finish("chat-1");
    await waitFor(() => expect(button.disabled).toBe(false));
  });

  it("disables the speed test with a reason, and never calls it, when the AI isn't running", async () => {
    await stopServer();
    const spy = vi.spyOn(api, "runSpeedTest");
    renderWithProviders(<DashboardPage />, "/dashboard");
    await screen.findByRole("button", { name: "Start the AI" });
    const button = screen.getByRole("button", { name: "Test my speed" }) as HTMLButtonElement;
    expect(button.disabled).toBe(true);
    expect(screen.getByText("Start your AI first, then test its speed.")).toBeTruthy();
    await userEvent.click(button);
    expect(spy).not.toHaveBeenCalled();
    spy.mockRestore();
  });
});
