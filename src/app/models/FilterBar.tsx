import { Check, X } from "lucide-react";
import { cx } from "../../components";
import { isMobile } from "../../lib/api";
import { ABILITY_HELP, ABILITY_LABELS } from "./modelRows";
import { CAPABILITIES, FIT_OPTIONS, SIZE_OPTIONS, SOURCE_OPTIONS, activePills, removePill } from "./modelFilters";
import type { Filters } from "./modelFilters";

/** A small segmented control (one option on). */
export function Seg<T extends string>({ label, options, value, onChange, big }: { label: string; options: { id: T; label: string }[]; value: T; onChange: (v: T) => void; big?: boolean }) {
  return (
    <div role="radiogroup" aria-label={label} className={cx("flex p-0.5", big ? "w-full rounded-[10px] bg-stone-850" : "rounded-lg border border-stone-850 bg-stone-900")}>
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

const SELECT = "h-[30px] rounded-[7px] border border-stone-700 bg-stone-900 px-1.5 text-xs text-stone-50";

export interface FilterBarProps {
  filters: Filters;
  onFilters: (f: Filters) => void;
  query: string;
  onQuery: (q: string) => void;
  makers: string[];
  shown: number;
  total: number;
  onClear: () => void;
  hasCopies: boolean;
}

/** Desktop filter bar: search, Size, Fit, Maker, Source, abilities, then the active filters with × and the count. */
export function FilterBar({ filters, onFilters, query, onQuery, makers, shown, total, onClear, hasCopies }: FilterBarProps) {
  return (
    <div role="search" aria-label="Filter models" className="flex flex-col gap-2 border-b border-stone-850 px-5 pb-2.5">
      {/* Each label stays with its control, so a narrow list wraps whole groups instead of leaving a label behind. */}
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <label htmlFor="model-search" className="sr-only">
          Search models
        </label>
        <input id="model-search" type="search" value={query} onChange={(e) => onQuery(e.target.value)} placeholder="Search name or maker" className="h-8 min-w-40 flex-[1_1_180px] rounded-[7px] border border-stone-700 bg-stone-900 px-2.5 text-[13px] text-stone-50" />
        <span className="inline-flex items-center gap-1.5">
          <span className="text-xs text-text-secondary">Size</span>
          <Seg label="Size" options={SIZE_OPTIONS} value={filters.size} onChange={(size) => onFilters({ ...filters, size })} />
        </span>
        <span className="inline-flex items-center gap-1.5">
          <label htmlFor="fit-s" className="text-xs text-text-secondary">Fit</label>
          <select id="fit-s" value={filters.fit} onChange={(e) => onFilters({ ...filters, fit: e.target.value as Filters["fit"] })} className={SELECT}>
            {FIT_OPTIONS.map((o) => (
              <option key={o.id} value={o.id}>{o.label}</option>
            ))}
          </select>
        </span>
        <span className="inline-flex items-center gap-1.5">
          <label htmlFor="maker-s" className="text-xs text-text-secondary">Maker</label>
          <select id="maker-s" value={filters.maker} onChange={(e) => onFilters({ ...filters, maker: e.target.value })} className={SELECT}>
            <option value="any">Any maker</option>
            {makers.map((m) => (
              <option key={m} value={m}>{m}</option>
            ))}
          </select>
        </span>
      </div>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
        <span className="inline-flex items-center gap-1.5">
          <span className="text-xs text-text-secondary">Source</span>
          <Seg label="Source" options={SOURCE_OPTIONS} value={filters.source} onChange={(source) => onFilters({ ...filters, source })} />
        </span>
        {hasCopies ? (
          <label className="inline-flex cursor-pointer items-center gap-1.5 text-xs text-stone-200">
            <input type="checkbox" checked={filters.hideCopies} onChange={(e) => onFilters({ ...filters, hideCopies: e.target.checked })} className="size-3.5 accent-ember-500" />
            Hide community copies
          </label>
        ) : null}
        <span className="inline-flex flex-wrap items-center gap-1.5">
          <span className="text-xs text-text-secondary">Can</span>
          <CapChips filters={filters} onChange={onFilters} />
        </span>
      </div>
      <div className="flex min-h-[26px] flex-wrap items-center gap-1.5">
        <Pills filters={filters} query={query} onFilters={onFilters} onQuery={onQuery} onClear={onClear} />
        <span role="status" className="ml-auto text-xs text-text-secondary">
          <strong className="font-semibold text-stone-50">{shown}</strong> of {total} models
        </span>
      </div>
    </div>
  );
}
