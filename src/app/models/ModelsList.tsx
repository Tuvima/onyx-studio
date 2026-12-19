import { Eye, Lightbulb, Wrench } from "lucide-react";
import type { LucideIcon } from "lucide-react";
import { cx } from "../../components";
import { isMobile } from "../../lib/api";
import type { Ability } from "../../lib/api";
import type { ModelRow } from "./modelRows";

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

const ABILITY_ICONS: { ability: Ability; label: string; Icon: LucideIcon }[] = [
  { ability: "pictures", label: "Vision", Icon: Eye },
  { ability: "tools", label: "Tools", Icon: Wrench },
  { ability: "reasoning", label: "Reasoning", Icon: Lightbulb },
];

/** Vision, Tools and Reasoning as small round icons, each with its name for screen readers and a tooltip. */
function AbilityIcons({ abilities }: { abilities: Ability[] }) {
  const on = ABILITY_ICONS.filter((a) => abilities.includes(a.ability));
  if (on.length === 0) return null;
  return (
    <span className="flex gap-[3px]">
      {on.map(({ label, Icon }) => (
        <span key={label} role="img" aria-label={label} title={label} className="inline-flex size-[22px] items-center justify-center rounded-full bg-stone-800 text-stone-200">
          <Icon size={13} aria-hidden="true" />
        </span>
      ))}
    </span>
  );
}

function versionsLabel(n: number): string {
  return `+ ${n} ${n === 1 ? "version" : "versions"}`;
}

export interface ModelsListProps {
  rows: ModelRow[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  /** Which models have their versions open (keyed by the model's id). */
  open: Record<string, boolean>;
  onToggle: (id: string, open: boolean) => void;
}

/** The list: one row per model, community versions folded under it as nested rows. It never scrolls sideways. */
export function ModelsList({ rows, selectedId, onSelect, open, onToggle }: ModelsListProps) {
  const phone = isMobile();
  const item = (r: ModelRow, nested: boolean) => {
    const sel = r.id === selectedId;
    const status = statusOf(r);
    const vs = r.versions ?? [];
    // A version opened from its model's page shows where it sits: its group opens.
    const vOpen = open[r.id] ?? vs.some((v) => v.id === selectedId);
    return (
      <li key={r.id}>
        <button
          type="button"
          aria-current={sel ? "true" : undefined}
          onClick={() => onSelect(r.id)}
          className={cx("flex w-full min-w-0 cursor-pointer items-start gap-2.5 rounded-[10px] border-0 py-[9px] pr-2.5 text-left text-inherit", nested ? "pl-7" : "pl-2.5", sel ? "bg-stone-800" : "bg-transparent hover:bg-stone-850")}
        >
          <Monogram name={r.maker || r.name} />
          <span className="flex min-w-0 flex-1 flex-col gap-0.5">
            <span className="flex min-w-0 items-center gap-1.5">
              <span className="truncate text-[13px] font-semibold text-stone-50" title={r.name}>
                {r.name}
              </span>
              {status ? <span className={cx("shrink-0 whitespace-nowrap text-[11px]", status.tone)}>{phone && status.text === "On this PC" ? "On host" : status.text}</span> : null}
              {r.update ? <span className="shrink-0 whitespace-nowrap text-[11px] text-ember-400">Update</span> : null}
            </span>
            <span className="truncate text-xs text-text-secondary">{r.catalog?.description || r.maker}</span>
            {r.uploads.length > 1 ? <span className="text-[11px] text-text-secondary">{r.uploads.length} uploads of the same files</span> : null}
          </span>
          <span className="flex shrink-0 flex-col items-end gap-1.5">
            <AbilityIcons abilities={r.abilities} />
            <span className="whitespace-nowrap text-[11px] text-text-secondary">{agoText(r.updated)}</span>
          </span>
        </button>
        {vs.length > 0 ? (
          <button
            type="button"
            aria-expanded={vOpen}
            aria-label={`${versionsLabel(vs.length)} of ${r.name}`}
            onClick={() => onToggle(r.id, !vOpen)}
            className={cx("-mt-1.5 mb-1 min-h-6 cursor-pointer border-0 bg-transparent py-0.5 text-[11px] text-text-secondary hover:text-stone-50", nested ? "pl-[78px]" : "pl-[54px]")}
          >
            {versionsLabel(vs.length)} {vOpen ? "▴" : "▾"}
          </button>
        ) : null}
        {vOpen && vs.length > 0 ? <ul className="m-0 flex list-none flex-col gap-0.5 p-0">{vs.map((v) => item(v, true))}</ul> : null}
      </li>
    );
  };
  return (
    <ul aria-label="Models list" className="m-0 flex min-w-0 list-none flex-col gap-0.5 px-2 pb-3 pt-0">
      {rows.map((r) => item(r, false))}
    </ul>
  );
}
