import { useId } from "react";
import type { Ability } from "../../lib/api";
import { ABILITY_HELP, ABILITY_LABELS } from "./modelRows";

/** A capability chip (Vision, Video, Reasoning, Tools, Long context) with a plain-words tooltip on hover and focus. */
export function AbilityChip({ ability }: { ability: Ability }) {
  const tip = useId();
  return (
    <li className="group relative">
      <span tabIndex={0} aria-describedby={tip} className="inline-block cursor-help rounded-full bg-stone-850 px-2.5 py-0.5 text-xs text-stone-200 outline-none focus-visible:ring-2 focus-visible:ring-ember-500">
        {ABILITY_LABELS[ability]}
      </span>
      <span
        id={tip}
        role="tooltip"
        className="pointer-events-none absolute left-0 top-full z-10 mt-1 hidden w-56 rounded-lg border border-stone-700 bg-stone-900 p-2 text-xs text-stone-200 shadow-lg group-focus-within:block group-hover:block"
      >
        {ABILITY_HELP[ability]}
      </span>
    </li>
  );
}
