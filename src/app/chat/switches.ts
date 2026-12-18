import type { Message, ModelRef } from "../../lib/api";

const same = (a: ModelRef | null, b: ModelRef | null) => !!a && !!b && a.provider === b.provider && a.model === b.model;

export interface SwitchPoints {
  /** Message id -> the model the chat switched to just before that message. */
  before: Map<string, ModelRef>;
  /** Set when the chat's current model differs from the last answer's model. */
  trailing: ModelRef | null;
}

/**
 * Where to show the "Switched to …" divider: between two answers written by different models,
 * and at the end when the model was changed after the last answer.
 */
export function findSwitchPoints(messages: Message[], current: ModelRef | null): SwitchPoints {
  const before = new Map<string, ModelRef>();
  let last: ModelRef | null = null;
  for (const m of messages) {
    if (m.role !== "assistant" || !m.model) continue;
    if (last && !same(last, m.model)) before.set(m.id, m.model);
    last = m.model;
  }
  return { before, trailing: last && current && !same(last, current) ? current : null };
}
