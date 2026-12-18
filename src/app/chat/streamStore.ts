import { create } from "zustand";
import type { ChatEvent, ToolEvent } from "../../lib/api";
import type { ShownError } from "../../components/toError";
import { toShownError } from "../../components/toError";

/** An answer being written right now. */
export interface Stream {
  chatId: string;
  messageId: string | null;
  /** What the person just sent, shown until the saved chat includes it. */
  user: { text: string; files: Array<{ name: string; kind: "image" | "document" }> };
  text: string;
  reasoning: string;
  startedAt: number;
  /** Seconds spent thinking before the answer started (null until known). */
  thoughtSecs: number | null;
  done: boolean;
  error: ShownError | null;
  /** Tool cards of this reply, in the order the AI asked (P33). */
  tools: ToolEvent[];
  /** Picked up from the PC when the chat was opened mid-reply (nothing on this screen started it). */
  adopted?: boolean;
}

interface StreamState {
  streams: Record<string, Stream>;
  /** Seconds spent thinking, by finished message id (kept for this session only). */
  thoughtSecs: Record<string, number>;
  begin: (chatId: string, user?: Stream["user"], now?: number) => void;
  /** Applies a whole batch of events as ONE state update. */
  applyEvents: (events: ChatEvent[], now?: number) => void;
  /** Shows cards that were already waiting when this screen opened the chat (no-op when a stream exists). */
  adoptPending: (chatId: string, tools: ToolEvent[], now?: number) => void;
  fail: (chatId: string, error: unknown) => void;
  finish: (chatId: string, messageId?: string) => void;
}

export const useStreamStore = create<StreamState>((set) => ({
  streams: {},
  thoughtSecs: {},
  begin: (chatId, user = { text: "", files: [] }, now = Date.now()) =>
    set((s) => ({
      streams: { ...s.streams, [chatId]: { chatId, messageId: null, user, text: "", reasoning: "", startedAt: now, thoughtSecs: null, done: false, error: null, tools: [] } },
    })),
  applyEvents: (events, now = Date.now()) =>
    set((state) => {
      const streams = { ...state.streams };
      for (const e of events) {
        const cur = streams[e.chatId];
        if (!cur) continue; // not a chat this screen started
        const next: Stream = { ...cur, messageId: e.messageId || cur.messageId };
        next.text += e.delta;
        next.reasoning += e.reasoningDelta;
        if (next.thoughtSecs === null && next.reasoning !== "" && next.text !== "") {
          next.thoughtSecs = Math.max(1, Math.round((now - next.startedAt) / 1000));
        }
        if (e.tool) {
          const t = e.tool;
          const at = next.tools.findIndex((x) => x.callId === t.callId);
          next.tools = at < 0 ? [...next.tools, t] : next.tools.map((x, i) => (i === at ? t : x));
        }
        if (e.done) next.done = true;
        if (e.error) next.error = toShownError(e.error);
        streams[e.chatId] = next;
        if (cur.adopted && e.done && !e.error) delete streams[e.chatId];
      }
      return { streams };
    }),
  adoptPending: (chatId, tools, now = Date.now()) =>
    set((s) => {
      if (s.streams[chatId] || tools.length === 0) return s;
      return {
        streams: { ...s.streams, [chatId]: { chatId, messageId: null, user: { text: "", files: [] }, text: "", reasoning: "", startedAt: now, thoughtSecs: null, done: false, error: null, tools, adopted: true } },
      };
    }),
  fail: (chatId, error) =>
    set((s) => {
      const cur = s.streams[chatId];
      if (!cur) return s;
      return { streams: { ...s.streams, [chatId]: { ...cur, done: true, error: toShownError(error) } } };
    }),
  finish: (chatId, messageId) =>
    set((s) => {
      const { [chatId]: gone, ...rest } = s.streams;
      const secs = gone?.thoughtSecs;
      return { streams: rest, thoughtSecs: messageId && secs ? { ...s.thoughtSecs, [messageId]: secs } : s.thoughtSecs };
    }),
}));

/** The last message sent in each chat, so "Try again" can send it again. */
export const lastSends = new Map<string, { parts: import("../../lib/api").IncomingPart[]; user: Stream["user"] }>();
