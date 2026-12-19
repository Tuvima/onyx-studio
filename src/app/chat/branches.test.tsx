import { describe, expect, it, vi } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../../App";
import * as api from "../../lib/api";
import { getChat, listChats, setMobilePlatformForTests, startServer } from "../../lib/api";
import type { Message } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { MessageList } from "./MessageList";
import { deliverFile, printToPdf } from "./exportFile";

const msg = (id: string, role: Message["role"], text: string, extra: Partial<Message> = {}): Message => ({
  id,
  role,
  parts: [{ kind: "text", text }],
  model: null,
  stats: null,
  reasoning: null,
  createdAt: "2026-12-18T10:00:00Z",
  ...extra,
});

/** The conversation itself (the title and the chat list repeat the first words). */
const convo = () => within(screen.getByRole("log", { name: "Conversation" }));

async function startChat(text: string): Promise<string> {
  await startServer();
  const view = renderWithProviders(<App />, "/chat");
  await screen.findByText("What can I help with?");
  await userEvent.type(screen.getByLabelText("Message"), text);
  await userEvent.click(screen.getByRole("button", { name: "Send" }));
  await screen.findByText(/This is a preview answer/, undefined, { timeout: 3000 });
  await waitFor(async () => expect((await listChats()).some((c) => c.title.startsWith(text.split(" ")[0]))).toBe(true));
  const chat = (await listChats()).find((c) => c.title.startsWith(text.split(" ")[0]))!;
  view.unmount();
  return chat.id;
}

describe("version arrows on a message", () => {
  it("shows ‹ 2 of 3 › and asks for the neighbouring version", async () => {
    const onSelect = vi.fn();
    const m = msg("b", "assistant", "Second", { siblings: ["a", "b", "c"] });
    renderWithProviders(<MessageList messages={[msg("q", "user", "Hi"), m]} model={null} onSelectBranch={onSelect} />);
    expect(screen.getByText("2 of 3")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Previous version" }));
    expect(onSelect).toHaveBeenLastCalledWith("a");
    await userEvent.click(screen.getByRole("button", { name: "Next version" }));
    expect(onSelect).toHaveBeenLastCalledWith("c");
  });

  it("shows nothing on a message with no other versions, and disables the ends", () => {
    renderWithProviders(<MessageList messages={[msg("q", "user", "Hi"), msg("a", "assistant", "Hello")]} model={null} />);
    expect(screen.queryByText(/ of /)).toBeNull();
    renderWithProviders(<MessageList messages={[msg("a", "assistant", "First", { siblings: ["a", "b"] })]} model={null} />);
    expect((screen.getByRole("button", { name: "Previous version" }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("stays out of the way while an answer is being written", () => {
    renderWithProviders(<MessageList messages={[msg("q", "user", "Hi"), msg("a", "assistant", "Hello")]} model={null} busy onEdit={vi.fn()} onRegenerate={vi.fn()} />);
    expect((screen.getByRole("button", { name: "Edit message" }) as HTMLButtonElement).disabled).toBe(true);
    expect((screen.getByRole("button", { name: "Write this answer again" }) as HTMLButtonElement).disabled).toBe(true);
  });
});

describe("edit and regenerate in a chat (browser preview API)", () => {
  it("edit saves a new branch, keeps the old one and the arrows switch between them", async () => {
    const id = await startChat("Alpha question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    expect(convo().getByText("Alpha question")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Edit message" }));
    const box = screen.getByLabelText("Edit your message");
    await userEvent.clear(box);
    await userEvent.type(box, "Alpha reworded");
    await userEvent.click(screen.getByRole("button", { name: "Save and resend" }));
    await waitFor(() => expect(convo().getByText("Alpha reworded")).toBeTruthy());
    await waitFor(() => expect(screen.getAllByText("2 of 2").length).toBeGreaterThan(0));
    expect(convo().queryByText("Alpha question")).toBeNull();
    // The stored chat holds both versions (nothing lost).
    const saved = await getChat(id);
    expect(saved.messages[0].siblings).toHaveLength(2);
    // Go back to the first version.
    await userEvent.click(screen.getAllByRole("button", { name: "Previous version" })[0]);
    await waitFor(() => expect(convo().getByText("Alpha question")).toBeTruthy());
    expect(convo().queryByText("Alpha reworded")).toBeNull();
    expect(screen.getAllByText("1 of 2").length).toBeGreaterThan(0);
  });

  it("Cancel leaves the message as it was", async () => {
    const id = await startChat("Bravo question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    expect(convo().getByText("Bravo question")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Edit message" }));
    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(convo().getByText("Bravo question")).toBeTruthy();
    expect((await getChat(id)).messages[0].siblings).toBeUndefined();
  });

  it("regenerate adds an alternative answer and keeps the first", async () => {
    const id = await startChat("Charlie question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByText(/This is a preview answer/);
    const firstAnswer = (await getChat(id)).messages[1].id;
    await userEvent.click(screen.getByRole("button", { name: "Write this answer again" }));
    await waitFor(async () => expect((await getChat(id)).messages[1].siblings).toHaveLength(2));
    const now = await getChat(id);
    expect(now.messages[1].id).not.toBe(firstAnswer);
    expect(now.messages[1].siblings).toContain(firstAnswer);
    await waitFor(() => expect(screen.getByText("2 of 2")).toBeTruthy());
  });
});

describe("export", () => {
  it("downloads a Markdown file in a plain browser", async () => {
    const created: string[] = [];
    URL.createObjectURL = vi.fn((b: Blob) => (created.push(String(b.size)), "blob:x"));
    URL.revokeObjectURL = vi.fn();
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    const done = await deliverFile({ fileName: "Chat.md", mime: "text/markdown", content: "# Hi" });
    expect(done).toBe("downloaded");
    expect(click).toHaveBeenCalled();
    click.mockRestore();
  });

  it("on a phone the PDF is a shared web page and the screen can say so", async () => {
    setMobilePlatformForTests("ios");
    const share = vi.fn().mockResolvedValue(undefined);
    Object.assign(navigator, { share, canShare: () => true });
    const result = await printToPdf({ fileName: "Chat.html", mime: "text/html", content: "<p>x</p>" });
    expect(result).toBe("html-file");
    expect(share).toHaveBeenCalled();
    const shared = share.mock.calls[0][0] as { files: File[] };
    expect(shared.files[0].name).toBe("Chat.html");
    setMobilePlatformForTests(undefined);
    Object.assign(navigator, { share: undefined, canShare: undefined });
  });

  it("the chat menu offers Markdown and PDF and tells you what happened", async () => {
    const id = await startChat("Delta question");
    URL.createObjectURL = vi.fn(() => "blob:x");
    URL.revokeObjectURL = vi.fn();
    const click = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    expect(convo().getByText("Delta question")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Chat options" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Export…" }));
    await userEvent.click(screen.getByRole("button", { name: "Markdown" }));
    expect(await screen.findByText("Downloaded as a Markdown file.")).toBeTruthy();
    // PDF: the preview browser cannot print into a frame here, so it falls back to a page file and says so.
    const print = vi.spyOn(window, "print").mockImplementation(() => {});
    await userEvent.click(screen.getByRole("button", { name: "Chat options" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Export…" }));
    await userEvent.click(screen.getByRole("button", { name: "PDF" }));
    // This test browser cannot print into a hidden page, so the honest fallback is what shows.
    expect(await screen.findByText(/saved as a web page/, undefined, { timeout: 5000 })).toBeTruthy();
    print.mockRestore();
    click.mockRestore();
  });
});

describe("saved instructions in the chat header", () => {
  it("picking one is remembered by the chat and applies its thinking level", async () => {
    await api.saveInstruction({ id: "", name: "Coding helper", text: "Be precise.", thinking: "deep" });
    const id = await startChat("Echo question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    expect(convo().getByText("Echo question")).toBeTruthy();
    await userEvent.click(await screen.findByRole("button", { name: "Chat options" }));
    // The menu shows the current choice with a one-line explanation, and no separate Instructions button is in the top bar.
    const item = screen.getByRole("menuitem", { name: /Instructions: None/ });
    expect(item.textContent).toContain("Standing directions for this chat");
    await userEvent.click(item);
    await userEvent.click(screen.getByRole("radio", { name: "Coding helper" }));
    await userEvent.click(await screen.findByRole("button", { name: "Chat options" }));
    expect(screen.getByRole("menuitem", { name: /Instructions: Coding helper/ })).toBeTruthy();
    await userEvent.keyboard("{Escape}");
    await waitFor(async () => expect((await getChat(id)).instructionId).toBeTruthy());
    expect(await screen.findByRole("button", { name: /Thinking: Deep/ })).toBeTruthy();
  });
});
