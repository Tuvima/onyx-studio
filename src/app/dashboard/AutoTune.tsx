import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Gauge } from "lucide-react";
import { Button, Card, ErrorState, Progress, toShownError } from "../../components";
import { cancelAutotune, discardAutotune, getAutotuneState, getServerStatus, getTransportMode, isMobile, keepAutotune, onProgress, startAutotune, startServer, stopServer, undoAutotune } from "../../lib/api";
import { localModel } from "../../lib/api";
import type { TuneResult } from "../../lib/api";
import { useModelDirectory } from "../../components/useModelDirectory";

const rate = (n: number) => `${n.toFixed(1)} tokens per second`;

/** Dashboard › "Auto-tune this PC". Only on the PC that runs the AI. Nothing changes until the person presses Keep. */
export function AutoTuneCard() {
  const qc = useQueryClient();
  const directory = useModelDirectory();
  const nameOf = (id: string) => (id ? directory.describe(localModel(id)).name : "this model");
  const state = useQuery({ queryKey: ["autotune"], queryFn: getAutotuneState });
  const status = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const [message, setMessage] = useState("Getting ready…");
  const [done, setDone] = useState<{ done: number; total: number }>({ done: 0, total: 0 });
  const alive = useRef(true);

  useEffect(() => {
    alive.current = true;
    let off: (() => void) | undefined;
    void onProgress((p) => {
      if (p.job !== "autotune") return;
      if (p.message) setMessage(p.message);
      if (p.total > 0) setDone({ done: p.done, total: p.total });
    }).then((u) => (alive.current ? (off = u) : u()));
    return () => {
      alive.current = false;
      off?.();
    };
  }, []);

  const refresh = () => qc.invalidateQueries({ queryKey: ["autotune"] });
  const restart = async () => {
    const s = status.data?.state;
    if (s === "running" || s === "asleep") {
      await stopServer();
      await startServer();
    }
  };

  const run = useMutation({ mutationFn: () => startAutotune(), onSettled: refresh });
  const keep = useMutation({ mutationFn: async () => { await keepAutotune(); await restart(); }, onSettled: refresh });
  const undo = useMutation({ mutationFn: async () => { const report = await undoAutotune(); await restart(); return report; }, onSettled: refresh });
  const discard = useMutation({ mutationFn: discardAutotune, onSettled: refresh });

  if (isMobile() || getTransportMode() === "remote") return null;
  const pending: TuneResult | null = run.data && !keep.isSuccess && !discard.isSuccess ? run.data : (state.data?.pending ?? null);
  const kept = state.data?.kept ?? null;
  const cancelled = run.error && (run.error as { code?: string }).code === "cancelled";
  const error = run.error && !cancelled ? run.error : keep.error ?? undo.error ?? discard.error;

  return (
    <Card aria-label="Auto-tune this PC" className="gap-3">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex min-w-0 flex-1 flex-col gap-1">
          <h2 className="m-0 text-base font-semibold text-stone-50">Auto-tune this PC</h2>
          <p className="m-0 text-text-secondary">
            Tries a few of Basalt&apos;s own speed settings for the model you are using, a few minutes each, and finds the fastest one your PC can run. What it finds is kept for that model only. Your AI stops while it works and starts again after. Nothing changes until you press Keep.
          </p>
        </div>
        {!run.isPending && !pending ? (
          <Button variant="ghost" onClick={() => run.mutate()} leading={<Gauge size={14} aria-hidden="true" />}>
            Auto-tune
          </Button>
        ) : null}
      </div>

      {run.isPending ? (
        <div role="status" className="flex flex-col gap-2">
          <Progress value={done.total > 0 ? Math.round((done.done / done.total) * 100) : null} label="Auto-tune progress" />
          <span className="text-stone-200">{message}</span>
          <div>
            <Button variant="ghost" onClick={() => void cancelAutotune()}>
              Cancel
            </Button>
          </div>
        </div>
      ) : null}

      {cancelled ? <p className="m-0 text-text-secondary">Stopped. Your settings are exactly as they were.</p> : null}
      {error ? <ErrorState message={toShownError(error).message} details={toShownError(error).details} fixLabel="OK" onFix={() => { run.reset(); keep.reset(); undo.reset(); discard.reset(); }} /> : null}

      {pending && !run.isPending ? (
        <div role="status" className="flex flex-col gap-2 rounded-lg bg-stone-950 p-3.5">
          <span className="font-semibold text-stone-50">
            {pending.faster ? `Faster for ${nameOf(pending.model)}: ${rate(pending.beforeTokensPerSecond)} before, ${rate(pending.afterTokensPerSecond)} after` : `Nothing faster found for ${nameOf(pending.model)}. You're at ${rate(pending.beforeTokensPerSecond)}.`}
          </span>
          <ul className="m-0 flex list-none flex-col gap-0.5 p-0 text-[13px] text-text-secondary">
            {pending.changes.map((c) => (
              <li key={c.key}>{c.plain}</li>
            ))}
          </ul>
          <details>
            <summary className="cursor-pointer text-ember-400">Show details</summary>
            <ul className="m-0 mt-1 flex list-none flex-col gap-0.5 p-0 text-[13px] text-text-secondary">
              {pending.trials.map((t, i) => (
                <li key={i}>
                  {t.label}: {!t.passesPlanner ? "doesn't fit in memory" : t.tokensPerSecond === null ? "couldn't be measured" : rate(t.tokensPerSecond)}
                  {t.kept ? " (kept)" : ""}
                </li>
              ))}
            </ul>
          </details>
          <div className="flex flex-wrap gap-2.5">
            {pending.changes.length > 0 ? (
              <Button variant="primary" disabled={keep.isPending} onClick={() => keep.mutate()}>
                {keep.isPending ? "Saving…" : "Keep these settings"}
              </Button>
            ) : null}
            <Button variant="ghost" disabled={keep.isPending} onClick={() => discard.mutate()}>
              {pending.changes.length > 0 ? "Undo (go back to how it was)" : "OK"}
            </Button>
          </div>
        </div>
      ) : null}

      {undo.data?.message ? <p role="status" className="m-0 text-text-secondary">{undo.data.message}</p> : null}

      {kept && !pending ? (
        <div className="flex flex-wrap items-center gap-3">
          <span className="text-stone-200">Auto-tune is on for {nameOf(kept.result.model)}: {rate(kept.result.beforeTokensPerSecond)} before, {rate(kept.result.afterTokensPerSecond)} after.</span>
          <Button variant="ghost" disabled={undo.isPending} onClick={() => undo.mutate()}>
            {undo.isPending ? "Undoing…" : "Undo Auto-tune"}
          </Button>
        </div>
      ) : null}
    </Card>
  );
}
