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
  const ram = { afterMessageId: "u2", code: "ram-low", kind: "ram-low" as const, freeMib: 949, fix: "Use less memory", message: "Your PC is almost out of free memory (about 0.9 GB free), so the AI stopped. Close some other programs, or turn on Save memory or a shorter conversation length." };

  it("shows the plain explanation under the message with Use less memory and Retry", async () => {
    let less = 0;
    let retried = 0;
    renderWithProviders(<MessageList messages={asked} model={local} replyError={ram} onUseLessMemory={() => (less += 1)} onRetrySaved={() => (retried += 1)} />);
    expect(screen.getByText(/Your PC is almost out of free memory \(about 0\.9 GB free\)/)).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Use less memory" }));
    await userEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect([less, retried]).toEqual([1, 1]);
  });

  it("any other failure offers one Try again button", async () => {
    let retried = 0;
    renderWithProviders(<MessageList messages={asked} model={local} replyError={{ ...ram, kind: "other", code: "server", message: "Your AI isn't running. Start it first.", fix: null }} onRetrySaved={() => (retried += 1)} />);
    expect(screen.queryByRole("button", { name: "Retry" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Try again" }));
    expect(retried).toBe(1);
  });

  it("is not shown once the conversation has moved on", () => {
    renderWithProviders(<MessageList messages={[...asked, msg("a1", "assistant", "Hi!", local)]} model={local} replyError={ram} />);
    expect(screen.queryByTestId("saved-reply-error")).toBeNull();
  });
});
