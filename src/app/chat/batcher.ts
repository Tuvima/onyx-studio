import type { ChatEvent } from "../../lib/api";

/**
 * Collects streamed chat events and hands them over in one go at most every `ms` milliseconds
 * (default 50), so the screen renders per batch, never per token. A `done` or error event
 * flushes at once so the end of an answer is never held back.
 */
export function createEventBatcher(onFlush: (events: ChatEvent[]) => void, ms = 50) {
  let buffer: ChatEvent[] = [];
  let timer: ReturnType<typeof setTimeout> | null = null;

  function flush() {
    if (timer !== null) {
      clearTimeout(timer);
      timer = null;
    }
    if (buffer.length === 0) return;
    const events = buffer;
    buffer = [];
    onFlush(events);
  }

  return {
    push(event: ChatEvent) {
      buffer.push(event);
      if (event.done || event.error) flush();
      else if (timer === null) timer = setTimeout(flush, ms);
    },
    flush,
    dispose() {
      if (timer !== null) clearTimeout(timer);
      timer = null;
      buffer = [];
    },
  };
}
