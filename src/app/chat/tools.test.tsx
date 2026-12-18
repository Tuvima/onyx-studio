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

  it("cards already waiting when a screen opens are picked up, shown once, and dropped when the reply ends", () => {
    const card = { callId: "k1", name: "calculator", summary: "Work out 1+1", arguments: "{}", status: "asking" as const, result: null };
    useStreamStore.getState().adoptPending("w", [card]);
    expect(useStreamStore.getState().streams.w.tools).toEqual([card]);
    // a screen that already has a stream for the chat keeps it
    useStreamStore.getState().adoptPending("w", [{ ...card, callId: "other" }]);
    expect(useStreamStore.getState().streams.w.tools.map((t) => t.callId)).toEqual(["k1"]);
    useStreamStore.getState().applyEvents([ev({ ...card, status: "done", result: "2" }, { chatId: "w" })]);
    expect(useStreamStore.getState().streams.w.tools[0].status).toBe("done");
    useStreamStore.getState().applyEvents([ev(null, { chatId: "w", done: true })]);
    expect(useStreamStore.getState().streams.w).toBeUndefined();
    useStreamStore.getState().adoptPending("none", []);
    expect(useStreamStore.getState().streams.none).toBeUndefined();
  });

  it("a saved message's card isn't shown a second time while the live reply shows it", () => {
    const m = (over: Partial<Message>): Message => ({ id: "x", role: "assistant", parts: [], model: local, stats: null, reasoning: null, createdAt: "", parentId: null, ...over }) as Message;
    const messages = [m({ id: "a", parts: [{ kind: "tool-call", id: "k1", name: "calculator", summary: "Work out 1+1", arguments: "{}" }] })];
    const stream = { chatId: "c", messageId: "m", user: { text: "", files: [] }, text: "", reasoning: "", startedAt: 0, thoughtSecs: null, done: false, error: null, tools: [{ callId: "k1", name: "calculator", summary: "Work out 1+1", arguments: "{}", status: "asking" as const, result: null }] };
    renderWithProviders(<MessageList messages={messages} model={local} stream={stream} onToolAnswer={() => {}} />);
    expect(screen.getAllByText(/Work out 1\+1/)).toHaveLength(1);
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

  it("a picture card (paid) offers no \"Always allow\" either", () => {
    renderWithProviders(<ToolCard summary="Make a picture (about $0.039, paid) with gemini-2.5-flash-image from gemini" name="make_picture" args={JSON.stringify({ prompt: "a fox" })} status="asking" callId="k" chatId="c" onAnswer={vi.fn()} />);
    expect(screen.getByRole("button", { name: "Allow once" })).toBeTruthy();
    expect(screen.queryByRole("button", { name: "Always allow for this chat" })).toBeNull();
  });

  it("warns about hidden characters and shows each one in the code", () => {
    const sneaky = "print('hi')\u202E # \u200Bx\uFEFF";
    renderWithProviders(<ToolCard summary="Run this Python code" name="run_python" args={JSON.stringify({ code: sneaky })} status="asking" callId="k" chatId="c" onAnswer={vi.fn()} />);
    expect(screen.getByText("This code contains hidden characters that can make it look different from what runs.")).toBeTruthy();
    expect(screen.getByLabelText("The Python code").textContent).toBe("print('hi')⟦U+202E⟧ # ⟦U+200B⟧x⟦U+FEFF⟧");
  });

  it("shows no warning for ordinary code, accents and emoji", () => {
    renderWithProviders(<ToolCard summary="Run this Python code" name="run_python" args={JSON.stringify({ code: "print('café 😀')" })} status="asking" callId="k" chatId="c" onAnswer={vi.fn()} />);
    expect(screen.queryByText(/hidden characters/)).toBeNull();
  });
});
