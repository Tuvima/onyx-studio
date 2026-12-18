import { Button, Switch } from "../../components";
import { setBasaltAutoCheck } from "../../lib/api";
import { useQueryClient } from "@tanstack/react-query";
import { UpdateOutcome, vv } from "../dashboard/BasaltUpdate";
import { UPDATE_KEY, useBasaltUpdate } from "../dashboard/useBasaltUpdate";

/** Settings > General > Advanced: automatic checks, "Go back", and "Install anyway" for untested releases. */
export function BasaltUpdateAdvanced() {
  const qc = useQueryClient();
  const u = useBasaltUpdate();
  const s = u.state;
  if (!s || !s.applicable) return null;

  const row = "flex flex-wrap items-center gap-4 border-b border-stone-850 px-5 py-3.5";
  const text = "flex min-w-[220px] flex-[1_1_260px] flex-col gap-0.5";
  return (
    <>
      <div className={row}>
        <div className={text}>
          <span className="font-semibold text-stone-50">Check for Basalt updates automatically</span>
          <span className="leading-snug text-text-secondary">Once a day, on GitHub only. Nothing is installed until you press Update.</span>
        </div>
        <Switch
          label="Check for Basalt updates automatically"
          checked={s.autoCheck}
          onChange={(on) => void setBasaltAutoCheck(on).then((next) => qc.setQueryData(UPDATE_KEY, next))}
        />
      </div>
      {s.previous ? (
        <div className={row}>
          <div className={text}>
            <span className="font-semibold text-stone-50">Go back to {vv(s.previous)}</span>
            <span className="leading-snug text-text-secondary">If the newest Basalt doesn't suit you, switch back to the one you had before.</span>
          </div>
          <Button variant="ghost" disabled={u.working} onClick={() => u.rollback()}>
            Go back to {vv(s.previous)}
          </Button>
        </div>
      ) : null}
      {s.status === "not-tested" ? (
        <div className={row}>
          <div className={text}>
            <span className="font-semibold text-stone-50">Available, not yet tested with this version of Onyx Studio</span>
            <span className="leading-snug text-text-secondary">
              Basalt {vv(s.latest)} may change things Onyx Studio relies on. If it doesn't work, Onyx Studio switches back to {vv(s.current)} by itself.
            </span>
          </div>
          <Button variant="ghost" disabled={u.working} onClick={() => u.update(true)}>
            Install anyway
          </Button>
        </div>
      ) : null}
      {u.working || u.result || u.error ? (
        <div className={row}>
          <div className="min-w-0 flex-1">
            <UpdateOutcome u={u} />
          </div>
        </div>
      ) : null}
    </>
  );
}
