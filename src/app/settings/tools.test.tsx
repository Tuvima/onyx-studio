import { describe, expect, it, vi } from "vitest";
import { screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { ConnectTab } from "./ConnectTab";
import { SettingsPage } from "./index";

describe("Settings › Tools", () => {
  it("starts with everything off and no folder", async () => {
    renderWithProviders(<SettingsPage />, "/settings?tab=tools");
    for (const name of ["Read files", "See what is in a folder", "Calculator", "Date and time"]) {
      expect((await screen.findByRole("switch", { name })).getAttribute("aria-checked")).toBe("false");
    }
    expect(screen.getByText("No folders shared.")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Add a folder" })).toBeTruthy();
  });
});

describe("Settings › Connect an app", () => {
  it("says plainly when an app can't use your AI, and offers copy only where there is something to copy", async () => {
    renderWithProviders(<ConnectTab />);
    expect(await screen.findByText("http://127.0.0.1:8080/v1")).toBeTruthy();
    expect(screen.getByText("Can’t use your AI")).toBeTruthy();
    // the preview has two apps; only the one with settings has a Copy button
    expect(screen.getAllByRole("button", { name: "Copy settings" })).toHaveLength(1);
    expect(screen.getAllByRole("button", { name: "Write it for me" })).toHaveLength(1);
  });

  it("asks before replacing an existing file and never writes until told", async () => {
    const base = await api.getConnectInfo();
    const apps = base.apps.map((a) => (a.id === "codex" ? { ...a, fileExists: true } : a));
    vi.spyOn(api, "getConnectInfo").mockResolvedValue({ ...base, apps });
    const write = vi.spyOn(api, "writeConnectConfig").mockResolvedValue({ path: "~/.codex/config.toml", backup: "~/.codex/config.toml.onyx-backup-1" });
    renderWithProviders(<ConnectTab />);
    await userEvent.click(await screen.findByRole("button", { name: "Write it for me" }));
    const dialog = await screen.findByRole("dialog");
    expect(within(dialog).getByText(/save a copy of it next to the original first/)).toBeTruthy();
    expect(write).not.toHaveBeenCalled();
    await userEvent.click(within(dialog).getByRole("button", { name: "Leave it alone" }));
    expect(write).not.toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Write it for me" }));
    await userEvent.click(within(await screen.findByRole("dialog")).getByRole("button", { name: "Save a copy, then replace" }));
    expect(write).toHaveBeenCalledWith("codex", true);
    expect(await screen.findByText(/Your old file was kept as/)).toBeTruthy();
  });
});
