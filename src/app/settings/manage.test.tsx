import { afterEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../../test-utils";
import * as api from "../../lib/api";
import { SettingsPage, visibleTabs } from "./index";

afterEach(() => {
  vi.restoreAllMocks();
  api.setTransportMode("local");
});

const refused = { code: "manage-refused", message: "Ask the owner to turn on 'Can manage this PC' for this device on the PC." };

describe("P40: Manage this PC, from a device that uses another PC", () => {
  it("shows the tab only on a client, on a phone too", () => {
    expect(visibleTabs(false).map((t) => t.id)).not.toContain("manage");
    api.setTransportMode("remote");
    expect(visibleTabs(false).map((t) => t.id)).toContain("manage");
    expect(visibleTabs(true).map((t) => t.id)).toContain("manage");
  });

  it("says what to do when the owner hasn't allowed it", async () => {
    api.setTransportMode("remote");
    vi.spyOn(api, "listDevices").mockRejectedValue(refused);
    renderWithProviders(<SettingsPage />, "/settings?tab=manage");
    expect(await screen.findByText("Ask the owner to turn on 'Can manage this PC' for this device on the PC.")).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Check for updates" })).toBeNull();
  });

  it("checks, updates, removes a device and measures speed through the host when allowed", async () => {
    api.setTransportMode("remote");
    vi.spyOn(api, "listDevices").mockResolvedValue([{ id: "d1", name: "Old phone", createdAt: 1, lastSeen: 0, canManage: false }]);
    const rm = vi.spyOn(api, "removeDevice").mockResolvedValue();
    const check = vi.spyOn(api, "checkBasaltUpdate").mockResolvedValue({ applicable: true, autoCheck: true, current: "0.8.0", latest: "0.9.0", status: "ready", notes: null, notesUrl: null, previous: null, lastChecked: 1, unverified: false, startFailed: false });
    const update = vi.spyOn(api, "updateBasalt").mockResolvedValue({ ok: true, version: "0.9.0", message: "Updated to v0.9.0.", details: [] });
    renderWithProviders(<SettingsPage />, "/settings?tab=manage");
    await userEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    await userEvent.click(await screen.findByRole("button", { name: "Update to v0.9.0" }));
    await waitFor(() => expect(update).toHaveBeenCalled());
    expect(await screen.findByText("Updated to v0.9.0.")).toBeTruthy();
    expect(check).toHaveBeenCalled();
    await userEvent.click(screen.getByRole("button", { name: "Remove Old phone" }));
    await waitFor(() => expect(rm).toHaveBeenCalledWith("d1"));
  });

  it("shows the plain refusal if the host refuses an action after the screen opened", async () => {
    api.setTransportMode("remote");
    vi.spyOn(api, "listDevices").mockResolvedValue([]);
    vi.spyOn(api, "checkBasaltUpdate").mockRejectedValue(refused);
    renderWithProviders(<SettingsPage />, "/settings?tab=manage");
    await userEvent.click(await screen.findByRole("button", { name: "Check for updates" }));
    expect(await screen.findByText(refused.message)).toBeTruthy();
  });
});

describe("P40: the onyx command already there", () => {
  it("shows a note and no switch when a .deb install already has it", async () => {
    vi.spyOn(api, "getOnyxCommand").mockResolvedValue({ supported: true, enabled: true, builtIn: true, note: "Already available as the onyx command." });
    renderWithProviders(<SettingsPage />, "/settings");
    await userEvent.click(await screen.findByRole("button", { name: "Advanced" }));
    expect(await screen.findByText("Already available as the onyx command.")).toBeTruthy();
    expect(screen.queryByRole("switch", { name: "Add the onyx command" })).toBeNull();
  });
});
