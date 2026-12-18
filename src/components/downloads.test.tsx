import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { Route, Routes, useLocation } from "react-router";
import * as api from "../lib/api";
import type { DownloadItem } from "../lib/api";
import { renderWithProviders } from "../test-utils";
import { DownloadToasts, DownloadsIndicator, activeDownloads, overallPercent } from "./Downloads";
import { downloadDetails, formatEta, formatSpeed } from "./format";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return { ...actual, listDownloads: vi.fn(), onDownload: vi.fn(), startServer: vi.fn(), listLocalModels: vi.fn() };
});

const item = (over: Partial<DownloadItem> = {}): DownloadItem => ({
  id: "r/a.basalt",
  modelId: "Qwen4-35B-A3B",
  repo: "r",
  file: "a.basalt",
  parts: [],
  totalSize: 20_100_000_000,
  doneBytes: 12_300_000_000,
  state: "downloading",
  speedBps: 42_500_000,
  etaSecs: 240,
  fileIndex: 2,
  fileCount: 3,
  error: null,
  destDir: "",
  ...over,
});

let push: (d: DownloadItem) => void = () => {};
beforeEach(() => {
  vi.mocked(api.onDownload).mockImplementation(async (h) => {
    push = h;
    return () => {};
  });
  vi.mocked(api.listLocalModels).mockResolvedValue([]);
  vi.mocked(api.startServer).mockResolvedValue({} as never);
});
afterEach(() => vi.clearAllMocks());

function Where() {
  return <span data-testid="where">{useLocation().pathname + useLocation().hash}</span>;
}

describe("download details", () => {
  it("shows downloaded of total, speed, time left and which file", () => {
    expect(downloadDetails(item())).toBe("12.3 of 20.1 GB · 42.5 MB/s · about 4 minutes left · file 2 of 3");
  });
  it("leaves out what is not known yet", () => {
    expect(downloadDetails(item({ speedBps: 0, etaSecs: null, fileCount: 1, doneBytes: 0 }))).toBe("0.0 of 20.1 GB");
    expect(downloadDetails(item({ state: "verifying" }))).toContain("checking the file is complete");
    expect(downloadDetails(item({ state: "paused" }))).toContain("paused");
  });
  it("formats speed and time", () => {
    expect(formatSpeed(120_000_000)).toBe("120 MB/s");
    expect(formatSpeed(0)).toBe("");
    expect(formatEta(30)).toBe("less than a minute");
    expect(formatEta(720)).toBe("about 12 minutes");
    expect(formatEta(4000)).toBe("about 1 h 7 min");
    expect(formatEta(null)).toBeNull();
  });
  it("adds up the active downloads", () => {
    const list = [item({ doneBytes: 50, totalSize: 100 }), item({ id: "b", doneBytes: 0, totalSize: 100, state: "queued" }), item({ id: "c", state: "paused" })];
    expect(activeDownloads(list)).toHaveLength(2);
    expect(overallPercent(activeDownloads(list))).toBe(25);
  });
});

describe("downloads indicator", () => {
  it("appears while something downloads, with count and percent, and opens the downloads on Models", async () => {
    vi.mocked(api.listDownloads).mockResolvedValue([item({ doneBytes: 50, totalSize: 100 }), item({ id: "b", doneBytes: 50, totalSize: 100, state: "queued" })]);
    renderWithProviders(
      <>
        <Where />
        <Routes>
          <Route path="*" element={<DownloadsIndicator />} />
        </Routes>
      </>,
      "/chat",
    );
    const link = await screen.findByRole("link", { name: /2 downloads in progress, 50 percent/ });
    expect(screen.getByText("2 downloads")).toBeTruthy();
    await userEvent.click(link);
    expect(screen.getByTestId("where").textContent).toBe("/models#downloads");
  });

  it("is not there when nothing is downloading", async () => {
    vi.mocked(api.listDownloads).mockResolvedValue([item({ state: "done" }), item({ id: "p", state: "paused" })]);
    renderWithProviders(<DownloadsIndicator />, "/chat");
    await waitFor(() => expect(api.listDownloads).toHaveBeenCalled());
    await new Promise((r) => setTimeout(r, 30));
    expect(screen.queryByRole("link")).toBeNull();
  });

  it("follows progress events from any screen", async () => {
    vi.mocked(api.listDownloads).mockResolvedValue([item({ doneBytes: 25, totalSize: 100 })]);
    renderWithProviders(<DownloadsIndicator />, "/dashboard");
    expect(await screen.findByText("25%")).toBeTruthy();
    act(() => push(item({ doneBytes: 75, totalSize: 100 })));
    expect(await screen.findByText("75%")).toBeTruthy();
  });
});

describe("download finished toast", () => {
  it("says the model is ready, with Start chat that starts it and opens Chat", async () => {
    vi.mocked(api.listDownloads).mockResolvedValue([item()]);
    vi.mocked(api.listLocalModels).mockResolvedValue([{ id: "r/a.basalt", file: "a.basalt", path: "", size: 1, catalogId: "Qwen4-35B-A3B" }]);
    renderWithProviders(
      <>
        <Where />
        <DownloadToasts />
      </>,
      "/models",
    );
    await waitFor(() => expect(api.listDownloads).toHaveBeenCalled());
    await waitFor(() => expect(api.onDownload).toHaveBeenCalled());
    expect(screen.queryByRole("status")).toBeNull(); // nothing yet
    act(() => push(item({ state: "done", doneBytes: 20_100_000_000 })));
    expect(await screen.findByText("Qwen4 (35B) is ready")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Start chat" }));
    await waitFor(() => expect(api.startServer).toHaveBeenCalledWith("r/a.basalt"));
    await waitFor(() => expect(screen.getByTestId("where").textContent).toBe("/chat"));
    expect(screen.queryByText("Qwen4 (35B) is ready")).toBeNull();
  });

  it("does not announce models that were already finished when the app opened", async () => {
    vi.mocked(api.listDownloads).mockResolvedValue([item({ state: "done" })]);
    renderWithProviders(<DownloadToasts />, "/chat");
    await waitFor(() => expect(api.listDownloads).toHaveBeenCalled());
    await new Promise((r) => setTimeout(r, 30));
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("can be dismissed", async () => {
    vi.mocked(api.listDownloads).mockResolvedValue([item()]);
    renderWithProviders(<DownloadToasts />, "/chat");
    await waitFor(() => expect(api.onDownload).toHaveBeenCalled());
    await waitFor(() => expect(api.listDownloads).toHaveBeenCalled());
    await new Promise((r) => setTimeout(r, 20));
    act(() => push(item({ state: "done" })));
    await userEvent.click(await screen.findByRole("button", { name: "Dismiss" }));
    expect(screen.queryByRole("status")).toBeNull();
  });
});
