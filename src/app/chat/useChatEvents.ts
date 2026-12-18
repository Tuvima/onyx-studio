import { useEffect } from "react";
import { onChat } from "../../lib/api";
import { createEventBatcher } from "./batcher";
import { useStreamStore } from "./streamStore";

/** Listens to `onyx://chat` once for the whole app and feeds the stream store in 50 ms batches. */
export function useChatEvents() {
  useEffect(() => {
    const batcher = createEventBatcher((events) => useStreamStore.getState().applyEvents(events), 50);
    let off: (() => void) | undefined;
    let cancelled = false;
    void onChat((e) => batcher.push(e)).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
      batcher.dispose();
    };
  }, []);
}
