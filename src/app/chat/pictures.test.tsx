import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../../App";
import * as api from "../../lib/api";
import { isChatPicturePath, readAttachment, startServer } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { Composer } from "./Composer";
import { usePrefs } from "./prefs";
import { pictureName } from "./Thumbnail";
import { installDropGuard } from "./dropGuard";
import { GeneralTab } from "../settings/GeneralTab";

// A 1×1 PNG, so the browser preview has a real picture to show.
const PNG = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8DwHwAFBQIAX8jx0gAAAABJRU5ErkJggg==";
const picture = (name = "lake.png") => new File([Uint8Array.from(atob(PNG), (c) => c.charCodeAt(0))], name, { type: "image/png" });
const files = (list: File[]) => ({ files: list, types: ["Files"], items: list.map((f) => ({ kind: "file", type: f.type, getAsFile: () => f })) });

const baseProps = { onAttach: () => {}, onRemoveAttachment: () => {}, thinking: "quick" as const, onThinking: () => {}, generating: false, onStop: () => {}, onSend: () => {} };

beforeEach(() => usePrefs.setState({ hidePictures: false }));
afterEach(() => vi.restoreAllMocks());

/** Opens a new chat, attaches a picture with the + button's file box and sends it; resolves when the answer is in. */
async function sendPicture(name = "lake.png") {
  await startServer();
  renderWithProviders(<App />, "/chat");
  await screen.findByText("What can I help with?");
  await userEvent.upload(screen.getByTestId("file-input"), picture(name));
  expect(await screen.findByRole("button", { name: `Remove ${name}` })).toBeTruthy();
  await userEvent.type(screen.getByLabelText("Message"), "What is in this photo?");
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
  await screen.findByText(/This is a preview answer/, undefined, { timeout: 3000 });
}

describe("0.9.1: reading a chat's pictures", () => {
  it("only pictures of this chat are read (no other chat, no '..', no documents)", async () => {
    expect(isChatPicturePath("c1", "attachments/c1/ab12cd34-0-lake.jpg")).toBe(true);
    for (const bad of ["attachments/c2/ab12cd34-0-lake.jpg", "attachments/c1/../c2/x.png", "attachments/c1/sub/x.png", "/etc/x.png", "attachments/c1/notes.txt", "attachments/c1/", "c1/x.png"]) {
      expect(isChatPicturePath("c1", bad), bad).toBe(false);
    }
    await expect(readAttachment("c1", "attachments/c2/x.png")).rejects.toBeTruthy();
  });

  it("shows the name the person gave the picture", () => {
    expect(pictureName("attachments/c1/ab12cd34-0-lake.jpg")).toBe("lake.jpg");
    expect(pictureName("attachments/c1/my-photo.jpg")).toBe("my-photo.jpg");
  });
});

describe("0.9.1: picture thumbnails", () => {
  it("the chip in the box shows a small thumbnail and keeps its remove button", async () => {
    renderWithProviders(<Composer {...baseProps} attachments={[{ kind: "image", name: "lake.png", mime: "image/png", data: PNG }]} />);
    expect(screen.getByTestId("chip-thumb")).toBeTruthy();
    expect(screen.getByRole("button", { name: "Remove lake.png" })).toBeTruthy();
  });

  it("a sent picture shows as a thumbnail that opens full size", async () => {
    await sendPicture();
    const open = await screen.findByRole("button", { name: "Open lake.png full size" });
    expect(within(open).getByRole("img", { name: "lake.png" }).getAttribute("src")).toMatch(/^data:image\/png;base64,/);
    await userEvent.click(open);
    const dialog = await screen.findByRole("dialog", { name: "lake.png" });
    expect(within(dialog).getByRole("img", { name: "lake.png" })).toBeTruthy();
  });
});

describe("0.9.1: hiding pictures", () => {
  it("the header button hides pictures everywhere, is remembered, and Show reveals one picture", async () => {
    await sendPicture();
    await screen.findByRole("button", { name: "Open lake.png full size" });
    const toggle = screen.getByRole("button", { name: "Pictures shown" });
    expect(toggle.getAttribute("aria-pressed")).toBe("false");
    await userEvent.click(toggle);
    const pressed = screen.getByRole("button", { name: "Pictures hidden" });
    expect(pressed.getAttribute("aria-pressed")).toBe("true");
    // Remembered: kept in the saved preferences.
    expect(JSON.parse(localStorage.getItem("onyx.prefs") ?? "{}").state.hidePictures).toBe(true);
    expect(screen.queryByRole("button", { name: "Open lake.png full size" })).toBeNull();
    expect(screen.getByTestId("hidden-picture")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Show lake.png" }));
    expect(screen.getByRole("button", { name: "Open lake.png full size" })).toBeTruthy();
    // Still hidden for everything else.
    expect(pressed.getAttribute("aria-pressed")).toBe("true");
  });

  it("chip thumbnails in the box are blurred while pictures are hidden", () => {
    usePrefs.setState({ hidePictures: true });
    renderWithProviders(<Composer {...baseProps} attachments={[{ kind: "image", name: "lake.png", mime: "image/png", data: PNG }]} />);
    expect(screen.getByTestId("chip-thumb-hidden")).toBeTruthy();
  });

  it("Settings > General has the same switch", async () => {
    renderWithProviders(<GeneralTab />);
    const sw = await screen.findByRole("switch", { name: "Show picture previews" });
    expect(screen.getByText("Turn off to blur pictures in chats until you choose to see one.")).toBeTruthy();
    await userEvent.click(sw);
    expect(usePrefs.getState().hidePictures).toBe(true);
  });
});

describe("0.9.1: dropping files on the chat", () => {
  it("shows where to drop while dragging, and a drop attaches like the + button", async () => {
    await startServer();
    renderWithProviders(<App />, "/chat");
    await screen.findByText("What can I help with?");
    const area = screen.getByRole("heading", { level: 1 }).closest("div.relative") as HTMLElement;
    const data = files([picture("drop.png")]);
    fireEvent.dragEnter(area, { dataTransfer: data });
    expect(screen.getByText("Drop pictures or files to attach them")).toBeTruthy();
    expect(screen.getByTestId("composer-box").getAttribute("data-dragging")).toBe("true");
    fireEvent.dragLeave(area, { dataTransfer: data });
    expect(screen.queryByText("Drop pictures or files to attach them")).toBeNull();
    fireEvent.dragEnter(area, { dataTransfer: data });
    fireEvent.drop(area, { dataTransfer: data });
    expect(screen.queryByText("Drop pictures or files to attach them")).toBeNull();
    expect(await screen.findByRole("button", { name: "Remove drop.png" })).toBeTruthy();
  });

  it("a dropped file too big to attach gets the same message as the + button", async () => {
    await startServer();
    renderWithProviders(<App />, "/chat");
    await screen.findByText("What can I help with?");
    const area = screen.getByRole("heading", { level: 1 }).closest("div.relative") as HTMLElement;
    const big = picture("huge.png");
    Object.defineProperty(big, "size", { value: 60 * 1024 * 1024 });
    fireEvent.drop(area, { dataTransfer: files([big]) });
    expect(await screen.findByText("huge.png is bigger than 50 MB, which is too large to attach.")).toBeTruthy();
  });

  it("a file dropped where nothing takes it doesn't replace the app", () => {
    const off = installDropGuard(window);
    const drop = new Event("drop", { cancelable: true }) as DragEvent;
    Object.defineProperty(drop, "dataTransfer", { value: { types: ["Files"] } });
    window.dispatchEvent(drop);
    expect(drop.defaultPrevented).toBe(true);
    off();
  });
});

describe("0.9.1: message box buttons", () => {
  it("+, microphone and Send are the same 32 px round buttons", async () => {
    vi.spyOn(api, "getSpeechStatus").mockResolvedValue({ available: true, modelReady: true, modelBytes: 1 });
    renderWithProviders(<Composer {...baseProps} attachments={[]} />);
    const mic = await screen.findByRole("button", { name: "Speak instead of typing" });
    for (const b of [mic, screen.getByRole("button", { name: "Send" }), screen.getByRole("button", { name: "Add files or tools" })]) {
      expect(b.className).toMatch(/\bsize-8\b/);
      expect(b.className).toMatch(/\brounded-full\b/);
    }
    expect(mic.className).not.toMatch(/max-md:size-10|w-10/);
  });
});
