import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { checkBasaltUpdate, getBasaltUpdateState, onProgress, onUpdateState, rollbackBasalt, updateBasalt } from "../../lib/api";
import type { UpdateResult, UpdateState } from "../../lib/api";

export const UPDATE_KEY = ["basalt-update"] as const;

/** What the progress line says while an update runs. */
export interface UpdateProgress {
  message: string;
  /** 0 to 100 while a download runs, otherwise null. */
  percent: number | null;
}

/** Shared by the Dashboard banner, Settings > This computer and Settings > Advanced. */
export function useBasaltUpdate() {
  const qc = useQueryClient();
  const state = useQuery({ queryKey: UPDATE_KEY, queryFn: getBasaltUpdateState,
    staleTime: 60_000,
    // While the first start of a new version is watched, look again soon.
    refetchInterval: (q) => (q.state.data?.unverified ? 5000 : false),
  });
  const [progress, setProgress] = useState<UpdateProgress | null>(null);
  const [result, setResult] = useState<UpdateResult | null>(null);

  // Pushed changes (the daily check, a finished update) refresh the same cache entry.
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onUpdateState((next) => qc.setQueryData(UPDATE_KEY, next)).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [qc]);

  // Progress lines for the update job (download, check, install, restart).
  useEffect(() => {
    let off: (() => void) | undefined;
    let cancelled = false;
    void onProgress((p) => {
      if (p.job !== "update") return;
      setProgress({ message: p.message, percent: p.stage === "download" && p.total > 0 ? (p.done / p.total) * 100 : null });
    }).then((unsub) => {
      if (cancelled) unsub();
      else off = unsub;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, []);

  const finish = async (r: UpdateResult) => {
    setResult(r);
    setProgress(null);
    await qc.invalidateQueries({ queryKey: UPDATE_KEY });
    await qc.invalidateQueries({ queryKey: ["install-status"] });
    await qc.invalidateQueries({ queryKey: ["server-status"] });
  };

  const update = useMutation({
    mutationFn: (allowUntested: boolean) => {
      setResult(null);
      setProgress({ message: "Getting ready…", percent: null });
      return updateBasalt(allowUntested);
    },
    onSuccess: finish,
    onError: () => setProgress(null),
  });
  const rollback = useMutation({
    mutationFn: () => {
      setResult(null);
      setProgress({ message: "Going back…", percent: null });
      return rollbackBasalt();
    },
    onSuccess: finish,
    onError: () => setProgress(null),
  });
  const check = useMutation({
    mutationFn: checkBasaltUpdate,
    onSuccess: (next: UpdateState) => qc.setQueryData(UPDATE_KEY, next),
  });

  return {
    state: state.data,
    working: update.isPending || rollback.isPending,
    progress,
    result,
    error: update.error ?? rollback.error ?? null,
    update: (allowUntested = false) => update.mutate(allowUntested),
    rollback: () => rollback.mutate(),
    check,
    dismiss: () => {
      setResult(null);
      update.reset();
      rollback.reset();
    },
  };
}

export type BasaltUpdate = ReturnType<typeof useBasaltUpdate>;
