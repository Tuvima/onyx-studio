import { Badge } from "../../components/Badge";
import { Button } from "../../components/Button";
import { ErrorState } from "../../components/ErrorState";
import type { ShownError } from "../../components/toError";
import { Markdown } from "./Markdown";

export interface CompareColumn {
  /** The model's name, as the person knows it. */
  name: string;
  /** A cloud model: paid and leaves this PC. */
  cloud: boolean;
  text: string;
  done: boolean;
  error: ShownError | null;
  stats: { tokens: number; tokS: number; ttftS: number } | null;
  /** Set once the answer is saved; "Keep this one" needs it. */
  messageId: string | null;
}

export interface CompareViewProps {
  columns: [CompareColumn, CompareColumn];
  /** For example "They took turns". */
  note?: string | null;
  onKeep?: (messageId: string) => void;
  busy?: boolean;
}

function Speed({ c }: { c: CompareColumn }) {
  if (!c.stats) return <span className="text-xs text-text-secondary">{c.done ? "No speed to show" : "Writing…"}</span>;
  return (
    <span className="text-xs text-text-secondary">
      {Math.round(c.stats.tokS)} tokens/s · first words after {c.stats.ttftS.toFixed(1)} s · {c.stats.tokens} tokens
    </span>
  );
}

/** Two answers to the same message, side by side (stacked below 900 px). Cost: free on this PC, or paid by the token in the cloud. */
export function CompareView({ columns, note, onKeep, busy }: CompareViewProps) {
  return (
    <section aria-label="Comparing two answers" className="flex flex-col gap-3">
      {note ? (
        <p role="status" className="m-0 text-[13px] text-text-secondary">
          {note}
        </p>
      ) : null}
      <div className="grid grid-cols-1 gap-3 min-[900px]:grid-cols-2">
        {columns.map((c, i) => (
          <article key={i} aria-label={`Answer from ${c.name}`} className="flex min-w-0 flex-col gap-2.5 rounded-xl border border-stone-850 bg-stone-900 p-4">
            <header className="flex flex-wrap items-center gap-2">
              <h3 className="m-0 min-w-0 flex-1 truncate text-sm font-semibold text-stone-50">{c.name}</h3>
              {c.cloud ? <Badge>Paid · leaves this PC</Badge> : <Badge>Free · runs on this PC</Badge>}
            </header>
            {c.error ? <ErrorState message={c.error.message} details={c.error.details} /> : c.text ? <Markdown text={c.text} streaming={!c.done} /> : <span className="text-text-secondary">{c.done ? "No answer." : "Getting started…"}</span>}
            <Speed c={c} />
            {c.cloud && c.stats ? <span className="text-xs text-text-secondary">Cost: charged by your provider for about {c.stats.tokens} answer tokens.</span> : null}
            {c.messageId && onKeep ? (
              <Button className="self-start" variant="secondary" disabled={busy} onClick={() => onKeep(c.messageId!)}>
                Keep this one
              </Button>
            ) : null}
          </article>
        ))}
      </div>
    </section>
  );
}
