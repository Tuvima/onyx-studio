import { cx } from "./cx";

export interface ProgressProps {
  /** 0 to 100. Leave out for an animated "working" bar. */
  value?: number | null;
  /** Accessible name, e.g. "Downloading Gemma 4". */
  label: string;
  className?: string;
}

/** A thin ember progress bar. Anything slow shows one, with a Cancel nearby. */
export function Progress({ value, label, className }: ProgressProps) {
  const known = typeof value === "number";
  const pct = known ? Math.max(0, Math.min(100, value)) : 0;
  return (
    <div
      role="progressbar"
      aria-label={label}
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={known ? Math.round(pct) : undefined}
      className={cx("h-1.5 w-full overflow-hidden rounded-full bg-stone-800", className)}
    >
      <div
        className={cx("h-full rounded-full bg-ember-500", !known && "w-1/3 animate-[onyx-slide_1.4s_ease-in-out_infinite]")}
        style={known ? { width: `${pct}%` } : undefined}
      />
    </div>
  );
}
