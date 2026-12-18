import { useState } from "react";
import { Check, ChevronRight, CircleSlash, Loader2, TriangleAlert, Wrench } from "lucide-react";
import type { ToolDecision, ToolStatus } from "../../lib/api";
import { Button } from "../../components/Button";
import { cx } from "../../components/cx";

export interface ToolCardProps {
  summary: string;
  name: string;
  /** The arguments as JSON text. */
  args: string;
  status: ToolStatus;
  result?: string | null;
  /** The MCP connection the tool comes from (P34). Missing for the built-in tools. */
  server?: string | null;
  /** Given while the card is waiting for an answer. */
  onAnswer?: (d: ToolDecision) => void;
}

const WORDS: Record<ToolStatus, string> = {
  asking: "Waiting for you",
  running: "Working…",
  done: "Done",
  declined: "You said no",
  failed: "Didn't run",
};

function Icon({ status }: { status: ToolStatus }) {
  const p = { size: 16, "aria-hidden": true } as const;
  if (status === "done") return <Check {...p} />;
  if (status === "declined") return <CircleSlash {...p} />;
  if (status === "failed") return <TriangleAlert {...p} />;
  if (status === "running") return <Loader2 {...p} className="animate-spin" />;
  return <Wrench {...p} />;
}

/** One tool the AI wants to use or used: plain words, the three choices while it waits, details on request. */
export function ToolCard({ summary, name, args, status, result, server, onAnswer }: ToolCardProps) {
  const [open, setOpen] = useState(false);
  const asking = status === "asking" && !!onAnswer;
  return (
    <div role="group" aria-label={`Tool: ${summary}`} className={cx("flex max-w-[680px] flex-col gap-2.5 rounded-[12px] border bg-stone-900 p-3.5", asking ? "border-ember-500" : "border-stone-800")}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-text-secondary">
          <Icon status={status} />
        </span>
        <span className="min-w-0 flex-1 break-words font-semibold text-stone-50">{asking ? `The AI wants to: ${summary}` : summary}</span>
        <span className="text-xs text-text-secondary" aria-live="polite">
          {WORDS[status]}
        </span>
      </div>
      {server ? <span className="text-[13px] text-text-secondary">From the connection “{server}”, a program or service you added.</span> : null}
      {asking ? (
        <div className="flex flex-wrap gap-2">
          <Button variant="primary" onClick={() => onAnswer?.("once")}>
            Allow once
          </Button>
          <Button variant="secondary" onClick={() => onAnswer?.("always")}>
            Always allow for this chat
          </Button>
          <Button variant="ghost" onClick={() => onAnswer?.("deny")}>
            Don’t allow
          </Button>
        </div>
      ) : null}
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="inline-flex min-h-8 cursor-pointer items-center gap-1.5 self-start border-0 bg-transparent p-0 text-[13px] text-text-secondary">
        <ChevronRight size={12} aria-hidden="true" className={cx("transition-transform", open && "rotate-90")} />
        Show details
      </button>
      {open ? (
        <div className="flex flex-col gap-2 text-[13px] text-text-secondary">
          <span>Tool: {name}</span>
          <pre className="m-0 whitespace-pre-wrap break-words rounded-lg bg-stone-950 p-2.5 text-stone-200">{args || "{}"}</pre>
          {result ? <pre className="m-0 max-h-60 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-stone-950 p-2.5 text-stone-200">{result}</pre> : null}
        </div>
      ) : null}
    </div>
  );
}
