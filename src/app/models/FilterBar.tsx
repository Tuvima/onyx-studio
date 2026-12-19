import { useEffect, useRef, useState } from "react";
import { Check, SlidersHorizontal, X } from "lucide-react";
import { cx } from "../../components";
import { isMobile } from "../../lib/api";
import { ABILITY_HELP, ABILITY_LABELS } from "./modelRows";
import { CAPABILITIES, FIT_OPTIONS, SIZE_OPTIONS, SOURCE_OPTIONS, activePills, removePill } from "./modelFilters";
import type { Filters } from "./modelFilters";

/** A small segmented control (one option on). */
export function Seg<T extends string>({ label, options, value, onChange, big, wrap }: { label: string; options: { id: T; label: string }[]; value: T; onChange: (v: T) => void; big?: boolean; wrap?: boolean }) {
  return (
    <div role="radiogroup" aria-label={label} className={cx("flex p-0.5", wrap && "flex-wrap", big ? "w-full rounded-[10px] bg-stone-850" : "rounded-lg border border-stone-850 bg-stone-900")}>
      {options.map((o) => (
        <button
          key={o.id}
          type="button"
          role="radio"
          aria-checked={value === o.id}
          onClick={() => onChange(o.id)}
          className={cx(
            "cursor-pointer whitespace-nowrap border-0",
            big ? "h-11 min-w-0 flex-1 rounded-lg px-0.5 text-[13px]" : "h-[26px] rounded-md px-2.5 text-xs",
            value === o.id ? cx("font-semibold text-stone-50", big ? "bg-stone-700 shadow-[0_1px_2px_rgba(0,0,0,0.3)]" : "bg-stone-800") : "bg-transparent text-stone-200 hover:text-stone-50",
          )}
        >
          {o.label}
        </button>
      ))}
    </div>
  );
}

export function CapChips({ filters, onChange, big }: { filters: Filters; onChange: (f: Filters) => void; big?: boolean }) {
  return (
    <div role="group" aria-label="Can do" className="flex flex-wrap gap-1">
      {CAPABILITIES.map((c) => {
        const on = filters.caps.includes(c);
        return (
          <button
            key={c}
            type="button"
            title={ABILITY_HELP[c]}
            aria-pressed={on}
            onClick={() => onChange({ ...filters, caps: on ? filters.caps.filter((x) => x !== c) : [...filters.caps, c] })}
            className={cx("cursor-pointer rounded-full border text-xs", big ? "h-11 px-4 text-sm" : "h-[26px] px-2.5", on ? "border-ember-500 bg-ember-500 font-semibold text-stone-950" : "border-stone-700 bg-transparent text-stone-200 hover:bg-stone-900")}
          >
            {big && on ? <Check size={14} aria-hidden="true" className="-ml-0.5 mr-1 inline align-[-2px]" /> : null}
            {ABILITY_LABELS[c]}
          </button>
        );
      })}
    </div>
  );
}

/** The active filters with ×. `big` (phones): each pill is one button with a 44 px tall touch area. */
export function Pills({ filters, query, onFilters, onQuery, onClear, big }: { filters: Filters; query: string; onFilters: (f: Filters) => void; onQuery: (q: string) => void; onClear: () => void; big?: boolean }) {
  const pills = activePills(filters, query, big && isMobile());
  const remove = (id: string) => (id === "q" ? onQuery("") : onFilters(removePill(filters, id)));
  return (
    <>
      {pills.map((p) =>
        big ? (
          <button
            key={p.id}
            type="button"
            aria-label={`Remove filter ${p.label}`}
            onClick={() => remove(p.id)}
            className="relative inline-flex h-[30px] shrink-0 cursor-pointer items-center gap-1.5 whitespace-nowrap rounded-full border border-[#7a3d0a] bg-[#3a2716] px-3 text-[13px] text-[#ffd8b0] after:absolute after:inset-x-0 after:-inset-y-[7px] after:content-['']"
          >
            {p.label}
            <X size={13} aria-hidden="true" />
          </button>
        ) : (
          <span key={p.id} className="inline-flex h-6 items-center gap-0.5 rounded-full border border-[#7a3d0a] bg-[#3a2716] pl-2 pr-0.5 text-xs text-[#ffd8b0]">
            {p.label}
            <button type="button" aria-label={`Remove filter ${p.label}`} onClick={() => remove(p.id)} className="inline-flex size-6 cursor-pointer items-center justify-center rounded-full border-0 bg-transparent text-[#ffd8b0]">
              <X size={11} aria-hidden="true" />
            </button>
          </span>
        ),
      )}
      {pills.length > 0 ? (
        <button type="button" onClick={onClear} className={cx("shrink-0 cursor-pointer whitespace-nowrap border-0 bg-transparent px-1.5 text-ember-400", big ? "h-11 text-[13px]" : "h-6 text-xs")}>
          Clear all
        </button>
      ) : null}
    </>
  );
}

const SELECT = "h-8 rounded-[7px] border border-stone-700 bg-stone-900 px-1.5 text-xs text-stone-50";

export interface FiltersButtonProps {
  filters: Filters;
  onFilters: (f: Filters) => void;
  makers: string[];
  hasCopies: boolean;
  onClear: () => void;
}

/** The Filters button with the number of filters on; it opens the filter controls in a small panel under it. */
export function FiltersButton({ filters, onFilters, makers, hasCopies, onClear }: FiltersButtonProps) {
  const [open, setOpen] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const on = activePills(filters, "").length;
  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (root.current && !root.current.contains(e.target as Node)) setOpen(false);
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== "Escape") return;
      setOpen(false);
      trigger.current?.focus();
    };
    document.addEventListener("mousedown", onDown);
    document.addEventListener("keydown", onKey);
    return () => {
      document.removeEventListener("mousedown", onDown);
      document.removeEventListener("keydown", onKey);
    };
  }, [open]);
  return (
    <div ref={root} className="relative">
      <button
        ref={trigger}
        type="button"
        aria-haspopup="dialog"
        aria-expanded={open}
        aria-label={`Filters, ${on} on`}
        onClick={() => setOpen(!open)}
        className="inline-flex h-7 cursor-pointer items-center gap-1.5 rounded-[7px] border border-stone-700 bg-transparent px-2 text-xs text-stone-200 hover:bg-stone-850"
      >
        <SlidersHorizontal size={13} aria-hidden="true" />
        {on > 0 ? <span aria-hidden="true">{on}</span> : "Filters"}
      </button>
      {open ? (
        <div role="dialog" aria-label="Filters" className="absolute right-0 top-full z-20 mt-2 flex w-[min(360px,calc(100vw-32px))] flex-col gap-3 rounded-xl border border-stone-700 bg-stone-900 p-3.5 shadow-[0_16px_40px_rgba(0,0,0,0.45)]">
          <div className="flex flex-col gap-1.5">
            <span className="text-xs text-text-secondary">Size</span>
            <Seg wrap label="Size" options={SIZE_OPTIONS} value={filters.size} onChange={(size) => onFilters({ ...filters, size })} />
          </div>
          <div className="flex flex-col gap-1.5">
            <span className="text-xs text-text-secondary">Source</span>
            <Seg wrap label="Source" options={SOURCE_OPTIONS} value={filters.source} onChange={(source) => onFilters({ ...filters, source })} />
          </div>
          <div className="flex gap-3">
            <span className="flex min-w-0 flex-1 flex-col gap-1.5">
              <label htmlFor="fit-s" className="text-xs text-text-secondary">Fit</label>
              <select id="fit-s" value={filters.fit} onChange={(e) => onFilters({ ...filters, fit: e.target.value as Filters["fit"] })} className={SELECT}>
                {FIT_OPTIONS.map((o) => (
                  <option key={o.id} value={o.id}>{o.label}</option>
                ))}
              </select>
            </span>
            <span className="flex min-w-0 flex-1 flex-col gap-1.5">
              <label htmlFor="maker-s" className="text-xs text-text-secondary">Maker</label>
              <select id="maker-s" value={filters.maker} onChange={(e) => onFilters({ ...filters, maker: e.target.value })} className={SELECT}>
                <option value="any">Any maker</option>
                {makers.map((m) => (
                  <option key={m} value={m}>{m}</option>
                ))}
              </select>
            </span>
          </div>
          <div className="flex flex-col gap-1.5">
            <span className="text-xs text-text-secondary">Can</span>
            <CapChips filters={filters} onChange={onFilters} />
          </div>
          {hasCopies ? (
            <label className="inline-flex cursor-pointer items-center gap-1.5 text-xs text-stone-200">
              <input type="checkbox" checked={filters.hideCopies} onChange={(e) => onFilters({ ...filters, hideCopies: e.target.checked })} className="size-3.5 accent-ember-500" />
              Hide community copies
            </label>
          ) : null}
          <div className="flex justify-between">
            <button type="button" onClick={onClear} className="cursor-pointer border-0 bg-transparent px-0 text-xs text-ember-400">Clear all</button>
            <button type="button" onClick={() => setOpen(false)} className="cursor-pointer border-0 bg-transparent px-0 text-xs font-semibold text-stone-50">Done</button>
          </div>
        </div>
      ) : null}
    </div>
  );
}
