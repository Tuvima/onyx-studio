import type { MemorySplit } from "../../lib/api";
import { cx } from "../../components";
import { splitSegments } from "./advanced";

const COLOR = {
  gpuModel: "bg-ember-500",
  ramModel: "bg-stone-500",
  conversation: "bg-ember-300",
  free: "bg-stone-800",
} as const;

/** A small stacked bar: model on the card, model in RAM, conversation memory, free; plus one plain sentence. */
export function MemorySplitBar({ split }: { split: MemorySplit }) {
  const segments = splitSegments(split);
  return (
    <div className="flex flex-col gap-2" data-testid="memory-split">
      <div role="img" aria-label={split.sentence} className="flex h-3 w-full overflow-hidden rounded-full border border-stone-700 bg-stone-950">
        {segments.map((s) => (s.percent > 0 ? <span key={s.key} className={cx("h-full", COLOR[s.key])} style={{ width: `${s.percent}%` }} /> : null))}
      </div>
      <ul className="m-0 flex list-none flex-wrap gap-x-3 gap-y-1 p-0 text-xs text-text-secondary">
        {segments.map((s) => (
          <li key={s.key} className="inline-flex items-center gap-1.5">
            <span aria-hidden="true" className={cx("inline-block h-2 w-2 rounded-sm", COLOR[s.key])} />
            {s.label} {s.gb}
          </li>
        ))}
      </ul>
      <p className="m-0 leading-relaxed">{split.sentence}</p>
    </div>
  );
}
