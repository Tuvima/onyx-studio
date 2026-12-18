import { describe, expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import * as api from "../../lib/api";
import { compareMessage, saveChat, getChat, selectBranch, localModel } from "../../lib/api";
import type { ChatEvent } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { ModelPicker } from "../../components/ModelPicker";
import { TWO_LOCAL_MODELS } from "./compareRules";
import { CompareView, type CompareColumn } from "./CompareView";
import { ToolCard } from "./ToolCard";
import { useStreamStore } from "./streamStore";

const col = (over: Partial<CompareColumn>): CompareColumn => ({ name: "A", cloud: false, text: "hello", done: true, error: null, stats: { tokens: 10, tokS: 120, ttftS: 0.4 }, messageId: "m1", ...over });
const ev = (side: number, over: Partial<ChatEvent>): ChatEvent => ({ chatId: "c", messageId: `m${side}`, delta: "", reasoningDelta: "", done: false, stats: null, error: null, side, ...over });

describe("Compare", () => {
  it("shows speed and cost for each answer, and Keep this one reports which", async () => {
    const onKeep = vi.fn();
    renderWithProviders(<CompareView columns={[col({ name: "Local model" }), col({ name: "Cloud model", cloud: true, messageId: "m2", text: "second" })]} onKeep={onKeep} note="They took turns." />);
    expect(screen.getByText("They took turns.")).toBeTruthy();
    expect(screen.getByText("Free · runs on this PC")).toBeTruthy();
    expect(screen.getByText("Paid · leaves this PC")).toBeTruthy();
    expect(screen.getAllByText(/tokens\/s · first words after 0.4 s/)).toHaveLength(2);
    expect(screen.getByText(/Cost: charged by your provider/)).toBeTruthy();
    await userEvent.click(screen.getAllByRole("button", { name: "Keep this one" })[1]);
    expect(onKeep).toHaveBeenCalledWith("m2");
  });

  it("stacks on narrow screens and goes side by side from 900 px", () => {
    renderWithProviders(<CompareView columns={[col({}), col({})]} />);
    const grid = screen.getAllByRole("article")[0].parentElement as HTMLElement;
    expect(grid.className).toContain("grid-cols-1");
    expect(grid.className).toContain("min-[900px]:grid-cols-2");
  });

  it("has no Keep button while an answer is still being written, and says when a side failed", () => {
    renderWithProviders(<CompareView columns={[col({ messageId: null, done: false, text: "wri" }), col({ error: { message: "That model is busy.", fix: null, details: null }, text: "", messageId: null })]} onKeep={vi.fn()} />);
    expect(screen.queryByRole("button", { name: "Keep this one" })).toBeNull();
    expect(screen.getByText("That model is busy.")).toBeTruthy();
  });

  it("the stream store keeps the two sides apart and finishes when both are done", () => {
    useStreamStore.getState().beginCompare("c");
    useStreamStore.getState().applyEvents([ev(0, { delta: "one " }), ev(1, { delta: "two" }), ev(0, { delta: "more", done: true })]);
    const s = useStreamStore.getState().streams.c;
    expect(s.sides?.[0].text).toBe("one more");
    expect(s.sides?.[1].text).toBe("two");
    expect(s.text).toBe("");
    expect(s.done).toBe(false);
    useStreamStore.getState().applyEvents([ev(1, { done: true, stats: { tokens: 2, tokS: 5, ttftS: 1 } })]);
    expect(useStreamStore.getState().streams.c.done).toBe(true);
    expect(useStreamStore.getState().streams.c.sides?.[1].stats?.tokS).toBe(5);
    useStreamStore.getState().finish("c");
  });

  it("keeps both answers as versions, and Keep this one switches to the other", async () => {
    const chat = await saveChat({ id: "", title: "New chat", projectId: null, createdAt: "", updatedAt: "", model: localModel("m"), messages: [] });
    const out = await compareMessage(chat.id, [{ kind: "text", text: "which?" }], { provider: "openai", model: "gpt-4o" });
    const [a, b] = out.answers.map((x) => x.message!);
    expect(a.parentId).toBe(b.parentId);
    const shown = await getChat(chat.id);
    expect(shown.messages.at(-1)?.id).toBe(a.id);
    expect(shown.messages.at(-1)?.siblings).toEqual([a.id, b.id]);
    const kept = await selectBranch(chat.id, b.id);
    expect(kept.messages.at(-1)?.id).toBe(b.id);
  });
});

describe("Compare with… on this PC", () => {
  it("shows models on this PC greyed out with the reason", async () => {
    const local = vi.spyOn(api, "listLocalModels").mockResolvedValue([{ id: "a", file: "a.gguf", path: "/a", size: 1, catalogId: null }, { id: "b", file: "b.gguf", path: "/b", size: 1, catalogId: null }]);
    const picked = vi.fn();
    const chatModel = localModel("a");
    renderWithProviders(<ModelPicker value={chatModel} onChange={picked} unavailable={(ref) => (chatModel.provider === "local" && ref.provider === "local" ? TWO_LOCAL_MODELS : null)} />);
    await userEvent.click(screen.getByRole("button", { name: /a.gguf|Choose a model|a\b/ }));
    const options = await screen.findAllByRole("option");
    expect(options).toHaveLength(2);
    for (const o of options) {
      expect(o.getAttribute("aria-disabled")).toBe("true");
      expect(o.textContent).toContain("Comparing two models on this PC comes in a later update. You can compare with a cloud model or a model on another PC.");
      expect(o.querySelector("button")).toBeNull();
    }
    expect(picked).not.toHaveBeenCalled();
    local.mockRestore();
  });

  it("is refused by the PC's own check text for two local models", () => {
    expect(TWO_LOCAL_MODELS).toBe("Comparing two models on this PC comes in a later update. You can compare with a cloud model or a model on another PC.");
  });
});

describe("tool cards from a connection", () => {
  it("name the connection", () => {
    renderWithProviders(<ToolCard summary="Use read from Notes" name="mcp_ab_read" args="{}" status="asking" server="Notes" onAnswer={vi.fn()} />);
    expect(screen.getByText(/From the connection “Notes”/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Allow once" })).toBeTruthy();
  });
});
