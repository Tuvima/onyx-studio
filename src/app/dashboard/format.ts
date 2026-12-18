import type { Metrics, ServerState } from "../../lib/api";

const MIB_PER_GB = 1024;

/** Whole tokens per second, or a dash before the first reply. */
export function formatTokensPerSecond(tokS: number | null): string {
  return tokS === null ? "—" : String(Math.round(tokS));
}

/** "About 150 words a second" from tokens per second (roughly 0.75 words per token, to the nearest 10). */
export function wordsPerSecondNote(tokS: number | null): string {
  if (tokS === null) return "No reply yet";
  return `About ${Math.round((tokS * 0.75) / 10) * 10} words a second`;
}

/** "0.13 s", or a dash before the first word. */
export function formatSeconds(s: number | null): string {
  return s === null ? "—" : `${s.toFixed(2)} s`;
}

/** A 0 to 1 rate as a whole percentage, or a dash. */
export function formatRate(rate: number | null): string {
  return rate === null ? "—" : `${Math.round(rate * 100)}%`;
}

/** Share of the conversation memory in use. Shows "<1%" for tiny but non-zero use, as the mockup does. */
export function formatContextShare(used: number, capacity: number): string {
  if (capacity <= 0 || used <= 0) return "0%";
  const pct = (used / capacity) * 100;
  return pct < 1 ? "<1%" : `${Math.round(pct)}%`;
}

/** Mebibytes as gigabytes for the card: 16303 MiB → "15.9 GB". */
export function formatMib(mib: number): string {
  return `${(mib / MIB_PER_GB).toFixed(1)} GB`;
}

/** Whole-number share of `part` in `total`, 0 when there is nothing to share. */
export function sharePercent(part: number, total: number): number {
  return total > 0 ? Math.round((part / total) * 100) : 0;
}

/** Graphics-card memory: used and free, as percentages of the card's total. */
export function vramSplit(m: Pick<Metrics, "vramUsedMib" | "vramTotalMib">) {
  const used = Math.min(100, sharePercent(m.vramUsedMib, m.vramTotalMib));
  const freeMib = Math.max(0, m.vramTotalMib - m.vramUsedMib);
  return { usedPct: used, freeMib };
}

/** Plain-language line for the server state, used under the screen title. */
export function describeState(state: ServerState): string {
  switch (state) {
    case "running":
      return "running";
    case "starting":
      return "starting";
    case "asleep":
      return "asleep (it wakes up when you chat)";
    case "crashed":
      return "stopped after an error";
    case "external":
      return "running (started outside Onyx Studio)";
    default:
      return "stopped";
  }
}

/** The address other apps use to reach Basalt. */
export function baseUrlFor(port: number | null): string | null {
  return port === null ? null : `http://127.0.0.1:${port}/v1`;
}

/** A copyable curl command that asks the running model a question. */
export function curlExample(baseUrl: string, alias: string): string {
  return [
    `curl ${baseUrl}/chat/completions \\`,
    `  -H "Content-Type: application/json" \\`,
    `  -d '{"model": "${alias}", "messages": [{"role": "user", "content": "Hello"}]}'`,
  ].join("\n");
}

/** The model name the API expects in requests: the alias in the Basalt config, else the running model's name. */
export function aliasFrom(config: Record<string, unknown> | undefined, fallback: string | null): string | null {
  const models = config?.models;
  if (Array.isArray(models) && models.length > 0 && typeof models[0] === "object" && models[0] !== null) {
    const alias = (models[0] as Record<string, unknown>).alias;
    if (typeof alias === "string" && alias.length > 0) return alias;
  }
  return fallback;
}

/** "About 150 words a second" from a measured words-per-second figure (nearest 10, never below 10). */
export function wordsNote(wordsPerSecond: number): string {
  return `About ${Math.max(10, Math.round(wordsPerSecond / 10) * 10)} words a second`;
}

/** Why "Test my speed" can't run right now (plain words), or null when it can. */
export function speedTestBlocker(state: string | undefined, replyStreaming: boolean): string | null {
  if (state === "asleep") return "Your AI is asleep. Send a chat message to wake it, then test.";
  if (state !== "running") return "Start your AI first, then test its speed.";
  if (replyStreaming) return "Wait for the reply that is being written to finish.";
  return null;
}
