import { describe, expect, it } from "vitest";
import { screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import App from "../App";
import { saveChat, searchChats, setMobilePlatformForTests, startServer } from "../lib/api";
import type { Chat } from "../lib/api";
import { renderWithProviders } from "../test-utils";

const stamp = "2026-12-18T10:00:00Z";
const chat = (title: string, text: string): Chat => ({
  id: "",
  title,
  projectId: null,
  createdAt: "",
  updatedAt: "",
  model: { provider: "local", model: "" },
  messages: [{ id: "", role: "user", parts: [{ kind: "text", text }], model: null, stats: null, reasoning: null, createdAt: stamp }],
});

async function seed() {
  const a = await saveChat({ ...chat("Garden plans", "When should I plant tomatoes this year?"), messages: [{ id: "g1", role: "user", parts: [{ kind: "text", text: "When should I plant tomatoes this year?" }], model: null, stats: null, reasoning: null, createdAt: stamp }] });
  return a;
}

describe("search all chats", () => {
  it("finds a message and links to it", async () => {
    const saved = await seed();
    const hits = await searchChats("TOMATOES");
    expect(hits).toHaveLength(1);
    expect(hits[0]).toMatchObject({ chatId: saved.id, chatTitle: "Garden plans", messageId: "g1", matched: "tomatoes" });
    expect(await searchChats("   ")).toEqual([]);
  });

  it("the list has a search box that shows title, the match in context and a link that opens at the message", async () => {
    await startServer();
    const saved = await seed();
    renderWithProviders(<App />, "/chat");
    await userEvent.type(await screen.findByRole("searchbox", { name: "Search all chats" }), "tomatoes");
    const results = await screen.findByRole("region", { name: "Search results" });
    await waitFor(() => expect(results.textContent).toContain("Garden plans"));
    await waitFor(() => expect(results.querySelector("mark")?.textContent).toBe("tomatoes"));
    expect(results.textContent).toContain("When should I plant");
    const hrefs = Array.from(results.querySelectorAll("a")).map((a) => a.getAttribute("href"));
    expect(hrefs).toContain(`/chat/${saved.id}?message=g1`);
    await userEvent.clear(screen.getByRole("searchbox", { name: "Search all chats" }));
    expect(screen.queryByRole("region", { name: "Search results" })).toBeNull();
  });

  it("says when nothing matches", async () => {
    renderWithProviders(<App />, "/chat");
    await userEvent.type(await screen.findByRole("searchbox", { name: "Search all chats" }), "qqqzzz");
    expect(await screen.findByText(/No chats match/)).toBeTruthy();
  });

  it("opening a result shows that message", async () => {
    await startServer();
    const saved = await seed();
    renderWithProviders(<App />, `/chat/${saved.id}?message=g1`);
    expect(await screen.findByText("When should I plant tomatoes this year?")).toBeTruthy();
  });

  it("is on the phone too", async () => {
    setMobilePlatformForTests("android");
    renderWithProviders(<App />, "/chat");
    // The phone keeps the lists behind its chats button.
    await userEvent.click(await screen.findByRole("button", { name: /Chats and projects/ }));
    expect(await screen.findByRole("searchbox", { name: "Search all chats" })).toBeTruthy();
    setMobilePlatformForTests(undefined);
  });
});
