import type { ReactNode } from "react";
import { cx } from "./cx";

export type BadgeTone = "neutral" | "ember" | "ok" | "warn" | "error";

export interface BadgeProps {
  tone?: BadgeTone;
  /** Always pair colour with an icon or a word; never colour alone. */
  icon?: ReactNode;
  className?: string;
  children: ReactNode;
}

const tones: Record<BadgeTone, string> = {
  neutral: "bg-stone-850 text-text-secondary",
  ember: "bg-ember-500/15 text-ember-400",
  ok: "bg-ok/15 text-ok",
  warn: "bg-ember-300/15 text-ember-300",
  error: "bg-error/15 text-error",
};

/** A small pill: fit tags, "Paid · leaves this PC", source labels. */
export function Badge({ tone = "neutral", icon, className, children }: BadgeProps) {
  return (
    <span className={cx("inline-flex items-center gap-1 whitespace-nowrap rounded-full px-2 py-0.5 text-xs font-semibold", tones[tone], className)}>
      {icon}
      {children}
    </span>
  );
}

/** Alias: some screens call these pills. */
export const Pill = Badge;
