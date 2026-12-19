import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { renderWithProviders } from "../test-utils";
import App from "../App";
import { ModelsPage } from "./models";
import { SettingsPage, visibleTabs } from "./settings";
import { Composer } from "./chat/Composer";
import { ComposerModel } from "./chat/ComposerModel";
import { Dialog } from "../components";
import * as api from "../lib/api";
import { forgetHost, pairWithQr, setMobilePlatformForTests } from "../lib/api";

const PAIRING = "onyx://pair?host=192.168.1.20&port=47600&fp=" + "ab".repeat(32) + "&code=482913";

/** The phone screens at the narrowest supported width (390 px). */
function phoneScreen() {
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 390 });
  setMobilePlatformForTests("android");
}

beforeEach(phoneScreen);
afterEach(async () => {
  vi.restoreAllMocks();
  setMobilePlatformForTests(undefined);
  document.documentElement.classList.remove("onyx-phone");
  await forgetHost();
});

describe("phone shell (390 px)", () => {
  it("shows Chat, Models and Settings in a bottom bar, and no Dashboard", async () => {
    renderWithProviders(<App />, "/chat");
    const nav = await screen.findByRole("navigation", { name: "Main" });
    expect(within(nav).getByRole("link", { name: "Chat" })).toBeTruthy();
    expect(within(nav).getByRole("link", { name: "Models" })).toBeTruthy();
    expect(within(nav).getByRole("link", { name: "Settings" })).toBeTruthy();
    expect(within(nav).queryByRole("link", { name: "Dashboard" })).toBeNull();
    expect(nav.className).toContain("safe-area-inset-bottom");
    expect(document.documentElement.classList.contains("onyx-phone")).toBe(true);
  });

  it("starts a first launch at Connect, not at the hardware check", async () => {
    localStorage.removeItem("onyx-preview-setup-state");
    renderWithProviders(<App />, "/chat");
    expect(await screen.findByRole("heading", { name: "Connect to your PC" })).toBeTruthy();
    expect(screen.queryByRole("heading", { name: "Welcome to Onyx Studio" })).toBeNull();
  });

  it("sends the Dashboard address to Chat", async () => {
    renderWithProviders(<App />, "/dashboard");
    await waitFor(() => expect(screen.queryByRole("heading", { name: "Dashboard" })).toBeNull());
    expect(await screen.findByRole("heading", { name: "What can I help with?" })).toBeTruthy();
  });

  it("opens the chat list as a drawer", async () => {
    renderWithProviders(<App />, "/chat");
    await userEvent.click(await screen.findByRole("button", { name: "Chats and projects" }));
    const drawer = await screen.findByRole("dialog", { name: "Chats and projects" });
    expect(within(drawer).getByText("Other chats")).toBeTruthy();
  });

  it("says which PC it is using", async () => {
    await pairWithQr(PAIRING, "Phone");
    renderWithProviders(<App />, "/chat");
    expect(await screen.findByText(/On Desktop PC · home network/)).toBeTruthy();
  });
});

describe("phone screens hide what only the PC does", () => {
  it("Settings offers only This phone and Cloud models", async () => {
    expect(visibleTabs(true).map((t) => t.id)).toEqual(["phone", "instructions", "cloud"]);
    expect(visibleTabs(false).map((t) => t.id)).toEqual(["general", "instructions", "tools", "connect", "sources", "power", "cloud", "devices", "computer"]);
    renderWithProviders(<SettingsPage />, "/settings?tab=power");
    const tabs = await screen.findByRole("navigation", { name: "Settings sections" });
    expect(within(tabs).getAllByRole("link").map((l) => l.textContent)).toEqual(["This phone", "Instructions", "Cloud models"]);
    // an address pointing at a PC-only tab falls back to This phone
    expect(await screen.findByRole("heading", { name: "Your PC" })).toBeTruthy();
    expect(screen.queryByText(/start with the computer/i)).toBeNull();
  });

  it("Settings lets the phone be unpaired and renamed", async () => {
    await pairWithQr(PAIRING, "Phone");
    renderWithProviders(<SettingsPage />, "/settings");
    expect(await screen.findByText("Desktop PC", { exact: false })).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Unpair this phone" }));
    expect(await screen.findByText(/Connect to your home Wi-Fi to reach your PC/)).toBeTruthy();
    await userEvent.clear(screen.getByRole("textbox", { name: "Name" }));
    await userEvent.type(screen.getByRole("textbox", { name: "Name" }), "Maya's phone");
    await userEvent.click(screen.getByRole("button", { name: "Save name" }));
    expect(localStorage.getItem("onyx.phoneName")).toBe("Maya's phone");
  });

  it("Models asks you to connect first, then lists models with no folders, delete or Add from a link", async () => {
    const first = renderWithProviders(<ModelsPage />, "/models");
    expect(await screen.findByText("Connect to your PC to see models")).toBeTruthy();
    first.unmount();

    await pairWithQr(PAIRING, "Phone");
    renderWithProviders(<ModelsPage />, "/models");
    const list = await screen.findByRole("list", { name: "Models list" });
    expect(await within(list).findByText("Gemma 4 (12B)")).toBeTruthy();
    expect(screen.queryByRole("link", { name: /Add from a link/ })).toBeNull();
    await userEvent.click(within(list).getByText("Qwen4 (35B)"));
    expect(screen.queryByRole("button", { name: /More for/ })).toBeNull();
  });

  it("Models starts a download on the PC", async () => {
    await pairWithQr(PAIRING, "Phone");
    const spy = vi.spyOn(api, "startDownload");
    renderWithProviders(<ModelsPage />, "/models");
    const list = await screen.findByRole("list", { name: "Models list" });
    await userEvent.click(await within(list).findByText("Gemma 4 (12B)"));
    await userEvent.click(await screen.findByRole("button", { name: "Download Gemma 4 (12B)" }));
    await waitFor(() => expect(spy).toHaveBeenCalled());
  });
});

describe("phone model pickers", () => {
  it("the chat model pill opens a bottom sheet only when tapped", async () => {
    renderWithProviders(<ComposerModel value={{ provider: "local", model: "" }} onChange={() => {}} placement="above" loading={null} />);
    expect(screen.queryByRole("dialog")).toBeNull();
    await userEvent.click(await screen.findByRole("button", { name: /Change model/ }));
    const sheet = await screen.findByRole("dialog", { name: "Choose a model" });
    expect(sheet.className).toContain("rounded-t-[20px]");
    await userEvent.click(within(sheet).getByRole("button", { name: "Done" }));
    expect(screen.queryByRole("dialog")).toBeNull();
  });

  it("Models filters sit behind one Filters button that opens a sheet with a Show button", async () => {
    await pairWithQr(PAIRING, "Phone");
    renderWithProviders(<ModelsPage />, "/models");
    await userEvent.click(await screen.findByRole("button", { name: /^Filters/ }));
    const sheet = await screen.findByRole("dialog");
    expect(within(sheet).getByRole("button", { name: /^Show \d+ models?/ })).toBeTruthy();
  });

  it("the filters sheet takes focus, keeps Tab inside, closes on Esc and gives focus back; its targets are 44 px", async () => {
    await pairWithQr(PAIRING, "Phone");
    renderWithProviders(<ModelsPage />, "/models");
    const opener = await screen.findByRole("button", { name: /^Filters/ });
    await userEvent.click(opener);
    const sheet = await screen.findByRole("dialog", { name: "Filters" });
    expect(document.activeElement).toBe(within(sheet).getByRole("button", { name: "Done" }));
    for (let i = 0; i < 30; i++) await userEvent.tab();
    expect(sheet.contains(document.activeElement)).toBe(true);
    for (const r of within(sheet).getAllByRole("radio")) expect(r.className).toContain("h-11");
    for (const c of within(within(sheet).getByRole("group", { name: "Can do" })).getAllByRole("button")) expect(c.className).toContain("h-11");
    expect(within(sheet).getByLabelText("Maker")).toBeTruthy();
    expect(within(sheet).getByLabelText("Sort by")).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    expect(screen.queryByRole("dialog")).toBeNull();
    expect(document.activeElement).toBe(opener);
  });
});

describe("phone touch controls", () => {
  it("a dialog is a sheet from the bottom edge", () => {
    renderWithProviders(<Dialog open onClose={() => {}} title="Delete this chat?" />);
    const dialog = screen.getByRole("dialog");
    expect(dialog.className).toContain("rounded-t-2xl");
    expect(dialog.className).toContain("safe-area-inset-bottom");
  });

  it("the message box offers the camera and the photo library", async () => {
    const onAttach = vi.fn();
    renderWithProviders(
      <Composer attachments={[]} onAttach={onAttach} onRemoveAttachment={() => {}} thinking="quick" onThinking={() => {}} generating={false} blocked={false} onSend={() => {}} onStop={() => {}} />,
    );
    await userEvent.click(screen.getByRole("button", { name: "Add files or tools" }));
    expect(screen.getByRole("menuitem", { name: "Take a photo" })).toBeTruthy();
    expect(screen.getByRole("menuitem", { name: "Attach a photo or file" })).toBeTruthy();
    const camera = screen.getByTestId("camera-input") as HTMLInputElement;
    expect(camera.getAttribute("capture")).toBe("environment");
    expect(camera.accept).toBe("image/*");
    await userEvent.upload(camera, new File(["x"], "photo.jpg", { type: "image/jpeg" }));
    expect(onAttach).toHaveBeenCalledTimes(1);
  });

  it("on a computer the message box has no camera button", async () => {
    setMobilePlatformForTests(null);
    renderWithProviders(
      <Composer attachments={[]} onAttach={() => {}} onRemoveAttachment={() => {}} thinking="quick" onThinking={() => {}} generating={false} blocked={false} onSend={() => {}} onStop={() => {}} />,
    );
    await userEvent.click(screen.getByRole("button", { name: "Add files or tools" }));
    expect(screen.queryByRole("menuitem", { name: "Take a photo" })).toBeNull();
    expect(screen.getByRole("menuitem", { name: "Attach a file" })).toBeTruthy();
  });
});
