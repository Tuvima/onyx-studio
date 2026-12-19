import { describe, expect, it } from "vitest";
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../../App";
import { getChat, listChats, saveProject, startServer } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { Composer } from "./Composer";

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

describe("chat header", () => {
  it("the pencil renames the chat in place: Enter saves, Escape cancels", async () => {
    const id = await startChat("Rename question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    const before = (await getChat(id)).title;
    await userEvent.click(await screen.findByRole("button", { name: "Rename this chat" }));
    const box = screen.getByRole("textbox", { name: "Chat name" });
    await userEvent.clear(box);
    await userEvent.type(box, "Nope{Escape}");
    expect(screen.queryByRole("textbox", { name: "Chat name" })).toBeNull();
    expect((await getChat(id)).title).toBe(before);
    await userEvent.click(screen.getByRole("button", { name: "Rename this chat" }));
    const again = screen.getByRole("textbox", { name: "Chat name" });
    await userEvent.clear(again);
    await userEvent.type(again, "Bike plans{Enter}");
    await waitFor(async () => expect((await getChat(id)).title).toBe("Bike plans"));
    expect(await screen.findByRole("heading", { level: 1, name: "Bike plans" })).toBeTruthy();
  });

  it("has one ⋯ menu with Rename, Instructions, Compare, Find, Export and Delete, and no Instructions or Compare buttons", async () => {
    const id = await startChat("Menu question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    expect(screen.queryByRole("button", { name: /^Instructions/ })).toBeNull();
    expect(screen.queryByRole("button", { name: /Compare with/ })).toBeNull();
    await userEvent.click(await screen.findByRole("button", { name: "Chat options" }));
    const menu = within(screen.getByRole("menu"));
    for (const name of [/^Rename$/, /Instructions: None/, /Compare with another model…/, /Find in chat/, /Export…/, /Delete chat/]) expect(menu.getByRole("menuitem", { name })).toBeTruthy();
    expect(menu.getByText(/Standing directions for this chat/)).toBeTruthy();
    expect(menu.getByText(/Your next message goes to two models/)).toBeTruthy();
  });

  it("Delete chat in the menu asks first", async () => {
    const id = await startChat("Gamma question");
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    await userEvent.click(await screen.findByRole("button", { name: "Chat options" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Delete chat" }));
    expect(await screen.findByText("Delete this chat?")).toBeTruthy();
  });
});

describe("model button", () => {
  it("names the model and never says “Your AI”, even when nothing has been picked", async () => {
    await startServer();
    renderWithProviders(<App />, "/chat");
    await screen.findByText("What can I help with?");
    const button = await screen.findByRole("button", { name: /^Model: / });
    await waitFor(() => expect(button.getAttribute("aria-label")).not.toMatch(/Your AI/));
    expect(button.textContent).not.toMatch(/Your AI/);
  });

  it("the list ends with Get more models and Connect a cloud model", async () => {
    await startServer();
    renderWithProviders(<App />, "/chat");
    await screen.findByText("What can I help with?");
    await userEvent.click(await screen.findByRole("button", { name: /^Model: / }));
    const list = within(await screen.findByRole("dialog", { name: "Choose a model" }));
    expect(list.getByRole("link", { name: "Get more models" }).getAttribute("href")).toBe("/models");
    expect(list.getByRole("link", { name: "Connect a cloud model" }).getAttribute("href")).toBe("/settings?tab=cloud");
  });
});

describe("message box", () => {
  const props = { attachments: [], onAttach: () => {}, onRemoveAttachment: () => {}, thinking: "quick" as const, onThinking: () => {}, generating: false, onSend: () => {}, onStop: () => {} };

  it("the + menu holds attach and the Tools switch", async () => {
    let on = false;
    renderWithProviders(<Composer {...props} tools={{ on, onChange: (v) => (on = v) }} />);
    expect(screen.queryByRole("button", { name: "Attach a file" })).toBeNull();
    expect(screen.queryByRole("button", { name: /^Tools/ })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Add files or tools" }));
    expect(screen.getByRole("menuitem", { name: "Attach a file" })).toBeTruthy();
    await userEvent.click(screen.getByRole("menuitem", { name: /Tools: off/ }));
    expect(on).toBe(true);
  });

  it("Thinking is one quiet button and Send is a round icon button", async () => {
    renderWithProviders(<Composer {...props} />);
    expect(screen.getByRole("button", { name: "Thinking: Quick" })).toBeTruthy();
    expect(screen.getByRole("button", { name: "Send" }).className).toContain("rounded-full");
  });
});

describe("sidebar chat rows", () => {
  it("rename in place, move to a project, and delete (the open chat goes to a new chat)", async () => {
    const id = await startChat("Sidebar question");
    const project = await saveProject({ id: "", name: "Garage", instructions: "", files: [], defaultModel: null, createdAt: "" });
    renderWithProviders(<App />, `/chat/${id}`);
    await screen.findByRole("log", { name: "Conversation" });
    const nav = within(screen.getByRole("navigation", { name: "Main" }));

    await userEvent.click(await nav.findByRole("button", { name: /^Options for Sidebar/ }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Rename" }));
    const box = await nav.findByRole("textbox", { name: /^Rename Sidebar/ });
    await userEvent.clear(box);
    await userEvent.type(box, "Renamed here{Enter}");
    await waitFor(async () => expect((await getChat(id)).title).toBe("Renamed here"));

    await userEvent.click(await nav.findByRole("button", { name: "Options for Renamed here" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Move to project…" }));
    await userEvent.click(await screen.findByRole("button", { name: "Garage" }));
    await waitFor(async () => expect((await getChat(id)).projectId).toBe(project.id));

    await userEvent.click(await nav.findByRole("button", { name: "Options for Renamed here" }));
    await userEvent.click(screen.getByRole("menuitem", { name: "Delete" }));
    expect(await screen.findByText("Delete this chat?")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Delete chat" }));
    await waitFor(async () => expect((await listChats()).some((c) => c.id === id)).toBe(false));
    expect(await screen.findByText("What can I help with?")).toBeTruthy();
  });
});
