import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getInstallStatus, getRole, installBasalt, onProgress, scanExisting } from "../../lib/api";
import { engineLater } from "../setup/setupState";
import type { Progress as ProgressEvent } from "../../lib/api";
import { Button, Progress, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { FoundBasalt } from "./FoundBasalt";

/**
 * A slim banner while the Basalt engine installs by itself (a host's first launch, or after an interrupted install).
 * The install code skips what is already done, so closing Onyx Studio and coming back carries on.
 */
export function EngineBanner() {
  const qc = useQueryClient();
  const role = useQuery({ queryKey: ["role"], queryFn: getRole, staleTime: 60_000 });
  const isHost = role.data === "host" || role.data === "limited-host";
  const status = useQuery({ queryKey: ["install-status"], queryFn: getInstallStatus, enabled: isHost, staleTime: 0 });
  const [progress, setProgress] = useState<ProgressEvent | null>(null);
  const [details, setDetails] = useState(false);
  const [error, setError] = useState<ShownError | null>(null);
  const started = useRef(false);
  // P29: before installing, look (without running anything) for a Basalt that is already here.
  const [freshChosen, setFreshChosen] = useState(false);
  const found = useQuery({ queryKey: ["scan-existing"], queryFn: () => scanExisting(), enabled: isHost, staleTime: Infinity, retry: false });

  // Setup: "Install the Basalt engine here" was unticked, so wait until the person asks for it.
  const later = useQuery({ queryKey: ["engine-later"], queryFn: engineLater, enabled: isHost, staleTime: Infinity });
  const [asked, setAsked] = useState(false);

  const install = useMutation({
    mutationFn: installBasalt,
    onSuccess: (doctor) => {
      if (!doctor.ok) {
        const bad = doctor.checks.find((c) => c.status === "fail");
        setError({ message: bad ? `${bad.title}: ${bad.detail}` : "The AI engine didn't pass its health check.", fix: bad?.fix ?? "Try again", details: null });
      } else {
        setError(null);
      }
      void qc.invalidateQueries({ queryKey: ["install-status"] });
      void qc.invalidateQueries({ queryKey: ["server-status"] });
    },
    onError: (e) => setError(toShownError(e)),
  });

  const needed = isHost && !!status.data && !(status.data.installed && status.data.doctorOk);

  const waitingForScan = needed && !freshChosen && (found.isPending || (found.data?.basalt.length ?? 0) > 0);

  useEffect(() => {
    if (needed && !waitingForScan && !started.current && later.isSuccess && (!later.data || asked)) {
      started.current = true;
      install.mutate();
    }
  }, [needed, waitingForScan, install, later.isSuccess, later.data, asked]);

  useEffect(() => {
    if (!install.isPending) return;
    let off: (() => void) | undefined;
    let cancelled = false;
    void onProgress((p) => {
      if (p.job !== "move-models") setProgress(p);
    }).then((u) => {
      if (cancelled) u();
      else off = u;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [install.isPending]);

  if (!needed && !install.isPending) return null;

  if (waitingForScan && found.data && found.data.basalt.length > 0 && !install.isPending) {
    return (
      <FoundBasalt
        candidate={found.data.basalt[0]}
        onFresh={() => setFreshChosen(true)}
        onUsed={() => void qc.invalidateQueries({ queryKey: ["install-status"] })}
      />
    );
  }

  if (needed && later.data && !asked && !install.isPending) {
    return (
      <div role="status" className="flex flex-wrap items-center gap-3 border-b border-stone-850 bg-stone-900 px-4 py-2">
        <span className="min-w-0 flex-1 text-stone-50">The Basalt engine isn&apos;t installed yet. Models need it to run.</span>
        <Button size="sm" variant="primary" onClick={() => setAsked(true)}>
          Install the engine
        </Button>
      </div>
    );
  }

  const percent = progress && progress.total > 0 ? Math.min(100, Math.floor((progress.done / progress.total) * 100)) : null;

  if (error && !install.isPending) {
    return (
      <div role="alert" className="flex flex-wrap items-center gap-3 border-b border-error/40 bg-error/10 px-4 py-2 text-stone-50">
        <span className="min-w-0 flex-1">The AI engine couldn&apos;t be set up. {error.message}</span>
        <Button
          size="sm"
          onClick={() => {
            setError(null);
            install.mutate();
          }}
        >
          Try again
        </Button>
      </div>
    );
  }

  return (
    <div role="status" className="flex flex-col gap-1.5 border-b border-stone-850 bg-stone-900 px-4 py-2">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1">
        <span className="text-stone-50">
          Getting the AI engine ready…{percent !== null ? ` ${percent}%` : ""}
        </span>
        <button
          type="button"
          aria-expanded={details}
          onClick={() => setDetails(!details)}
          className="min-h-8 cursor-pointer border-0 bg-transparent p-0 text-text-secondary underline"
        >
          {details ? "Hide details" : "Show details"}
        </button>
        <span className="text-xs text-text-secondary">You can keep using Onyx Studio and download a model meanwhile.</span>
      </div>
      <Progress label="Getting the AI engine ready" value={percent} />
      {details ? <p className="m-0 break-words text-xs text-text-secondary">{progress?.message || "Starting…"}</p> : null}
    </div>
  );
}
