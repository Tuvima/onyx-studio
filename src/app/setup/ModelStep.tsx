import { useState } from "react";
import { HardDrive } from "lucide-react";
import { Badge, Button, EmptyState, ErrorState, Progress, cx, formatBytes, toShownError } from "../../components";
import { FIT_TEXT, ModelCard } from "./GoalsStep";
import { useCatalogAndRecommendations } from "./useRecommendations";
import { SetupShell, Title, type StepProps } from "./SetupShell";

/** Step 5: confirm the recommended model (or pick another that fits) and start the setup. */
export function ModelStep({ state, save, go }: StepProps) {
  const { catalog, recs } = useCatalogAndRecommendations(state.goals);
  const list = recs.data ?? [];
  const [picked, setPicked] = useState<string | null>(state.modelId);
  const chosen = list.find((r) => r.modelId === picked) ?? list[0];

  async function start() {
    if (!chosen) return;
    await save({ step: 6, modelId: chosen.modelId, packFile: chosen.pack.file, completedStages: state.modelId === chosen.modelId ? state.completedStages : [] });
    go(6);
  }

  return (
    <SetupShell
      step={5}
      footer={
        <>
          <Button variant="ghost" size="lg" onClick={() => go(4)}>
            Back
          </Button>
          <span className="hidden self-center text-text-secondary md:inline">You can close Onyx Studio at any step and carry on later.</span>
        </>
      }
    >
      <section className="flex min-w-0 flex-[999_1_560px] flex-col gap-5">
        <Title sub="This is the best fit for your PC and what you picked. Choose another if you'd rather; you can add more models later.">Your model</Title>
        {recs.isLoading ? <Progress label="Finding models for you" /> : null}
        {recs.isError ? <ErrorState message={toShownError(recs.error).message} fixLabel="Try again" onFix={() => void recs.refetch()} /> : null}
        {!recs.isLoading && !recs.isError && list.length === 0 ? (
          <EmptyState
            icon={<HardDrive size={28} aria-hidden="true" />}
            title="No model does all of that on this PC"
            description="Go back and untick one thing to see a model that fits."
            action={<Button onClick={() => go(4)}>Change what I picked</Button>}
          />
        ) : null}
        <div role="radiogroup" aria-label="Model" className="flex flex-col gap-2.5">
          {list.map((r, i) => {
            const m = catalog.data?.find((x) => x.id === r.modelId);
            const on = r.modelId === chosen?.modelId;
            const fit = FIT_TEXT[r.fit.badge];
            return (
              <button
                key={r.modelId}
                type="button"
                role="radio"
                aria-checked={on}
                onClick={() => setPicked(r.modelId)}
                className={cx("flex w-full cursor-pointer items-center justify-between gap-3 rounded-xl border bg-stone-900 px-4 py-3.5 text-left text-inherit", on ? "border-ember-500" : "border-stone-850")}
              >
                <span className="flex min-w-0 flex-col gap-0.5">
                  <span className="font-semibold text-stone-50">{m?.name ?? r.modelId}</span>
                  <span className="text-xs text-text-secondary">{formatBytes(r.pack.totalSize)}</span>
                </span>
                <span className="flex items-center gap-2">
                  {i === 0 ? <Badge tone="ember">Recommended</Badge> : null}
                  <Badge tone={fit.tone}>{fit.head.replace(/\.$/, "")}</Badge>
                </span>
              </button>
            );
          })}
        </div>
      </section>
      <aside className="flex min-w-0 flex-[1_1_340px] flex-col gap-3">
        <span className="text-[13px] font-semibold text-ember-400">Recommended for you</span>
        {chosen ? (
          <ModelCard
            rec={chosen}
            model={catalog.data?.find((m) => m.id === chosen.modelId)}
            savedTo={state.locations?.models ?? null}
            action={
              <Button variant="primary" size="lg" className="min-h-12 text-[15px]" onClick={() => void start()}>
                Download and set up
              </Button>
            }
          />
        ) : null}
      </aside>
    </SetupShell>
  );
}
