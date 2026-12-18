import { useState } from "react";
import { Check, HardDrive, Layers } from "lucide-react";
import type { CatalogModel, Goal, Recommendation } from "../../lib/api";
import { Badge, Button, EmptyState, ErrorState, Progress, cx, formatBytes, toShownError } from "../../components";
import { useCatalogAndRecommendations } from "./useRecommendations";
import { SetupShell, Title, type StepProps } from "./SetupShell";

export type GoalId = Goal | "cloud";

export const GOAL_LIST: { id: GoalId; title: string; note: string }[] = [
  { id: "chat", title: "Chat and write", note: "Ask questions, brainstorm, draft emails and stories." },
  { id: "code", title: "Help with code", note: "Explain, write and fix code, or connect coding tools." },
  { id: "pictures", title: "Understand pictures", note: "Drag in photos or screenshots and ask about them." },
  { id: "video", title: "Understand videos", note: "Ask about a clip. Needs an extra 100 MB download." },
  { id: "long-documents", title: "Read long documents", note: "PDFs, reports and books, kept whole in the chat." },
  { id: "cloud", title: "Also use cloud AI", note: "Add ChatGPT or Claude with your own key. Optional." },
];

const ABILITY_LABEL: Record<string, string> = { text: "Text", pictures: "Pictures", video: "Video", "long-documents": "Long documents" };

export const FIT_TEXT = {
  "fits-gpu": { head: "Fits on your graphics card.", rest: "The whole model sits in your graphics card's memory, so it answers quickly.", tone: "ok" },
  "ram-help": { head: "Runs with RAM help.", rest: "Part of it sits on your graphics card, the rest in memory and on your SSD.", tone: "warn" },
  "wont-run": { head: "Won't run on this PC.", rest: "It needs more memory than this PC has.", tone: "error" },
} as const;

/** The recommended-model card used by steps 4 and 5. */
export function ModelCard({ rec, model, savedTo, action }: { rec: Recommendation; model: CatalogModel | undefined; savedTo: string | null; action?: React.ReactNode }) {
  const fit = FIT_TEXT[rec.fit.badge];
  const abilities = model?.abilities ?? [];
  return (
    <div className="flex flex-col gap-4 rounded-xl border border-ember-500 bg-stone-900 p-6">
      <div className="flex flex-col gap-1.5">
        <h2 className="m-0 text-2xl font-semibold text-stone-50">{model?.name ?? rec.modelId}</h2>
        <p className="m-0 leading-normal">{rec.reason}</p>
      </div>
      <div className="flex flex-wrap gap-2 text-[13px]">
        {abilities.map((a) => (
          <Badge key={a}>{ABILITY_LABEL[a] ?? a}</Badge>
        ))}
        {model?.description && /code/i.test(model.description) ? <Badge>Code</Badge> : null}
      </div>
      <div className="flex items-center gap-2.5 rounded-lg bg-stone-850 px-3.5 py-3">
        <Layers size={20} aria-hidden="true" className={fit.tone === "ok" ? "text-ok" : fit.tone === "warn" ? "text-ember-300" : "text-error"} />
        <span className="leading-snug">
          <strong className={fit.tone === "ok" ? "text-ok" : fit.tone === "warn" ? "text-ember-300" : "text-error"}>{fit.head}</strong> {rec.fit.why || fit.rest}
        </span>
      </div>
      <dl className="m-0 grid grid-cols-[auto_1fr] gap-x-4 gap-y-2">
        <dt className="text-text-secondary">Download</dt>
        <dd className="m-0 text-stone-50">{formatBytes(rec.pack.totalSize)}</dd>
        <dt className="text-text-secondary">Saved to</dt>
        <dd className="m-0 break-all text-stone-50">{savedTo ?? "Your models folder"}</dd>
      </dl>
      {action}
    </div>
  );
}

/** Step 4: tick what you'd like to do; the recommended model is previewed beside it. */
export function GoalsStep({ state, save, go }: StepProps) {
  const [goals, setGoals] = useState<GoalId[]>([...state.goals, ...(state.cloud ? (["cloud"] as const) : [])]);
  const apiGoals = goals.filter((g): g is Goal => g !== "cloud");
  const { catalog, recs } = useCatalogAndRecommendations(apiGoals);
  const top = recs.data?.[0];

  function toggle(id: GoalId) {
    setGoals((g) => (g.includes(id) ? g.filter((x) => x !== id) : [...g, id]));
  }

  async function next() {
    await save({ step: 5, goals: apiGoals, cloud: goals.includes("cloud"), modelId: top?.modelId ?? null, packFile: top?.pack.file ?? null });
    go(5);
  }

  return (
    <SetupShell
      step={4}
      footer={
        <>
          <Button variant="ghost" size="lg" onClick={() => go(3)}>
            Back
          </Button>
          <span className="hidden self-center text-text-secondary md:inline">You can close Onyx Studio at any step and carry on later.</span>
          <Button variant="primary" size="lg" disabled={!top} onClick={() => void next()}>
            Continue
          </Button>
        </>
      }
    >
      <section className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <Title sub="Tick everything you're interested in. We'll pick a model that can do it all, and you can add more models later.">What would you like to do?</Title>
        <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
          {GOAL_LIST.map((g) => {
            const on = goals.includes(g.id);
            return (
              <button
                key={g.id}
                type="button"
                aria-pressed={on}
                onClick={() => toggle(g.id)}
                className={cx("flex min-h-[88px] cursor-pointer items-start gap-3.5 rounded-xl border px-[18px] py-4 text-left text-inherit", on ? "border-ember-500 bg-stone-900" : "border-stone-800 bg-transparent")}
              >
                <span aria-hidden="true" className={cx("mt-px flex h-[22px] w-[22px] shrink-0 items-center justify-center rounded-md border-2", on ? "border-ember-500 bg-ember-500" : "border-stone-500")}>
                  {on ? <Check size={14} strokeWidth={3} className="text-stone-950" /> : null}
                </span>
                <span className="flex flex-col gap-1">
                  <span className="text-[15px] font-semibold text-stone-50">{g.title}</span>
                  <span className="leading-snug text-text-secondary">{g.note}</span>
                </span>
              </button>
            );
          })}
        </div>
      </section>
      <aside className="flex min-w-0 flex-[1_1_340px] flex-col gap-3">
        <span className="text-[13px] font-semibold text-ember-400">Recommended for you</span>
        {recs.isLoading ? (
          <Progress label="Finding a model for you" />
        ) : recs.isError ? (
          <ErrorState message={toShownError(recs.error).message} fixLabel="Try again" onFix={() => void recs.refetch()} />
        ) : top ? (
          <ModelCard rec={top} model={catalog.data?.find((m) => m.id === top.modelId)} savedTo={state.locations?.models ?? null} />
        ) : (
          <EmptyState
            icon={<HardDrive size={28} aria-hidden="true" />}
            title="No model does all of that on this PC"
            description="Untick one thing, such as videos, to see a model that fits. You can add more models later."
          />
        )}
      </aside>
    </SetupShell>
  );
}
