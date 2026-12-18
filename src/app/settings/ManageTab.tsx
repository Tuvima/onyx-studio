import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Link } from "react-router";
import { checkBasaltUpdate, listDevices, removeDevice, rollbackBasalt, startBench, updateBasalt } from "../../lib/api";
import type { UpdateResult } from "../../lib/api";
import { Button, Card, ErrorState, toShownError } from "../../components";
import { Note } from "./ui";

/** True when the host answered "this device may not manage this PC". */
export function isManageRefused(e: unknown): boolean {
  return typeof e === "object" && e !== null && (e as { code?: unknown }).code === "manage-refused";
}

function Outcome({ result }: { result: UpdateResult | null }) {
  if (!result) return null;
  return result.ok ? (
    <p role="status" className="m-0 text-ok">
      {result.message}
    </p>
  ) : (
    <ErrorState message={result.message} details={result.details.join("\n")} />
  );
}

/**
 * Settings > Manage this PC, on a device that uses another PC. Everything here runs on the host over the remote
 * API, and only for a device the owner marked "Can manage this PC" (the host refuses the rest; this screen then
 * says so in plain words). Settings and deleting models are in the Settings and Models screens, which already
 * work on the host.
 */
export function ManageTab() {
  const qc = useQueryClient();
  // Asking for the device list is also how this screen learns whether the owner allowed it.
  const devices = useQuery({ queryKey: ["manage-devices"], queryFn: listDevices, retry: false });
  const [result, setResult] = useState<UpdateResult | null>(null);

  const check = useMutation({ mutationFn: () => checkBasaltUpdate() });
  const update = useMutation({ mutationFn: () => updateBasalt(false), onSuccess: setResult });
  const rollback = useMutation({ mutationFn: () => rollbackBasalt(), onSuccess: setResult });
  const remove = useMutation({ mutationFn: (id: string) => removeDevice(id), onSuccess: () => void qc.invalidateQueries({ queryKey: ["manage-devices"] }) });
  const bench = useMutation({ mutationFn: () => startBench("Onyx Studio") });

  if (devices.isLoading) return <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>;
  if (isManageRefused(devices.error)) {
    return (
      <div className="flex max-w-3xl flex-col gap-5">
        <Card title="Manage this PC">
          <p role="alert" className="m-0 text-stone-50">
            {toShownError(devices.error).message}
          </p>
        </Card>
      </div>
    );
  }
  if (devices.error) {
    return <ErrorState message={toShownError(devices.error).message} details={toShownError(devices.error).details} fixLabel="Try again" onFix={() => void devices.refetch()} />;
  }

  const state = check.data;
  const busy = update.isPending || rollback.isPending;
  const failure = [check.error, update.error, rollback.error, remove.error, bench.error].find((e) => e);
  const benchOutcome = bench.data;

  return (
    <div className="flex max-w-3xl flex-col gap-5">
      {failure ? (
        <div role={isManageRefused(failure) ? "alert" : undefined}>
          <ErrorState message={toShownError(failure).message} details={toShownError(failure).details} />
        </div>
      ) : null}
      <Card title="The AI engine (Basalt) on that PC" description="Check for a newer version, install it, or go back to the one before. The AI restarts only when no reply is being written.">
        <div className="flex flex-wrap items-center gap-2.5">
          <Button size="sm" variant="ghost" disabled={check.isPending || busy} onClick={() => check.mutate()}>
            {check.isPending ? "Checking…" : "Check for updates"}
          </Button>
          {state?.status === "ready" ? (
            <Button size="sm" variant="primary" disabled={busy} onClick={() => update.mutate()}>
              {update.isPending ? "Updating…" : `Update to v${(state.latest ?? "").replace(/^v/, "")}`}
            </Button>
          ) : null}
          {state?.previous ? (
            <Button size="sm" variant="ghost" disabled={busy} onClick={() => rollback.mutate()}>
              {rollback.isPending ? "Going back…" : `Go back to v${state.previous.replace(/^v/, "")}`}
            </Button>
          ) : null}
        </div>
        {state ? (
          <p className="m-0 text-text-secondary">
            {state.status === "ready"
              ? `A newer version is ready (v${(state.latest ?? "").replace(/^v/, "")}). The PC is on v${(state.current ?? "").replace(/^v/, "")}.`
              : `The PC is on v${(state.current ?? "").replace(/^v/, "")}, the latest version we know of.`}
          </p>
        ) : null}
        <Outcome result={result} />
      </Card>

      <Card title="Devices paired with that PC" description="Removing a device unpairs it at once. Who can manage the PC is changed only on the PC itself.">
        {(devices.data ?? []).length === 0 ? (
          <p className="m-0 text-text-secondary">No devices are paired.</p>
        ) : (
          (devices.data ?? []).map((d, i) => (
            <div key={d.id} className={i > 0 ? "flex flex-wrap items-center gap-3 border-t border-stone-850 pt-3" : "flex flex-wrap items-center gap-3"}>
              <div className="flex min-w-0 flex-[1_1_160px] flex-col">
                <span className="font-semibold text-stone-50">{d.name}</span>
                <span className="text-xs text-text-secondary">{d.canManage ? "Can manage this PC" : "Chat and models only"}</span>
              </div>
              <Button variant="ghost" size="sm" aria-label={`Remove ${d.name}`} disabled={remove.isPending} onClick={() => remove.mutate(d.id)}>
                Remove
              </Button>
            </div>
          ))
        )}
      </Card>

      <Card title="Speed test" description="Measures how fast that PC answers. It uses the PC's graphics card for a minute or two.">
        <Button className="self-start" size="sm" variant="ghost" disabled={bench.isPending} onClick={() => bench.mutate()}>
          {bench.isPending ? "Measuring…" : "Measure speed"}
        </Button>
        {benchOutcome?.kind === "done" ? (
          <p role="status" className="m-0 text-ok">
            {benchOutcome.entry.model}: about {Math.round(benchOutcome.entry.decodeTps)} tokens (small pieces of words) a second when it answers.
          </p>
        ) : null}
        {benchOutcome?.kind === "refused" ? <Note tone="warn">{benchOutcome.message}</Note> : null}
      </Card>

      <Card title="Settings and models" description="The Settings and Models screens already work on that PC. Changing its settings and deleting its models are allowed because it let this device manage it.">
        <div className="flex flex-wrap gap-3">
          <Link to="/settings?tab=general" className="text-ember-400 hover:text-ember-300">
            Open Settings
          </Link>
          <Link to="/models" className="text-ember-400 hover:text-ember-300">
            Open Models
          </Link>
        </div>
      </Card>
    </div>
  );
}
