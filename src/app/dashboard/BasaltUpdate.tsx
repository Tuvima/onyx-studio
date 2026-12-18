import { useState } from "react";
import { Button, ErrorState, Progress, toShownError } from "../../components";
import type { BasaltUpdate } from "./useBasaltUpdate";
import { useBasaltUpdate } from "./useBasaltUpdate";

/** "v0.9.0" from "0.9.0". */
export const vv = (v: string | null | undefined) => (v ? `v${v.replace(/^v/, "")}` : "");

/** The progress line, or the success / failure result, of an update or "Go back". Nothing when idle. */
export function UpdateOutcome({ u }: { u: BasaltUpdate }) {
  if (u.working) {
    return (
      <div className="flex flex-col gap-2" role="status">
        <span className="text-stone-50">{u.progress?.message ?? "Working…"}</span>
        <Progress label="Basalt update" value={u.progress?.percent ?? null} />
        <span className="text-[13px] text-text-secondary">You can keep chatting. The AI restarts only when no reply is being written.</span>
      </div>
    );
  }
  if (u.error) {
    const shown = toShownError(u.error);
    return <ErrorState message={shown.message} details={shown.details} fixLabel="Try again" onFix={() => u.update()} />;
  }
  if (u.result?.ok) {
    return (
      <p role="status" className="m-0 text-ok">
        {u.result.message}
      </p>
    );
  }
  if (u.result) {
    return <ErrorState message={u.result.message} details={u.result.details.join("\n")} fixLabel="Try again" onFix={() => u.update()} />;
  }
  return null;
}

/** "What's new": the notes text when the release has some, otherwise a link to the release page. */
function WhatsNew({ notes, url }: { notes: string | null; url: string | null }) {
  const [open, setOpen] = useState(false);
  if (notes) {
    return (
      <>
        <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="cursor-pointer border-0 bg-transparent p-0 text-ember-400 hover:text-ember-300">
          What's new
        </button>
        {open ? <p className="m-0 basis-full whitespace-pre-wrap rounded-md bg-stone-950 p-3 text-[13px] text-stone-200">{notes}</p> : null}
      </>
    );
  }
  if (url) {
    return (
      <a href={url} target="_blank" rel="noreferrer noopener" className="text-ember-400 hover:text-ember-300">
        What's new
      </a>
    );
  }
  return null;
}

/**
 * The quiet "A Basalt update is ready" line. On a client, or when nothing newer is offered, it shows
 * nothing (unless `always`, which Settings uses to show the version and a "Check now" button).
 */
export function BasaltUpdateBanner({ always = false }: { always?: boolean }) {
  const u = useBasaltUpdate();
  const s = u.state;
  if (!s || !s.applicable) return null;
  const ready = s.status === "ready";
  const wentWrong = s.startFailed && s.previous !== null && !u.working;
  const showOutcome = u.working || u.result !== null || u.error !== null;
  if (!always && !ready && !showOutcome && !wentWrong) return null;

  return (
    <div className="flex flex-col gap-3 rounded-xl border border-stone-850 bg-stone-900 p-4" aria-label="Basalt update">
      {ready && !u.working && !u.result?.ok ? (
        <div className="flex flex-wrap items-center gap-x-3 gap-y-2">
          <span className="text-stone-50">
            A Basalt update is ready: {vv(s.latest)}
          </span>
          <Button size="sm" variant="primary" onClick={() => u.update()}>
            Update
          </Button>
          <WhatsNew notes={s.notes} url={s.notesUrl} />
        </div>
      ) : null}
      {wentWrong ? (
        <div role="alert" className="flex flex-wrap items-center gap-x-3 gap-y-2">
          <span className="text-stone-50">The new Basalt didn't start. Go back to {vv(s.previous)}?</span>
          <Button size="sm" variant="primary" onClick={() => u.rollback()}>
            Go back to {vv(s.previous)}
          </Button>
        </div>
      ) : null}
      <UpdateOutcome u={u} />
      {always && !ready && !showOutcome ? (
        <p className="m-0 text-text-secondary">
          {s.status === "not-tested"
            ? `${vv(s.latest)} is available, but not yet tested with this version of Onyx Studio.`
            : `Basalt ${vv(s.current)} is the latest version we know of.`}
        </p>
      ) : null}
      {always ? (
        <div className="flex flex-wrap items-center gap-3">
          <Button size="sm" variant="ghost" disabled={u.check.isPending || u.working} onClick={() => u.check.mutate()}>
            {u.check.isPending ? "Checking…" : "Check for updates"}
          </Button>
          {u.check.error ? <span className="text-[13px] text-error">{toShownError(u.check.error).message}</span> : null}
        </div>
      ) : null}
    </div>
  );
}
