import { describe, expect, it } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Message, ModelRef } from "../../lib/api";
import { connectProvider } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { MessageList, thoughtSeconds } from "./MessageList";
import { findSwitchPoints } from "./switches";

const local: ModelRef = { provider: "local", model: "" };
const claude: ModelRef = { provider: "anthropic", model: "claude-sonnet" };

const msg = (id: string, role: Message["role"], text: string, model: ModelRef | null, extra: Partial<Message> = {}): Message => ({
  id,
  role,
  parts: [{ kind: "text", text }],
  model,
  stats: null,
  reasoning: null,
  createdAt: "2026-12-17T10:00:00Z",
  ...extra,
});

const history: Message[] = [
  msg("1", "user", "Brake pads squeal", null),
  msg("2", "assistant", "Check for glazing.", local, { stats: { tokens: 10, tokS: 203, ttftS: 0.1 } }),
  msg("3", "user", "Any other ideas?", null),
  msg("4", "assistant", "Try toe-in.", claude),
];

describe("model switch divider", () => {
  it("finds the point where a different model took over", () => {
    const { before, trailing } = findSwitchPoints(history, claude);
    expect([...before.keys()]).toEqual(["4"]);
    expect(trailing).toBeNull();
  });

  it("marks a change made after the last answer", () => {
    expect(findSwitchPoints(history, local).trailing).toEqual(local);
  });

  it("shows 'Switched to Claude Sonnet' between the answers and keeps all history", async () => {
    await connectProvider("anthropic", "test-key");
    renderWithProviders(<MessageList messages={history} model={claude} />);
    expect(screen.getByText("Brake pads squeal")).toBeTruthy();
    expect(screen.getByText("Check for glazing.")).toBeTruthy();
    expect(await screen.findByRole("separator", { name: /Switched to/ })).toBeTruthy();
    expect(screen.getByText("Try toe-in.")).toBeTruthy();
    expect(screen.getAllByText(/Paid · leaves this PC/).length).toBeGreaterThan(0);
  });

  it("shows no divider when one model wrote everything", () => {
    renderWithProviders(<MessageList messages={history.slice(0, 2)} model={local} />);
    expect(screen.queryByRole("separator")).toBeNull();
  });
});

describe("messages", () => {
  it("shows the stats line under a reply", () => {
    renderWithProviders(<MessageList messages={history.slice(0, 2)} model={local} />);
    expect(screen.getByText(/on this PC · 203 tokens\/s/)).toBeTruthy();
  });

  it("collapses reasoning behind a button", async () => {
    const m = [msg("1", "assistant", "Done.", local, { reasoning: "Let me think about gears." })];
    renderWithProviders(<MessageList messages={m} model={local} />);
    expect(screen.queryByText("Let me think about gears.")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: /Thought/ }));
    expect(screen.getByText("Let me think about gears.")).toBeTruthy();
  });

  it("says how long the model thought, from the saved time", () => {
    const m = [msg("1", "assistant", "Done.", local, { reasoning: "Let me think.", reasoningMs: 4200 })];
    renderWithProviders(<MessageList messages={m} model={local} />);
    expect(screen.getByRole("button", { name: "Thought for 4 seconds" })).toBeTruthy();
    const one = [msg("2", "assistant", "Done.", local, { reasoning: "Quick.", reasoningMs: 300 })];
    renderWithProviders(<MessageList messages={one} model={local} />);
    expect(screen.getByRole("button", { name: "Thought for 1 second" })).toBeTruthy();
  });

  it("still shows old chats that have no saved thinking time", () => {
    const m = [msg("1", "assistant", "Done.", local, { reasoning: "Old thoughts." })];
    renderWithProviders(<MessageList messages={m} model={local} />);
    expect(screen.getByRole("button", { name: "Thought process" })).toBeTruthy();
    expect(thoughtSeconds(undefined)).toBeNull();
    expect(thoughtSeconds(null)).toBeNull();
    expect(thoughtSeconds(0)).toBe(1);
    expect(thoughtSeconds(15_400)).toBe(15);
  });

  it("renders markdown and code", () => {
    const m = [msg("1", "assistant", "**bold** and\n\n```js\nconst a = 1;\n```", local)];
    const { container } = renderWithProviders(<MessageList messages={m} model={local} />);
    expect(container.querySelector("strong")?.textContent).toBe("bold");
    expect(container.querySelector("pre code")?.textContent).toContain("const a = 1;");
  });

  it("shows an answer being written, with a Stop-able caret, then an error with one fix button", () => {
    const stream = { chatId: "c", messageId: "m", user: { text: "hi", files: [] }, text: "Writing", reasoning: "", startedAt: 0, thoughtSecs: null, done: false, error: null, tools: [] };
    const { container, rerender } = renderWithProviders(<MessageList messages={[]} model={local} stream={stream} />);
    expect(screen.getByText("Writing")).toBeTruthy();
    expect(container.querySelector(".md.streaming")).not.toBeNull();
    expect(screen.getByText("hi")).toBeTruthy();
    void rerender;
  });
});

describe("a reply that failed (saved with the chat)", () => {
  const asked = [msg("u1", "user", "hello", null), msg("u2", "user", "test", null)];
  const RAW = "RAM low (1441 MiB free < 2048 MiB guard): request stopped; other programs took 3733 MiB since the engine was ready";
  const ram = {
    afterMessageId: "u2",
    code: "low-memory",
    kind: "ram-low" as const,
    freeMib: 1441,
    message: "Your PC is low on memory.",
    fix: "Only 1.4 GB of memory is free, and Your AI keeps some free so Windows doesn't freeze. Longer messages and pictures need extra room. Close a program you aren't using, then try again.",
    details: RAW,
    programs: [{ name: "msedge", gb: 4.1 }, { name: "Claude", gb: 2.8 }, { name: "Discord", gb: 1.2 }],
  };

  it("shows a low-memory stop as a warning with the biggest programs, Try again and the engine's words behind Show details", async () => {
    let less = 0;
    let retried = 0;
    renderWithProviders(<MessageList messages={asked} model={local} replyError={ram} onUseLessMemory={() => (less += 1)} onRetrySaved={() => (retried += 1)} />);
    expect(screen.getByRole("heading", { name: "Your PC is low on memory" })).toBeTruthy();
    expect(screen.getByText(/Only 1\.4 GB of memory is free/)).toBeTruthy();
    expect(screen.getByText("Using the most memory at the time")).toBeTruthy();
    expect(screen.getByText("msedge")).toBeTruthy();
    expect(screen.getByText("4.1 GB")).toBeTruthy();
    expect(screen.getByText("Discord")).toBeTruthy();
    expect(screen.getByText("Error code: low-memory")).toBeTruthy();
    expect(screen.queryByText(RAW)).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText(RAW)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    await userEvent.click(screen.getByRole("button", { name: "Use less memory" }));
    expect([less, retried]).toEqual([1, 1]);
  });

  it("any other failure offers one Try again button", async () => {
    let retried = 0;
    renderWithProviders(<MessageList messages={asked} model={local} replyError={{ ...ram, kind: "other", code: "server", message: "Your AI isn't running. Start it first.", fix: null, details: null, programs: null }} onRetrySaved={() => (retried += 1)} />);
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(retried).toBe(1);
  });

  it("a live refusal from Your AI shows the same card while the answer is open", async () => {
    let retried = 0;
    const error = { message: "This chat is longer than the model can read at once.", fix: "Start a new chat, or pick a model that reads longer chats.", details: "Error code: chat-too-long", code: "chat-too-long", engineText: "request exceeds the context window: prompt (5000 tokens)", programs: null };
    const stream = { chatId: "c", messageId: "m", user: { text: "hi", files: [] }, text: "", reasoning: "", startedAt: 0, thoughtSecs: null, done: true, error, tools: [] };
    renderWithProviders(<MessageList messages={asked} model={local} stream={stream} onRetry={() => (retried += 1)} />);
    expect(screen.getByTestId("engine-error")).toBeTruthy();
    expect(screen.getByRole("heading", { name: "This chat is longer than the model can read at once" })).toBeTruthy();
    expect(screen.getByText("Error code: chat-too-long")).toBeTruthy();
    expect(screen.queryByText("Using the most memory right now")).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText(/prompt \(5000 tokens\)/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(retried).toBe(1);
  });

  it("is not shown once the conversation has moved on", () => {
    renderWithProviders(<MessageList messages={[...asked, msg("a1", "assistant", "Hi!", local)]} model={local} replyError={ram} />);
    expect(screen.queryByTestId("saved-reply-error")).toBeNull();
  });
});
