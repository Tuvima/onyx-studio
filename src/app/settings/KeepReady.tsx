import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getCatalog, getRouter, getServerStatus, listLocalModels, saveRouter, startServer, stopServer } from "../../lib/api";
import type { LocalModel } from "../../lib/api";
import { Button, ErrorState, Switch, toShownError, cx } from "../../components";
import { findModel } from "../../lib/catalogIds";

/**
 * Settings › Advanced › "Keep more than one model ready" (Basalt's router). Pick the models; the memory planner says
 * whether they fit together or which one sleeps. The default stays one model.
 */
export function KeepReady() {
  const qc = useQueryClient();
  const router = useQuery({ queryKey: ["router"], queryFn: getRouter });
  const local = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const catalog = useQuery({ queryKey: ["catalog"], queryFn: getCatalog });
  const server = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const [changed, setChanged] = useState(false);
  const save = useMutation({
    mutationFn: ({ enabled, models }: { enabled: boolean; models: string[] }) => saveRouter(enabled, models),
    onSuccess: (r) => {
      qc.setQueryData(["router"], r);
      setChanged(true);
    },
  });
  const restart = useMutation({
    mutationFn: async () => {
      await stopServer();
      return startServer(router.data?.models[0]);
    },
    onSuccess: (status) => {
      qc.setQueryData(["server-status"], status);
      void qc.invalidateQueries({ queryKey: ["router"] });
      setChanged(false);
    },
  });
  const r = router.data;
  const models = local.data ?? [];
  const nameOf = (m: LocalModel) => (m.catalogId ? findModel(catalog.data ?? [], m.catalogId)?.name : undefined) ?? m.name ?? m.file.replace(/\.basalt$/i, "");
  const chosen = r?.models ?? [];
  const toggle = (id: string) => {
    const next = chosen.includes(id) ? chosen.filter((x) => x !== id) : [...chosen, id];
    // Fewer than two models can't be a router: switch it off rather than refusing.
    save.mutate({ enabled: (r?.enabled ?? false) && next.length >= 2, models: next });
  };
  const running = server.data?.state === "running" || server.data?.state === "asleep" || server.data?.state === "starting";
  const row = "flex flex-wrap items-center gap-4 border-b border-stone-850 px-5 py-3.5";
  const text = "flex min-w-[220px] flex-[1_1_260px] flex-col gap-0.5";

  return (
    <div className={cx(row, "flex-col items-stretch")}>
      <div className="flex flex-wrap items-center gap-4">
        <div className={text}>
          <span className="font-semibold text-stone-50">Keep more than one model ready</span>
          <span className="leading-snug text-text-secondary">Switch between the models you pick without starting the AI again. The default is one model.</span>
        </div>
        <Switch
          label="Keep more than one model ready"
          checked={r?.enabled ?? false}
          disabled={save.isPending || chosen.length < 2}
          onChange={(on) => save.mutate({ enabled: on, models: chosen })}
        />
      </div>
      {models.length < 2 ? (
        <p className="m-0 text-text-secondary">Download a second model first, then you can keep both ready.</p>
      ) : (
        <fieldset className="m-0 flex flex-col gap-1 border-0 p-0">
          <legend className="mb-1 p-0 text-text-secondary">Models to keep ready. The first one you tick is the one the AI starts with.</legend>
          {models.map((m) => (
            <label key={m.id} className="flex min-h-9 cursor-pointer items-center gap-2.5 text-stone-50">
              <input type="checkbox" checked={chosen.includes(m.id)} disabled={save.isPending} onChange={() => toggle(m.id)} />
              {nameOf(m)}
              {chosen.includes(m.id) ? <span className="text-xs text-text-secondary">#{chosen.indexOf(m.id) + 1}</span> : null}
            </label>
          ))}
        </fieldset>
      )}
      {save.error ? <ErrorState message={toShownError(save.error).message} details={toShownError(save.error).details} fixLabel="OK" onFix={() => save.reset()} /> : null}
      {r?.plan ? (
        <div role="status" className="flex flex-col gap-1.5 rounded-lg bg-stone-950 p-3.5">
          <span className={cx("font-semibold", r.plan.fitsTogether ? "text-ok" : "text-ember-300")}>{r.plan.fitsTogether ? "They fit together" : "They don't all fit together"}</span>
          <span className="text-stone-200">{r.plan.message}</span>
          <ul className="m-0 flex list-none flex-col gap-0.5 p-0 text-[13px] text-text-secondary">
            {r.plan.ready.map((m) => (
              <li key={m.id}>
                <span className="text-stone-50">{m.name}</span> stays loaded, on graphics card {m.gpu + 1}.
              </li>
            ))}
            {r.plan.sleeping.map((m) => (
              <li key={m.id}>{m.why}</li>
            ))}
          </ul>
        </div>
      ) : null}
      {changed && running ? (
        <div className="flex flex-wrap items-center gap-3">
          <span className="text-text-secondary">This takes effect the next time the AI starts.</span>
          <Button variant="ghost" disabled={restart.isPending} onClick={() => restart.mutate()}>
            {restart.isPending ? "Restarting…" : "Restart the AI now"}
          </Button>
        </div>
      ) : null}
      {restart.error ? <ErrorState message={toShownError(restart.error).message} details={toShownError(restart.error).details} fixLabel="OK" onFix={() => restart.reset()} /> : null}
    </div>
  );
}
