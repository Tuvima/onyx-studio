import { describe, expect, it, vi } from "vitest";
import { screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { compareMessage, saveChat, getChat, selectBranch, localModel } from "../../lib/api";
import type { ChatEvent } from "../../lib/api";
import { renderWithProviders } from "../../test-utils";
import { CompareView, type CompareColumn } from "./CompareView";
import { ToolCard } from "./ToolCard";
import { useStreamStore } from "./streamStore";
import { bothReadyOnSeparateCards } from "../../components/routerModels";
import type { RouterSettings } from "../../lib/api";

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

describe("tool cards from a connection", () => {
  it("name the connection", () => {
    renderWithProviders(<ToolCard summary="Use read from Notes" name="mcp_ab_read" args="{}" status="asking" server="Notes" onAnswer={vi.fn()} />);
    expect(screen.getByText(/From the connection “Notes”/)).toBeTruthy();
    expect(screen.getByRole("button", { name: "Allow once" })).toBeTruthy();
  });
});

describe("Compare two models on this PC", () => {
  const member = (alias: string, gpu: number) => ({ id: alias, name: alias, alias, gpu });
  const router = (ready: ReturnType<typeof member>[], enabled = true): RouterSettings => ({ enabled, models: ready.map((r) => r.id), plan: { fitsTogether: true, ready, sleeping: [], maxLoaded: ready.length, parkMib: 0, message: "" } });
  it("is allowed only when both are ready on separate graphics cards", () => {
    expect(bothReadyOnSeparateCards(router([member("a", 0), member("b", 1)]), "a", "b")).toBe(true);
    expect(bothReadyOnSeparateCards(router([member("a", 0), member("b", 0)]), "a", "b")).toBe(false);
    expect(bothReadyOnSeparateCards(router([member("a", 0)]), "a", "b")).toBe(false);
    expect(bothReadyOnSeparateCards(router([member("a", 0), member("b", 1)], false), "a", "b")).toBe(false);
    expect(bothReadyOnSeparateCards(undefined, "a", "b")).toBe(false);
  });
});
