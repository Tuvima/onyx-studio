import { useState } from "react";
import { AlertCircle } from "lucide-react";
import { Button } from "./Button";

export interface ErrorStateProps {
  /** What happened, in plain English (the API's `message`). */
  message: string;
  /** Label of the one fix button, e.g. "Try again" or "Start the AI". Omit for no button. */
  fixLabel?: string;
  onFix?: () => void;
  /** Technical detail, shown only after "Show details". */
  details?: string | null;
}

/** An error: what happened plus one fix button. Technical detail stays behind "Show details". */
export function ErrorState({ message, fixLabel, onFix, details }: ErrorStateProps) {
  const [open, setOpen] = useState(false);
  return (
    <div role="alert" className="flex flex-col gap-2 rounded-lg border border-error/40 bg-error/10 p-3">
      <div className="flex items-start gap-2 text-stone-50">
        <AlertCircle size={18} aria-hidden="true" className="mt-0.5 shrink-0 text-error" />
        <span>{message}</span>
      </div>
      <div className="flex flex-wrap items-center gap-3">
        {fixLabel && onFix ? (
          <Button size="sm" onClick={onFix}>
            {fixLabel}
          </Button>
        ) : null}
        {details ? (
          <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-[13px] text-text-secondary underline" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? "Hide details" : "Show details"}
          </button>
        ) : null}
      </div>
      {open && details ? <pre className="m-0 overflow-auto whitespace-pre-wrap rounded-md bg-stone-950 p-2 text-xs text-text-secondary">{details}</pre> : null}
    </div>
  );
}
