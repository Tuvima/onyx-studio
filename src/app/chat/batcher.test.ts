import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ChatEvent } from "../../lib/api";
import { createEventBatcher } from "./batcher";
import { useStreamStore } from "./streamStore";

const ev = (delta: string, extra: Partial<ChatEvent> = {}): ChatEvent => ({ chatId: "c1", messageId: "m1", delta, reasoningDelta: "", done: false, stats: null, error: null, ...extra });

describe("event batcher", () => {
  beforeEach(() => vi.useFakeTimers());
  afterEach(() => vi.useRealTimers());

  it("hands over hundreds of tokens in a single flush every 50 ms", () => {
    const flushes: ChatEvent[][] = [];
    const b = createEventBatcher((events) => flushes.push(events), 50);
    for (let i = 0; i < 300; i++) b.push(ev("a"));
    expect(flushes).toHaveLength(0);
    vi.advanceTimersByTime(49);
    expect(flushes).toHaveLength(0);
    vi.advanceTimersByTime(1);
    expect(flushes).toHaveLength(1);
    expect(flushes[0]).toHaveLength(300);
    b.push(ev("b"));
    vi.advanceTimersByTime(50);
    expect(flushes).toHaveLength(2);
  });

  it("flushes at once when the answer is done", () => {
    const flushes: ChatEvent[][] = [];
    const b = createEventBatcher((events) => flushes.push(events), 50);
    b.push(ev("x"));
    b.push(ev("", { done: true }));
    expect(flushes).toHaveLength(1);
    expect(flushes[0]).toHaveLength(2);
  });
});

describe("stream store", () => {
  beforeEach(() => useStreamStore.setState({ streams: {}, thoughtSecs: {} }));

  it("applies a whole batch as ONE state update (one render, not one per token)", () => {
    useStreamStore.getState().begin("c1");
    let updates = 0;
    const off = useStreamStore.subscribe(() => (updates += 1));
    const batch = Array.from({ length: 200 }, (_, i) => ev(`w${i} `));
    useStreamStore.getState().applyEvents(batch);
    off();
    expect(updates).toBe(1);
    expect(useStreamStore.getState().streams.c1.text.startsWith("w0 w1 ")).toBe(true);
    expect(useStreamStore.getState().streams.c1.text.split(" ").length).toBe(201);
  });

  it("times how long the model thought before it started answering", () => {
    useStreamStore.getState().begin("c1", undefined, 1000);
    useStreamStore.getState().applyEvents([ev("", { reasoningDelta: "hmm" })], 2000);
    expect(useStreamStore.getState().streams.c1.thoughtSecs).toBeNull();
    useStreamStore.getState().applyEvents([ev("Hello")], 4200);
    expect(useStreamStore.getState().streams.c1.thoughtSecs).toBe(3);
    useStreamStore.getState().finish("c1", "m1");
    expect(useStreamStore.getState().thoughtSecs.m1).toBe(3);
    expect(useStreamStore.getState().streams.c1).toBeUndefined();
  });

  it("ignores events for chats this screen did not start", () => {
    useStreamStore.getState().applyEvents([ev("x", { chatId: "other" })]);
    expect(useStreamStore.getState().streams.other).toBeUndefined();
  });
});
