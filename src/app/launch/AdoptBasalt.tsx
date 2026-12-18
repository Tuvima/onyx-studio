import { useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { adoptBasalt, repairAdoptedBasalt } from "../../lib/api";
import type { AdoptOutcome } from "../../lib/api";
import { Button, toShownError } from "../../components";

/**
 * P29: "Use it" for a Basalt that is already on this PC. Nothing runs until the person clicks.
 * Shows what happened in plain words and asks before writing anything into their folder.
 */
export function AdoptBasalt({ dir, onUsed, onInstallFresh, installLabel = "Install a fresh copy" }: { dir: string; onUsed?: () => void; onInstallFresh?: () => void; installLabel?: string }) {
  const qc = useQueryClient();
  const [busy, setBusy] = useState(false);
  const [outcome, setOutcome] = useState<AdoptOutcome | null>(null);
  const [error, setError] = useState<string | null>(null);

  async function run(fn: () => Promise<AdoptOutcome>) {
    setBusy(true);
    setError(null);
    try {
      const o = await fn();
      setOutcome(o);
      if (o.kind === "adopted") {
        void qc.invalidateQueries({ queryKey: ["install-status"] });
        void qc.invalidateQueries({ queryKey: ["server-status"] });
        void qc.invalidateQueries({ queryKey: ["basalt-update"] });
        onUsed?.();
      }
    } catch (e) {
      setError(toShownError(e).message);
    } finally {
      setBusy(false);
    }
  }

  const fresh = onInstallFresh ? (
    <Button variant="ghost" onClick={onInstallFresh} disabled={busy}>
      {installLabel}
    </Button>
  ) : null;

  if (outcome?.kind === "adopted") {
    return (
      <p role="status" className="m-0 text-ok">
        Using your Basalt {outcome.version} in {outcome.path}. Onyx Studio won&apos;t change that folder.
      </p>
    );
  }
  return (
    <div className="flex flex-col gap-2">
      {outcome?.kind === "out-of-range" ? (
        <>
          <p role="alert" className="m-0 text-stone-50">
            Basalt {outcome.version} is {outcome.older ? "older" : "newer"} than Onyx Studio has been tested with. Install a supported version beside it? Your copy stays as it is.
          </p>
          <div className="flex flex-wrap gap-2.5">{fresh}</div>
        </>
      ) : outcome?.kind === "needs-parts" ? (
        <>
          <p role="alert" className="m-0 text-stone-50">
            This Basalt is missing a few parts ({outcome.missing.map((m) => (m === "cublas" ? "the graphics math library" : "Python")).join(" and ")}). Add them? This writes into that folder: {outcome.path}.
          </p>
          <div className="flex flex-wrap gap-2.5">
            <Button variant="primary" disabled={busy} onClick={() => void run(() => repairAdoptedBasalt(outcome.path, true))}>
              {busy ? "Adding…" : "Add them"}
            </Button>
            {fresh}
          </div>
        </>
      ) : outcome?.kind === "not-ready" ? (
        <>
          <p role="alert" className="m-0 text-stone-50">
            This Basalt doesn&apos;t pass its own health check yet. {outcome.problem}
          </p>
          <div className="flex flex-wrap gap-2.5">{fresh}</div>
        </>
      ) : outcome?.kind === "not-usable" ? (
        <>
          <p role="alert" className="m-0 text-stone-50">{outcome.message}</p>
          <div className="flex flex-wrap gap-2.5">{fresh}</div>
        </>
      ) : (
        <div className="flex flex-wrap items-center gap-2.5">
          <Button variant="primary" disabled={busy} onClick={() => void run(() => adoptBasalt(dir))}>
            {busy ? "Checking…" : "Use it"}
          </Button>
          {fresh}
        </div>
      )}
      {error ? <p role="alert" className="m-0 text-error">{error}</p> : null}
    </div>
  );
}
