import { describe, expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { ChatEvent, Message } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { MessageList } from "./MessageList";
import { useStreamStore } from "./streamStore";
import { ToolCard } from "./ToolCard";

const local = { provider: "local", model: "m" };

const ev = (tool: ChatEvent["tool"], over: Partial<ChatEvent> = {}): ChatEvent => ({ chatId: "c", messageId: "m", delta: "", reasoningDelta: "", done: false, stats: null, error: null, tool, ...over });

describe("tool cards", () => {
  it("asks with three choices in plain words and reports each choice", async () => {
    const onAnswer = vi.fn();
    renderWithProviders(<ToolCard summary="Read D:\Notes\budget.txt" name="read_file" args='{"path":"D:\\Notes\\budget.txt"}' status="asking" onAnswer={onAnswer} />);
    expect(screen.getByText("The AI wants to: Read D:\\Notes\\budget.txt")).toBeTruthy();
    await userEvent.click(screen.getByRole("button", { name: "Allow once" }));
    await userEvent.click(screen.getByRole("button", { name: "Always allow for this chat" }));
    await userEvent.click(screen.getByRole("button", { name: "Don’t allow" }));
    expect(onAnswer.mock.calls.map((c) => c[0])).toEqual(["once", "always", "deny"]);
  });

  it("keeps the technical detail behind Show details and has no buttons once answered", async () => {
    renderWithProviders(<ToolCard summary="Work out 1+1" name="calculator" args='{"expression":"1+1"}' status="done" result="1+1 = 2" />);
    expect(screen.queryByText(/expression/)).toBeNull();
    expect(screen.queryByRole("button", { name: "Allow once" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Show details" }));
    expect(screen.getByText(/expression/)).toBeTruthy();
    expect(screen.getByText("1+1 = 2")).toBeTruthy();
  });

  it("the stream store keeps one card per call and updates it as the call moves on", () => {
    useStreamStore.getState().begin("c");
    const base = { callId: "k1", name: "calculator", summary: "Work out 1+1", arguments: "{}", result: null };
    useStreamStore.getState().applyEvents([ev({ ...base, status: "asking" }), ev({ ...base, status: "running" })]);
    expect(useStreamStore.getState().streams.c.tools.map((t) => t.status)).toEqual(["running"]);
    useStreamStore.getState().applyEvents([ev({ ...base, status: "done", result: "2" }), ev({ ...base, callId: "k2", status: "asking" })]);
    expect(useStreamStore.getState().streams.c.tools.map((t) => `${t.callId}:${t.status}`)).toEqual(["k1:done", "k2:asking"]);
    // a tool step in the middle of a reply is not the end of the reply
    expect(useStreamStore.getState().streams.c.done).toBe(false);
    useStreamStore.getState().finish("c");
  });

  it("shows saved tool calls with how they ended, and hides the tool message itself", () => {
    const m = (over: Partial<Message>): Message => ({ id: "x", role: "assistant", parts: [], model: local, stats: null, reasoning: null, createdAt: "", ...over });
    const messages: Message[] = [
      m({ id: "u", role: "user", model: null, parts: [{ kind: "text", text: "read it" }] }),
      m({ id: "a", parts: [{ kind: "tool-call", id: "c1", name: "read_file", summary: "Read D:\\a.txt", arguments: "{}" }] }),
      m({ id: "t", role: "tool", model: null, parts: [{ kind: "tool-result", callId: "c1", name: "read_file", status: "declined", content: "The person declined." }] }),
      m({ id: "b", parts: [{ kind: "text", text: "OK, I won't." }] }),
    ];
    renderWithProviders(<MessageList messages={messages} model={local} />);
    expect(screen.getByText("Read D:\\a.txt")).toBeTruthy();
    expect(screen.getByText("You said no")).toBeTruthy();
    expect(screen.getByText("OK, I won't.")).toBeTruthy();
    expect(screen.queryByText("The person declined.")).toBeNull();
    // the middle answer (with a tool call) can't be "written again"; the last one can be only when a handler is given
    expect(screen.queryByRole("button", { name: "Write this answer again" })).toBeNull();
  });

  it("a live card waiting for an answer sends the choice for that call", async () => {
    const onToolAnswer = vi.fn();
    const stream = { chatId: "c", messageId: "m", user: { text: "", files: [] }, text: "", reasoning: "", startedAt: 0, thoughtSecs: null, done: false, error: null, tools: [{ callId: "k9", name: "current_time", summary: "Check the date and time", arguments: "{}", status: "asking" as const, result: null }] };
    renderWithProviders(<MessageList messages={[]} model={local} stream={stream} onToolAnswer={onToolAnswer} />);
    await userEvent.click(screen.getByRole("button", { name: "Allow once" }));
    expect(onToolAnswer).toHaveBeenCalledWith("k9", "once");
  });
});

describe("the Python card (P42)", () => {
  const code = "import numpy as np\nprint(np.arange(5).sum())";
  it("shows the whole code, asks every time and offers no \"Always allow\"", async () => {
    const onAnswer = vi.fn();
    renderWithProviders(<ToolCard summary="Run this Python code (no internet, no access to your files)" name="run_python" args={JSON.stringify({ code })} status="asking" callId="k" chatId="c" onAnswer={onAnswer} />);
    expect(screen.getByLabelText("The Python code").textContent).toBe(code);
    expect(screen.queryByRole("button", { name: "Always allow for this chat" })).toBeNull();
    await userEvent.click(screen.getByRole("button", { name: "Allow once" }));
    await userEvent.click(screen.getByRole("button", { name: "Don’t allow" }));
    expect(onAnswer.mock.calls.map((c) => c[0])).toEqual(["once", "deny"]);
    expect(await screen.findByText("The code can't see any of your files.")).toBeTruthy();
  });
});
