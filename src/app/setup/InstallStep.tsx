import { useCallback, useEffect, useRef, useState } from "react";
import { useNavigate } from "react-router";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { AlertTriangle, CheckCircle2, Circle, Loader2, MinusCircle } from "lucide-react";
import { getHardwareReport, onProgress } from "../../lib/api";
import { Button, ErrorState, Progress, cx, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { SetupShell, Title, type StepProps } from "./SetupShell";
import { SETUP_STATE_KEY } from "./useNeedsSetup";
import { saveSetupState } from "./setupApi";
import {
  PausedError,
  STAGE_LABEL,
  STAGE_ORDER,
  overallFraction,
  runInstall,
  timeLeftText,
  type InstallDeps,
  type StageId,
  type StageUpdate,
} from "./install";

export const FIRST_MESSAGES = ["Explain what you can help me with", "Help me write a friendly email", "Give me three ideas for dinner tonight"];

type Stages = Record<StageId, StageUpdate>;
const initialStages = (): Stages => ({
  basalt: { id: "basalt", status: "waiting" },
  ffmpeg: { id: "ffmpeg", status: "waiting" },
  model: { id: "model", status: "waiting" },
  server: { id: "server", status: "waiting" },
});

function StageIcon({ status }: { status: StageUpdate["status"] }) {
  const base = "shrink-0";
  if (status === "done") return <CheckCircle2 size={22} aria-hidden="true" className={cx(base, "text-ok")} />;
  if (status === "working") return <Loader2 size={22} aria-hidden="true" className={cx(base, "animate-spin text-ember-500")} />;
  if (status === "warn") return <AlertTriangle size={22} aria-hidden="true" className={cx(base, "text-ember-300")} />;
  if (status === "skipped") return <MinusCircle size={22} aria-hidden="true" className={cx(base, "text-stone-500")} />;
  if (status === "failed") return <AlertTriangle size={22} aria-hidden="true" className={cx(base, "text-error")} />;
  return <Circle size={22} aria-hidden="true" className={cx(base, "text-stone-600")} />;
}

const STATUS_WORD: Record<StageUpdate["status"], string> = {
  waiting: "Waiting",
  working: "Working",
  done: "Done",
  warn: "Needs you",
  skipped: "Not needed",
  failed: "Stopped",
};

/**
 * Step 6: one progress screen. Runs install, FFmpeg (if video was ticked), model download and server
 * start. Opening it again carries on from where it stopped. `deps` is only for tests.
 */
export function InstallStep({ state, save, go, deps }: StepProps & { deps?: InstallDeps }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const video = state.goals.includes("video");
  const report = useQuery({ queryKey: ["hardware-report"], queryFn: () => getHardwareReport() });
  const os = report.data?.os.family;

  const [stages, setStages] = useState<Stages>(initialStages);
  const [phase, setPhase] = useState<"running" | "paused" | "error" | "done">("running");
  const [error, setError] = useState<ShownError | null>(null);
  const [runId, setRunId] = useState(0);
  const controller = useRef<AbortController | null>(null);
  const completed = useRef<string[]>(state.completedStages);

  const apply = useCallback((u: StageUpdate) => {
    setStages((s) => ({ ...s, [u.id]: { ...s[u.id], ...u } }));
  }, []);

  // Install and download progress messages (`onyx://progress`) go on the stage that is working.
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onProgress((p) => {
      if (p.job === "move-models") return;
      setStages((s) => {
        const active = STAGE_ORDER.find((id) => s[id].status === "working" && (id === "basalt" || id === "ffmpeg"));
        if (!active) return s;
        return { ...s, [active]: { ...s[active], fraction: p.total > 0 ? p.done / p.total : s[active].fraction, note: p.message || s[active].note } };
      });
    }).then((u) => {
      if (cancelled) u();
      else off = u;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, []);

  const modelId = state.modelId;
  const packFile = state.packFile;
  const ready = !!modelId && !!packFile && os !== undefined;

  useEffect(() => {
    if (!ready || !modelId || !packFile || !os) return;
    const ac = new AbortController();
    controller.current = ac;
    setPhase("running");
    setError(null);
    runInstall({
      video,
      os,
      modelId,
      packFile,
      completed: completed.current,
      signal: ac.signal,
      report: apply,
      deps,
      onStageDone: async (id) => {
        completed.current = [...new Set([...completed.current, id])];
        await save({ completedStages: completed.current });
      },
    })
      .then(() => {
        if (!ac.signal.aborted) setPhase("done");
      })
      .catch((e: unknown) => {
        if (e instanceof PausedError) {
          if (!ac.signal.aborted) return;
          setPhase("paused");
          return;
        }
        setStages((s) => {
          const working = STAGE_ORDER.find((id) => s[id].status === "working");
          return working ? { ...s, [working]: { ...s[working], status: "failed" } } : s;
        });
        setError(toShownError(e));
        setPhase("error");
      });
    return () => ac.abort();
    // `save` and `apply` are stable enough for one run; a retry bumps `runId`.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ready, modelId, packFile, os, video, runId]);

  function cancel() {
    controller.current?.abort();
    setPhase("paused");
  }

  async function finish(message?: string) {
    await saveSetupState({ done: true, step: 6 });
    await qc.invalidateQueries({ queryKey: SETUP_STATE_KEY });
    await qc.invalidateQueries({ queryKey: ["server-status"] });
    await qc.invalidateQueries({ queryKey: ["local-models"] });
    navigate("/chat", { state: message ? { draft: message } : undefined });
  }

  const overall = overallFraction(stages, video);
  const left = timeLeftText(stages.model.status === "working" ? stages.model.etaSecs : null);
  const visible = STAGE_ORDER.filter((id) => id !== "ffmpeg" || video);

  return (
    <SetupShell step={6}>
      <section className="flex min-w-0 flex-[999_1_560px] flex-col gap-6">
        {phase === "done" ? (
          <>
            <Title sub="Your AI is running on this PC. Try one of these to start, or type your own.">You&apos;re all set</Title>
            <div className="flex flex-col gap-2.5">
              {FIRST_MESSAGES.map((m) => (
                <button
                  key={m}
                  type="button"
                  className="cursor-pointer rounded-xl border border-stone-850 bg-stone-900 px-4 py-3.5 text-left text-stone-50 hover:border-ember-500"
                  onClick={() => void finish(m)}
                >
                  {m}
                </button>
              ))}
            </div>
            <div>
              <Button variant="primary" size="lg" onClick={() => void finish()}>
                Start chatting
              </Button>
            </div>
          </>
        ) : (
          <>
            <Title sub="This runs by itself. You can leave it open and do something else. If you close Onyx Studio, it carries on from here next time.">Setting things up</Title>
            <ul className="m-0 flex list-none flex-col rounded-xl border border-stone-850 bg-stone-900 p-0">
              {visible.map((id, i) => {
                const s = stages[id];
                return (
                  <li key={id} className={cx("flex items-start gap-4 px-5 py-4", i < visible.length - 1 && "border-b border-stone-850")}>
                    <StageIcon status={s.status} />
                    <div className="flex min-w-0 flex-1 flex-col gap-1.5">
                      <span className="font-semibold text-stone-50">{STAGE_LABEL[id]}</span>
                      {s.status === "working" ? <Progress label={STAGE_LABEL[id]} value={s.fraction != null ? s.fraction * 100 : undefined} /> : null}
                      {s.note ? <span className={cx("break-words text-[13px]", s.status === "warn" ? "text-ember-300" : "text-text-secondary")}>{s.note}</span> : null}
                    </div>
                    <span className="text-[13px] text-text-secondary">{STATUS_WORD[s.status]}</span>
                  </li>
                );
              })}
            </ul>
            <div className="flex flex-col gap-2">
              <Progress label="Overall progress" value={overall * 100} />
              <div className="flex flex-wrap items-center justify-between gap-3">
                <span className="text-text-secondary" aria-live="polite">
                  {phase === "running" ? (left ?? "Working…") : phase === "paused" ? "Paused. Nothing is lost." : ""}
                </span>
                {phase === "running" ? (
                  <Button variant="ghost" onClick={cancel}>
                    Cancel
                  </Button>
                ) : phase === "paused" ? (
                  <Button variant="primary" onClick={() => setRunId((n) => n + 1)}>
                    Continue
                  </Button>
                ) : null}
              </div>
            </div>
            {phase === "error" && error ? (
              <ErrorState message={error.message} details={error.details} fixLabel={error.fix && error.fix.length < 30 ? error.fix : "Try again"} onFix={() => setRunId((n) => n + 1)} />
            ) : null}
            {phase === "error" && error?.fix && error.fix.length >= 30 ? <p className="m-0 text-text-secondary">{error.fix}</p> : null}
            {!ready && !report.isLoading ? (
              <ErrorState message="No model was chosen yet." fixLabel="Choose a model" onFix={() => go(5)} />
            ) : null}
          </>
        )}
      </section>
    </SetupShell>
  );
}
