import { beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../lib/api";
import { useStreamStore } from "../app/chat/streamStore";
import { useUpdateStore } from "../lib/updates";
import { renderWithProviders } from "../test-utils";
import { UpdateNotice } from "./UpdateNotice";
import { UpdatesCard } from "../app/settings/UpdatesCard";

vi.mock("../lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../lib/api")>();
  return {
    ...actual,
    checkForUpdate: vi.fn(),
    downloadUpdate: vi.fn(),
    restartToUpdate: vi.fn(),
    openReleasePage: vi.fn(),
    listDownloads: vi.fn(),
    getUpdateSettings: vi.fn(),
    saveUpdateSettings: vi.fn(),
  };
});

const available = { status: "available", version: "0.2.0", notes: "Faster starts.", canInstall: true, message: null } as const;

beforeEach(() => {
  vi.resetAllMocks();
  useUpdateStore.getState().reset();
  useStreamStore.setState({ streams: {} });
  vi.mocked(api.getUpdateSettings).mockResolvedValue({ autoCheck: true });
  vi.mocked(api.listDownloads).mockResolvedValue([]);
  vi.mocked(api.downloadUpdate).mockResolvedValue();
  vi.mocked(api.restartToUpdate).mockResolvedValue();
  vi.mocked(api.saveUpdateSettings).mockResolvedValue();
});

describe("update notice", () => {
  it("shows nothing when there is no update, and stays quiet when updates are not set up", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue({ status: "notSetUp", version: null, notes: null, canInstall: false, message: "Updates aren't set up in this build." });
    const { container } = renderWithProviders(<UpdateNotice />);
    await waitFor(() => expect(api.checkForUpdate).toHaveBeenCalled());
    expect(container.textContent).toBe("");
  });

  it("downloads in the background, then offers a restart", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue(available);
    renderWithProviders(<UpdateNotice />);
    await userEvent.click(await screen.findByRole("button", { name: "Update" }));
    await userEvent.click(await screen.findByRole("button", { name: "Restart to update" }));
    expect(api.downloadUpdate).toHaveBeenCalled();
    await waitFor(() => expect(api.restartToUpdate).toHaveBeenCalledTimes(1));
  });

  it("shows what's new from the release notes", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue(available);
    renderWithProviders(<UpdateNotice />);
    await userEvent.click(await screen.findByRole("button", { name: "What's new" }));
    expect(screen.getByText("Faster starts.")).toBeTruthy();
  });

  it("holds the restart while a reply is streaming and restarts when it finishes", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue(available);
    useUpdateStore.setState({ phase: "ready" });
    useStreamStore.getState().begin("chat-1");
    renderWithProviders(<UpdateNotice />);
    await userEvent.click(await screen.findByRole("button", { name: "Restart to update" }));
    expect(screen.getByText("Restart when the reply finishes?")).toBeTruthy();
    expect(api.restartToUpdate).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Yes" }));
    expect(api.restartToUpdate).not.toHaveBeenCalled();
    useStreamStore.getState().finish("chat-1");
    await waitFor(() => expect(api.restartToUpdate).toHaveBeenCalledTimes(1));
  });

  it("asks to wait for a running model download", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue(available);
    vi.mocked(api.listDownloads).mockResolvedValue([{ state: "downloading" } as api.DownloadItem]);
    useUpdateStore.setState({ phase: "ready" });
    renderWithProviders(<UpdateNotice />);
    await waitFor(() => expect(api.listDownloads).toHaveBeenCalled());
    await userEvent.click(await screen.findByRole("button", { name: "Restart to update" }));
    expect(await screen.findByText("Restart when the download finishes?")).toBeTruthy();
    expect(api.restartToUpdate).not.toHaveBeenCalled();
  });

  it("links the .deb to the release page instead of installing", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue({ ...available, canInstall: false });
    renderWithProviders(<UpdateNotice />);
    expect(await screen.findByText("A new version is out")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Download" }));
    expect(api.openReleasePage).toHaveBeenCalled();
    expect(api.downloadUpdate).not.toHaveBeenCalled();
  });

  it("does not check when automatic checks are off", async () => {
    vi.mocked(api.getUpdateSettings).mockResolvedValue({ autoCheck: false });
    vi.mocked(api.checkForUpdate).mockResolvedValue(available);
    renderWithProviders(<UpdateNotice />);
    await waitFor(() => expect(api.getUpdateSettings).toHaveBeenCalled());
    expect(api.checkForUpdate).not.toHaveBeenCalled();
  });
});

describe("settings: app updates", () => {
  it("turns automatic checks off and saves the choice", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValue({ status: "upToDate", version: null, notes: null, canInstall: false, message: null });
    renderWithProviders(<UpdatesCard />);
    const sw = await screen.findByRole("switch", { name: "Check for app updates automatically" });
    await waitFor(() => expect(sw.getAttribute("aria-checked")).toBe("true"));
    await userEvent.click(sw);
    await waitFor(() => expect(api.saveUpdateSettings).toHaveBeenCalledWith({ autoCheck: false }));
  });

  it("says updates are not set up, and reports a failed check quietly", async () => {
    vi.mocked(api.checkForUpdate).mockResolvedValueOnce({ status: "notSetUp", version: null, notes: null, canInstall: false, message: "Updates aren't set up in this build." });
    renderWithProviders(<UpdatesCard />);
    expect(await screen.findByText("Updates aren't set up in this build.")).toBeTruthy();
    vi.mocked(api.checkForUpdate).mockResolvedValueOnce({ status: "error", version: null, notes: null, canInstall: false, message: "Couldn't check for updates. Try again later." });
    await userEvent.click(screen.getByRole("button", { name: "Check now" }));
    expect(await screen.findByText("Couldn't check for updates. Try again later.")).toBeTruthy();
  });
});
