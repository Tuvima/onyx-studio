import { useEffect } from "react";
import { ChevronRight, Search, SlidersHorizontal } from "lucide-react";
import { Button, cx, formatBytes } from "../../components";
import { Monogram } from "./ModelDetail";
import { FIT_DOT, FIT_SHORT, Tags, statusOf } from "./ModelsTable";
import { CapChips, Pills, Seg } from "./FilterBar";
import { SIZE_OPTIONS, SOURCE_OPTIONS, activePills } from "./modelFilters";
import type { Filters, SortCol } from "./modelFilters";
import type { ModelRow } from "./modelRows";

export const PHONE_SORTS: { id: SortCol | "best"; label: string }[] = [
  { id: "best", label: "Best for this PC" },
  { id: "downloads", label: "Most downloaded" },
  { id: "updated", label: "Recently updated" },
  { id: "size", label: "Size" },
  { id: "name", label: "Name" },
];

/** Narrow screens: the list only, one two-line row per model. */
export function PhoneList({ rows, onSelect }: { rows: ModelRow[]; onSelect: (id: string) => void }) {
  return (
    <ul aria-label="Models list" className="m-0 min-h-0 flex-1 list-none overflow-y-auto p-0">
      {rows.map((r) => {
        const status = statusOf(r);
        return (
          <li key={r.id} className="border-b border-stone-850">
            <button type="button" onClick={() => onSelect(r.id)} className="flex min-h-14 w-full cursor-pointer items-center gap-2.5 border-0 bg-transparent px-4 py-2 text-left text-inherit">
              <Monogram name={r.maker || r.name} />
              <span className="flex min-w-0 flex-1 flex-col gap-[3px]">
                <span className="flex items-center gap-1.5">
                  <span className="truncate text-[13px] font-semibold text-stone-50">{r.name}</span>
                  {status ? <span className={cx("shrink-0 text-[11px]", status.tone)}>{status.text}</span> : null}
                </span>
                <span className="flex items-center gap-1.5 overflow-hidden whitespace-nowrap text-xs text-text-secondary">
                  {r.maker} · {r.bytes > 0 ? formatBytes(r.bytes) : "–"}
                  {r.fit ? (
                    <>
                      <span aria-hidden="true" className={cx("size-[7px] rounded-full", FIT_DOT[r.fit])} />
                      {FIT_SHORT[r.fit]}
                    </>
                  ) : null}
                  {r.uploads.length > 1 ? <span>· {r.uploads.length} uploads</span> : null}
                </span>
              </span>
              <span className="flex shrink-0 flex-col items-end gap-[3px]">
                <Tags row={r} max={1} />
              </span>
              <ChevronRight size={14} aria-hidden="true" className="shrink-0 text-stone-500" />
            </button>
          </li>
        );
      })}
    </ul>
  );
}

export interface PhoneHeaderProps {
  query: string;
  onQuery: (q: string) => void;
  filters: Filters;
  onFilters: (f: Filters) => void;
  count: number;
  onOpenSheet: () => void;
  onClear: () => void;
}

/** Search, the Filters button (with how many are on), the pills and the count. */
export function PhoneFilterRow({ query, onQuery, filters, onFilters, count, onOpenSheet, onClear }: PhoneHeaderProps) {
  const on = activePills(filters, "").length;
  return (
    <div className="flex flex-col gap-2.5">
      <div className="flex items-center gap-2">
        <span className="relative flex min-w-0 flex-1 items-center">
          <label htmlFor="model-search" className="sr-only">
            Search models
          </label>
          <Search size={16} aria-hidden="true" className="pointer-events-none absolute left-3 text-text-secondary" />
          <input id="model-search" type="search" value={query} onChange={(e) => onQuery(e.target.value)} placeholder="Search models" className="h-11 w-full rounded-[10px] border-0 bg-stone-850 pl-9 pr-3 text-base text-stone-50" />
        </span>
        <button type="button" aria-haspopup="dialog" aria-label={`Filters, ${on} on`} onClick={onOpenSheet} className="inline-flex h-11 shrink-0 cursor-pointer items-center gap-2 rounded-[10px] border-0 bg-stone-850 px-3 text-sm font-medium text-stone-50">
          <SlidersHorizontal size={16} aria-hidden="true" />
          Filters
          {on > 0 ? <span aria-hidden="true" className="inline-flex h-5 min-w-5 items-center justify-center rounded-full bg-ember-500 px-1.5 text-xs font-bold text-stone-950">{on}</span> : null}
        </button>
      </div>
      <div aria-label="Active filters" className="-mx-4 flex items-center gap-1.5 overflow-x-auto px-4 [scrollbar-width:none]">
        <Pills filters={filters} query="" onFilters={onFilters} onQuery={onQuery} onClear={onClear} />
        <span role="status" className="ml-auto shrink-0 whitespace-nowrap pl-2 text-xs text-text-secondary">{count} models</span>
      </div>
    </div>
  );
}

export interface FilterSheetProps {
  open: boolean;
  onClose: () => void;
  filters: Filters;
  onFilters: (f: Filters) => void;
  makers: string[];
  count: number;
  sort: SortCol | "best";
  onSort: (s: SortCol | "best") => void;
  onReset: () => void;
}

const SELECT_ROW = "h-12 w-full rounded-xl border-0 bg-stone-850 px-3.5 text-[15px] text-stone-50";

/** The filters sheet: segmented Size and Source, ability chips, Maker and Sort by, and a "Show N models" button. */
export function FilterSheet({ open, onClose, filters, onFilters, makers, count, sort, onSort, onReset }: FilterSheetProps) {
  useEffect(() => {
    if (!open) return;
    const onKey = (e: KeyboardEvent) => e.key === "Escape" && onClose();
    document.addEventListener("keydown", onKey);
    return () => document.removeEventListener("keydown", onKey);
  }, [open, onClose]);
  if (!open) return null;
  return (
    <div className="fixed inset-0 z-40 flex flex-col justify-end bg-[rgba(8,9,11,0.66)]" onClick={onClose}>
      <div role="dialog" aria-modal="true" aria-labelledby="fs-h" onClick={(e) => e.stopPropagation()} className="flex max-h-[86%] flex-col rounded-t-[20px] bg-stone-900 shadow-[0_-1px_0_var(--color-stone-700),0_-12px_32px_rgba(0,0,0,0.4)]">
        <div className="flex flex-none flex-col items-center px-2 pt-2">
          <span aria-hidden="true" className="h-[5px] w-9 rounded-full bg-stone-600" />
          <div className="grid h-12 grid-cols-3 items-center self-stretch">
            <button type="button" onClick={onReset} className="h-11 cursor-pointer justify-self-start border-0 bg-transparent px-2 text-[15px] text-stone-200">Reset</button>
            <h2 id="fs-h" className="m-0 text-center text-[17px] font-semibold text-stone-50">Filters</h2>
            <button type="button" onClick={onClose} className="h-11 cursor-pointer justify-self-end border-0 bg-transparent px-2 text-[15px] font-semibold text-ember-400">Done</button>
          </div>
        </div>
        <div className="flex min-h-0 flex-1 flex-col gap-[22px] overflow-y-auto px-4 pb-4 pt-2">
          <Group title="Size" help="Fits means it runs on this PC.">
            <Seg big label="Size" options={SIZE_OPTIONS.map((o) => (o.id === "fits" ? { ...o, label: "Fits" } : o))} value={filters.size} onChange={(size) => onFilters({ ...filters, size })} />
          </Group>
          <Group title="Source">
            <Seg big label="Source" options={SOURCE_OPTIONS} value={filters.source} onChange={(source) => onFilters({ ...filters, source })} />
          </Group>
          <Group title="Can">
            <CapChips big filters={filters} onChange={onFilters} />
          </Group>
          <Group title="More">
            <label className="sr-only" htmlFor="sheet-maker">Maker</label>
            <select id="sheet-maker" value={filters.maker} onChange={(e) => onFilters({ ...filters, maker: e.target.value })} className={SELECT_ROW}>
              <option value="any">Maker: Any maker</option>
              {makers.map((m) => (
                <option key={m} value={m}>Maker: {m}</option>
              ))}
            </select>
            <label className="sr-only" htmlFor="sheet-sort">Sort by</label>
            <select id="sheet-sort" value={sort} onChange={(e) => onSort(e.target.value as SortCol | "best")} className={SELECT_ROW}>
              {PHONE_SORTS.map((o) => (
                <option key={o.id} value={o.id}>Sort by: {o.label}</option>
              ))}
            </select>
          </Group>
        </div>
        <div className="flex-none px-4 pb-4 pt-3 shadow-[0_-1px_0_var(--color-stone-850)]">
          <Button variant="primary" className="h-12 w-full rounded-xl text-base" onClick={onClose}>
            Show {count} models
          </Button>
        </div>
      </div>
    </div>
  );
}

function Group({ title, help, children }: { title: string; help?: string; children: React.ReactNode }) {
  return (
    <div className="flex flex-col gap-2">
      <span className="text-[11px] font-semibold uppercase tracking-[0.06em] text-text-secondary">{title}</span>
      {children}
      {help ? <span className="text-xs text-text-secondary">{help}</span> : null}
    </div>
  );
}
