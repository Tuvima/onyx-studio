import { useId, useState } from "react";
import { TriangleAlert } from "lucide-react";
import { Button } from "../../components/Button";
import type { ShownProgram } from "../../components/toError";

/** Error codes Your AI gives its own refusals (they get this card instead of the plain red error). */
export const ENGINE_CODES = ["low-memory", "out-of-graphics-memory", "chat-too-long"];

/** Whether an error is one of Your AI's own refusals: a known code, or the engine's words to show as details. */
export function isEngineError(code: string | null | undefined, engineText: string | null | undefined): boolean {
  return (!!code && ENGINE_CODES.includes(code)) || !!engineText;
}

export interface EngineErrorCardProps {
  /** Headline, e.g. "Your PC is low on memory." */
  message: string;
  /** The sentence under it: what it means and what to do. */
  fix?: string | null;
  code?: string | null;
  /** The engine's own words, shown only after "Show details". */
  engineText?: string | null;
  /** `low-memory`: the programs using the most memory right now. */
  programs?: ShownProgram[] | null;
  retryLabel?: string;
  onRetry?: () => void;
  /** An extra, quiet action (for example "Use less memory"). */
  extraLabel?: string;
  onExtra?: () => void;
  /** Saved with the chat, not happening now: not announced again, and the program list is "at the time". */
  saved?: boolean;
}

/** Your AI refused or stopped an answer: a warning with what happened, what to do, and one Try again button. */
export function EngineErrorCard({ message, fix, code, engineText, programs, retryLabel = "Try again", onRetry, extraLabel, onExtra, saved = false }: EngineErrorCardProps) {
  const [open, setOpen] = useState(false);
  const detailsId = useId();
  const headline = message.replace(/\.$/, "");
  return (
    <div role={saved ? undefined : "alert"} className="flex flex-col gap-2.5 rounded-xl border border-ember-300/25 bg-ember-300/5 px-4 py-3.5" data-testid="engine-error">
      <div className="flex items-center gap-2">
        <TriangleAlert size={16} aria-hidden="true" className="shrink-0 text-ember-300" />
        <h2 className="m-0 text-sm font-semibold text-stone-50">{headline}</h2>
      </div>
      {fix ? <p className="m-0 leading-relaxed text-stone-200">{fix}</p> : null}
      {programs && programs.length ? (
        <div className="flex flex-col gap-1 text-xs">
          <span className="text-text-secondary">{saved ? "Using the most memory at the time" : "Using the most memory right now"}</span>
          <ul className="m-0 grid max-w-[320px] list-none grid-cols-[1fr_auto] gap-x-6 gap-y-[3px] p-0 text-stone-200" aria-label="Using the most memory right now">
            {programs.map((p) => (
              <li key={p.name} className="contents">
                <span className="min-w-0 truncate">{p.name}</span>
                <span className="tabular-nums">{p.gb.toFixed(1)} GB</span>
              </li>
            ))}
          </ul>
        </div>
      ) : null}
      <div className="flex flex-wrap items-center gap-2.5">
        {onRetry ? (
          <Button variant="primary" size="sm" onClick={onRetry}>
            {retryLabel}
          </Button>
        ) : null}
        {extraLabel && onExtra ? (
          <Button variant="ghost" size="sm" onClick={onExtra}>
            {extraLabel}
          </Button>
        ) : null}
        {engineText ? (
          <button type="button" className="min-h-8 cursor-pointer rounded-lg border-0 bg-transparent px-2.5 text-xs text-text-secondary hover:text-stone-200" aria-expanded={open} aria-controls={detailsId} onClick={() => setOpen(!open)}>
            {open ? "Hide details" : "Show details"}
          </button>
        ) : null}
        {code ? <span className="ml-auto text-[11px] text-text-secondary">Error code: {code}</span> : null}
      </div>
      {open && engineText ? (
        <pre id={detailsId} className="m-0 overflow-auto whitespace-pre-wrap break-words rounded-md bg-stone-950 p-2 text-xs text-text-secondary">
          {engineText}
        </pre>
      ) : null}
    </div>
  );
}
