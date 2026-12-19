import { useRef, useState } from "react";
import type { KeyboardEvent, PointerEvent } from "react";
import { ChevronDown, ChevronUp } from "lucide-react";
import { cx, formatBytes } from "../../components";
import { ABILITY_HELP, ABILITY_LABELS, chipAbilities } from "./modelRows";
import type { ModelRow } from "./modelRows";
import { COLUMNS, DEFAULT_WIDTHS, clampCol } from "./modelFilters";
import type { ColId, Sort, SortCol } from "./modelFilters";

/** Short fit words and dot colours for list rows (colour plus words, never colour alone). */
export const FIT_SHORT = { "fits-gpu": "Full speed", "ram-help": "RAM help", "wont-run": "Won't run" } as const;
export const FIT_DOT = { "fits-gpu": "bg-ok", "ram-help": "bg-ember-300", "wont-run": "bg-error" } as const;

/** "186K", "9.4M". */
export function shortCount(n: number | null): string {
  if (n === null) return "–";
  if (n >= 1e6) return `${(n / 1e6).toFixed(1).replace(/\.0$/, "")}M`;
  if (n >= 1e3) return `${Math.round(n / 1e3)}K`;
  return String(n);
}

/** "11 d ago", "4 mo ago". */
export function agoText(iso: string | null, now: number = Date.now()): string {
  const t = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(t)) return "–";
  const days = Math.max(0, Math.round((now - t) / 86_400_000));
  return days < 31 ? `${days} d ago` : days < 365 ? `${Math.round(days / 30)} mo ago` : `${Math.round(days / 365)} y ago`;
}

const STATUS_TEXT: Partial<Record<ModelRow["state"], string>> = { loaded: "Running", downloaded: "On this PC", paused: "Paused", failed: "Download failed" };

export function statusOf(r: ModelRow): { text: string; tone: string } | null {
  if (r.state === "downloading") return { text: `Downloading ${r.percent ?? 0}%`, tone: "text-ember-400" };
  const text = STATUS_TEXT[r.state];
  if (!text) return null;
  return { text, tone: r.state === "loaded" ? "text-ember-400" : r.state === "failed" ? "text-error" : "text-ok" };
}

export function Tags({ row, max = 2 }: { row: ModelRow; max?: number }) {
  const all = chipAbilities(row.abilities);
  return (
    <span className="flex gap-[3px] overflow-hidden">
      {all.slice(0, max).map((a) => (
        <span key={a} title={ABILITY_HELP[a]} className="shrink-0 rounded border border-stone-700 bg-stone-850 px-1.5 py-px text-[11px] font-medium text-stone-200">
          {ABILITY_LABELS[a]}
        </span>
      ))}
      {all.length > max ? <span className="shrink-0 px-0.5 py-px text-[11px] text-text-secondary">+{all.length - max}</span> : null}
    </span>
  );
}

/** A drag handle on a column edge: drag with the mouse, or use the arrow keys when it has focus; double-click resets. */
function ColumnGrip({ id, label, width, onWidth }: { id: ColId; label: string; width: number; onWidth: (id: ColId, w: number) => void }) {
  const start = useRef<{ x: number; w: number } | null>(null);
  const onDown = (e: PointerEvent<HTMLSpanElement>) => {
    e.currentTarget.setPointerCapture?.(e.pointerId);
    start.current = { x: e.clientX, w: width };
  };
  const onMove = (e: PointerEvent<HTMLSpanElement>) => {
    if (start.current) onWidth(id, start.current.w + e.clientX - start.current.x);
  };
  const onKey = (e: KeyboardEvent<HTMLSpanElement>) => {
    if (e.key === "ArrowLeft") onWidth(id, width - 16);
    else if (e.key === "ArrowRight") onWidth(id, width + 16);
    else return;
    e.preventDefault();
  };
  return (
    <span
      role="separator"
      aria-orientation="vertical"
      aria-label={`Resize the ${label} column`}
      aria-valuenow={width}
      tabIndex={0}
      title="Drag to resize · double-click to reset"
      onPointerDown={onDown}
      onPointerMove={onMove}
      onPointerUp={() => (start.current = null)}
      onDoubleClick={() => onWidth(id, DEFAULT_WIDTHS[id])}
      onKeyDown={onKey}
      className="group absolute -right-1.5 top-0 z-[2] flex h-8 w-3 cursor-col-resize touch-none items-center justify-center outline-none"
    >
      <span aria-hidden="true" className="h-4 w-px bg-stone-700 group-hover:bg-ember-500 group-focus-visible:w-0.5 group-focus-visible:bg-ember-500" />
    </span>
  );
}

export interface ModelsTableProps {
  rows: ModelRow[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  sort: Sort | null;
  onSort: (col: SortCol) => void;
  widths: Record<ColId, number>;
  onWidth: (id: ColId, w: number) => void;
}

/** The model list as a table: sortable headers, resizable columns, one-line rows (13 px names, 12 px facts). */
export function ModelsTable({ rows, selectedId, onSelect, sort, onSort, widths, onWidth }: ModelsTableProps) {
  const [open, setOpen] = useState<Record<string, boolean>>({});
  const total = COLUMNS.reduce((n, c) => n + clampCol(c.id, widths[c.id]), 0);
  return (
    <table aria-label="Models list" style={{ width: total, minWidth: "100%", tableLayout: "fixed" }} className="border-separate border-spacing-0 text-[13px]">
      <colgroup>
        {COLUMNS.map((c) => (
          <col key={c.id} style={{ width: clampCol(c.id, widths[c.id]) }} />
        ))}
      </colgroup>
      <thead>
        <tr>
          {COLUMNS.map((c) => {
            const on = !!c.sort && sort?.col === c.sort;
            return (
              <th
                key={c.id}
                scope="col"
                aria-sort={on ? (sort?.dir === 1 ? "ascending" : "descending") : c.sort ? "none" : undefined}
                className="sticky top-0 z-[1] border-b border-stone-700 bg-stone-900 p-0 text-left"
              >
                {c.sort ? (
                  <button
                    type="button"
                    onClick={() => c.sort && onSort(c.sort)}
                    className={cx("flex h-8 w-full cursor-pointer items-center gap-1 border-0 bg-transparent px-2 text-xs font-semibold", c.id === "name" && "pl-3.5", c.align === "right" ? "justify-end" : "", on ? "text-stone-50" : "text-text-secondary hover:text-stone-50")}
                  >
                    {c.label}
                    {on ? sort?.dir === 1 ? <ChevronUp size={12} aria-hidden="true" /> : <ChevronDown size={12} aria-hidden="true" /> : null}
                  </button>
                ) : (
                  <span className="flex h-8 items-center px-2 text-xs font-semibold text-text-secondary">{c.label}</span>
                )}
                <ColumnGrip id={c.id} label={c.label} width={widths[c.id]} onWidth={onWidth} />
              </th>
            );
          })}
        </tr>
      </thead>
      <tbody>
        {rows.flatMap((head) => {
          // A version opened from its model's page shows where it sits: its group opens.
          const holdsSelected = !!head.versions?.some((v) => v.id === selectedId);
          const vOpen = open[`versions:${head.id}`] ?? holdsSelected;
          const vs = head.versions ?? [];
          return [...rowFor(head, false, vs.length, vOpen), ...(vOpen ? vs.flatMap((v) => rowFor(v, true, 0, false)) : [])];
        })}
      </tbody>
    </table>
  );

  function rowFor(r: ModelRow, nested: boolean, versionCount: number, versionsOpen: boolean) {
          const sel = r.id === selectedId;
          const fit = r.fit ? { dot: FIT_DOT[r.fit], words: FIT_SHORT[r.fit] } : null;
          const status = statusOf(r);
          const many = r.uploads.length > 1;
          const expanded = !!open[r.id];
          const cell = cx("h-12 overflow-hidden border-b border-stone-850 px-2", sel ? "bg-stone-850" : "hover:bg-stone-900");
          const main = (
            <tr key={r.id} aria-selected={sel} onClick={() => onSelect(r.id)} className="cursor-pointer">
              <td className={cx(cell, nested ? "pl-7" : "pl-3.5", sel && "shadow-[inset_3px_0_0_var(--color-ember-500)]")}>
                <div className="flex min-w-0 flex-col gap-0.5">
                  <button
                    type="button"
                    aria-current={sel ? "true" : undefined}
                    title={r.name}
                    onClick={(e) => {
                      e.stopPropagation();
                      onSelect(r.id);
                    }}
                    className="cursor-pointer truncate border-0 bg-transparent p-0 text-left text-[13px] font-semibold text-stone-50"
                  >
                    {r.name}
                  </button>
                  <span className="flex min-w-0 items-center gap-1.5 overflow-hidden whitespace-nowrap text-xs text-text-secondary">
                    <span className="truncate">{r.maker}</span>
                    {status ? <span className={cx("shrink-0", status.tone)}>· {status.text}</span> : null}
                    {r.best ? <span className="shrink-0 text-ember-400">· Best fit</span> : null}
                    {r.update ? <span className="shrink-0 text-ember-400">· Update</span> : null}
                    {r.source === "community" && !many ? <span className="shrink-0">· Community</span> : null}
                    {many ? (
                      <button
                        type="button"
                        aria-expanded={expanded}
                        onClick={(e) => {
                          e.stopPropagation();
                          setOpen({ ...open, [r.id]: !expanded });
                        }}
                        className="h-[18px] shrink-0 cursor-pointer rounded-[5px] border border-stone-700 bg-stone-900 px-1.5 text-[11px] text-stone-200"
                      >
                        {r.uploads.length} uploads {expanded ? "▴" : "▾"}
                      </button>
                    ) : null}
                    {versionCount > 0 ? (
                      <button
                        type="button"
                        aria-expanded={versionsOpen}
                        onClick={(e) => {
                          e.stopPropagation();
                          setOpen({ ...open, [`versions:${r.id}`]: !versionsOpen });
                        }}
                        className="h-[18px] shrink-0 cursor-pointer rounded-[5px] border border-stone-700 bg-stone-900 px-1.5 text-[11px] text-stone-200"
                      >
                        {versionCount} community {versionCount === 1 ? "version" : "versions"} {versionsOpen ? "▴" : "▾"}
                      </button>
                    ) : null}
                  </span>
                </div>
              </td>
              <td className={cx(cell, "text-right text-[13px] tabular-nums text-stone-200")}>{r.bytes > 0 ? formatBytes(r.bytes) : "–"}</td>
              <td className={cx(cell, "text-xs")}>
                {fit ? (
                  <span className="inline-flex items-center gap-1.5 whitespace-nowrap">
                    <span aria-hidden="true" className={cx("size-2 rounded-full", fit.dot)} />
                    <span className="text-stone-200">{fit.words}</span>
                  </span>
                ) : (
                  <span className="text-text-secondary">Checking…</span>
                )}
              </td>
              <td className={cell}>
                <Tags row={r} />
              </td>
              <td className={cx(cell, "text-right text-xs tabular-nums text-text-secondary")}>{shortCount(r.downloads)}</td>
              <td className={cx(cell, "whitespace-nowrap pr-3.5 text-right text-xs tabular-nums text-text-secondary")}>{agoText(r.updated)}</td>
            </tr>
          );
          const extra =
            many && expanded
              ? r.uploads.map((u, i) => (
                  <tr key={`${r.id}:${u.repo}`} className="bg-[#191b21] text-xs">
                    <td className="h-[34px] overflow-hidden border-b border-stone-850 pl-7 pr-2">
                      <span className="flex items-center gap-1.5 whitespace-nowrap">
                        <span aria-hidden="true" className="text-stone-600">└</span>
                        <span title={u.repo} className="max-w-[60%] shrink-0 truncate text-stone-50">{u.uploader}</span>
                        <span title={u.repo} className="min-w-0 truncate text-text-secondary">· {u.repo.slice(u.repo.indexOf("/") + 1)}</span>
                        {i === 0 ? <span className="shrink-0 rounded bg-ember-500 px-1.5 text-[11px] font-semibold text-stone-950">Shown</span> : null}
                      </span>
                    </td>
                    <td className="border-b border-stone-850 px-2 text-right tabular-nums text-stone-200">{r.bytes > 0 ? formatBytes(r.bytes) : "–"}</td>
                    <td className="border-b border-stone-850 px-2 text-text-secondary">Same files</td>
                    <td className="border-b border-stone-850" />
                    <td className="border-b border-stone-850 px-2 text-right tabular-nums text-text-secondary">{shortCount(u.downloads)}</td>
                    <td className="border-b border-stone-850 px-2 pr-3.5 text-right tabular-nums text-text-secondary">{agoText(u.updated)}</td>
                  </tr>
                ))
              : [];
          return [main, ...extra];
  }
}
