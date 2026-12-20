import { cx } from "../../components";
import { isMobile } from "../../lib/api";
import type { CatalogModel } from "../../lib/api";
import { copyLine } from "./modelRows";
import type { ModelRow } from "./modelRows";
import { VERDICT_TONE, VERDICT_WORDS, verdictOf } from "./fit";

/** "11 d ago", "4 mo ago". */
export function agoText(iso: string | null, now: number = Date.now()): string {
  const t = iso ? Date.parse(iso) : NaN;
  if (Number.isNaN(t)) return "–";
  const days = Math.max(0, Math.round((now - t) / 86_400_000));
  return days < 31 ? `${days} d ago` : days < 365 ? `${Math.round(days / 30)} mo ago` : `${Math.round(days / 365)} y ago`;
}

const STATUS_TEXT: Partial<Record<ModelRow["state"], string>> = { downloaded: "Downloaded", paused: "Paused", failed: "Download failed" };

/** What is happening to the model on this PC (the running model says so on the right instead). */
export function statusOf(r: ModelRow): { text: string; tone: string } | null {
  if (r.state === "downloading") return { text: `Downloading ${r.percent ?? 0}%`, tone: "text-ember-400" };
  const text = STATUS_TEXT[r.state];
  if (!text) return null;
  return { text, tone: r.state === "failed" ? "text-error" : "text-text-secondary" };
}

/** The running model's words, with the app's running colour (a dot plus words, never colour alone). */
export function RunningNow({ small }: { small?: boolean }) {
  return (
    <span className={cx("inline-flex shrink-0 items-center gap-1.5 whitespace-nowrap text-ok", small ? "text-[11px]" : "rounded-md bg-stone-850 px-[9px] py-[3px] text-xs")}>
      <span aria-hidden="true" className="size-[7px] rounded-full bg-ok" />
      Running now
    </span>
  );
}

/** "Fits the graphics card", "Graphics card + RAM", "Graphics card + SSD" or "Too big for this PC". */
export function VerdictText({ r }: { r: ModelRow }) {
  if (r.state === "loaded") return <RunningNow small />;
  const v = verdictOf(r.fit, r.fitSsd);
  if (!v) return <span className="shrink-0 whitespace-nowrap text-[11px] text-text-secondary">Checking…</span>;
  return <span className={cx("shrink-0 whitespace-nowrap text-[11px]", VERDICT_TONE[v].text)}>{VERDICT_WORDS[v]}</span>;
}

/** The tile colours: muted, one per maker, so the same maker always looks the same. */
const TILE_COLOURS = ["#4a3aff", "#1a73e8", "#2b2b2b", "#0f8a6c", "#b5483a", "#8a4fd6", "#a8741a", "#3b7a9e"];
function tileColour(seed: string): string {
  let h = 0;
  for (const c of seed) h = (h * 31 + c.charCodeAt(0)) >>> 0;
  return TILE_COLOURS[h % TILE_COLOURS.length];
}

/** A letter tile from the maker's initial (no logos). */
export function Monogram({ name, big, best }: { name: string; big?: boolean; best?: boolean }) {
  return (
    <span
      aria-hidden="true"
      style={{ background: tileColour(name.trim().toLowerCase()) }}
      className={cx("flex shrink-0 items-center justify-center font-bold text-white", big ? "size-16 rounded-[14px] text-[26px]" : "size-[34px] rounded-lg text-sm", best && "ring-1 ring-ember-500")}
    >
      {(name.trim()[0] ?? "?").toUpperCase()}
    </span>
  );
}

export interface ModelsListProps {
  rows: ModelRow[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  /** The whole list, so a copy can name the model it was made from. */
  catalog: CatalogModel[];
}

/** The list: one row per model, each with how it runs on this PC. It never scrolls sideways. */
export function ModelsList({ rows, selectedId, onSelect, catalog }: ModelsListProps) {
  const phone = isMobile();
  return (
    <ul aria-label="Models list" className="m-0 flex min-w-0 list-none flex-col gap-0.5 px-2 pb-3 pt-0">
      {rows.map((r) => {
        const sel = r.id === selectedId;
        const status = statusOf(r);
        const line = r.source === "community" ? copyLine(r, catalog) : r.catalog?.description || r.maker;
        return (
          <li key={r.id}>
            <button
              type="button"
              aria-current={sel ? "true" : undefined}
              onClick={() => onSelect(r.id)}
              className={cx("flex w-full min-w-0 cursor-pointer items-center gap-2.5 rounded-[10px] border-0 px-2.5 py-[9px] text-left text-inherit", sel ? "bg-stone-800" : "bg-transparent hover:bg-stone-850")}
            >
              <Monogram name={r.maker || r.name} />
              <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                <span className="flex min-w-0 items-center gap-2">
                  <span className="truncate text-[13px] font-semibold text-stone-50" title={r.name}>
                    {r.name}
                  </span>
                  {status ? <span className={cx("shrink-0 whitespace-nowrap text-[11px]", status.tone)}>{phone && status.text === "Downloaded" ? "On host" : status.text}</span> : null}
                  {r.update ? <span className="shrink-0 whitespace-nowrap text-[11px] text-ember-400">Update</span> : null}
                </span>
                <span className="truncate text-xs text-text-secondary">{line}</span>
              </span>
              <VerdictText r={r} />
            </button>
          </li>
        );
      })}
    </ul>
  );
}
