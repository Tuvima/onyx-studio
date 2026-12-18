import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { cancelMoveModels, moveModelsFolder, onProgress, pickFolder } from "../../lib/api";
import type { Progress as ProgressEvent } from "../../lib/api";
import { Button, Dialog, ErrorState, Progress, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { inputClass } from "./ui";

/** Moves the models folder: choose a folder (picker, or type a path in the browser preview), then a progress bar. */
export function MoveModelsDialog({ open, onClose, current }: { open: boolean; onClose: () => void; current: string }) {
  const qc = useQueryClient();
  const [folder, setFolder] = useState("");
  const [moving, setMoving] = useState(false);
  const [done, setDone] = useState(false);
  const [progress, setProgress] = useState<ProgressEvent | null>(null);
  const [error, setError] = useState<ShownError | null>(null);
  const [stopped, setStopped] = useState(false);
  const [stopping, setStopping] = useState(false);

  useEffect(() => {
    if (open) {
      setFolder("");
      setMoving(false);
      setDone(false);
      setProgress(null);
      setError(null);
      setStopped(false);
      setStopping(false);
    }
  }, [open]);

  useEffect(() => {
    if (!moving) return;
    let off: (() => void) | undefined;
    let cancelled = false;
    void onProgress((p) => p.job === "move-models" && setProgress(p)).then((u) => {
      if (cancelled) u();
      else off = u;
    });
    return () => {
      cancelled = true;
      off?.();
    };
  }, [moving]);

  async function choose() {
    try {
      const picked = await pickFolder(current);
      if (picked) setFolder(picked);
    } catch (e) {
      setError(toShownError(e));
    }
  }

  async function move() {
    setError(null);
    setStopped(false);
    setStopping(false);
    setMoving(true);
    try {
      await moveModelsFolder(folder.trim());
      await qc.refetchQueries({ queryKey: ["locations"] });
      void qc.invalidateQueries({ queryKey: ["local-models"] });
      void qc.invalidateQueries({ queryKey: ["drives"] });
      setDone(true);
    } catch (e) {
      if ((e as { code?: unknown } | null)?.code === "cancelled") setStopped(true);
      else setError(toShownError(e));
    } finally {
      setMoving(false);
      setStopping(false);
    }
  }

  async function stop() {
    setStopping(true);
    try {
      await cancelMoveModels();
    } catch (e) {
      setStopping(false);
      setError(toShownError(e));
    }
  }

  const percent = progress && progress.total > 0 ? (progress.done / progress.total) * 100 : null;
  const same = folder.trim() === current;
  return (
    <Dialog
      open={open}
      onClose={moving ? () => {} : onClose}
      title="Move your models"
      description="Your downloaded models are copied to the new folder, then removed from the old one. Pick a fast SSD with plenty of room."
      footer={
        done ? (
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            {moving ? (
              <Button variant="ghost" onClick={() => void stop()} disabled={stopping}>
                {stopping ? "Cancelling…" : "Cancel the move"}
              </Button>
            ) : (
              <Button variant="ghost" onClick={onClose}>
                Cancel
              </Button>
            )}
            <Button variant="primary" onClick={() => void move()} disabled={moving || folder.trim() === "" || same}>
              {moving ? "Moving…" : "Move models"}
            </Button>
          </>
        )
      }
    >
      <div className="flex flex-col gap-3">
        <p className="m-0 text-text-secondary">Now in: <span className="text-stone-50">{current}</span></p>
        {done ? (
          <p role="status" className="m-0 text-ok">Your models are in their new folder.</p>
        ) : (
          <>
            <label htmlFor="move-folder" className="text-[13px] text-text-secondary">
              New folder
            </label>
            <div className="flex flex-wrap gap-2.5">
              <input id="move-folder" value={folder} onChange={(e) => setFolder(e.target.value)} disabled={moving} placeholder="D:\Onyx Studio Models" className={`${inputClass} flex-1`} />
              <Button onClick={() => void choose()} disabled={moving}>
                Choose a folder
              </Button>
            </div>
            {same ? <p className="m-0 text-[13px] text-ember-300">That's where your models are already.</p> : null}
          </>
        )}
        {moving ? <Progress value={percent} label="Moving models" /> : null}
        {moving ? <p className="m-0 text-[13px] text-text-secondary">{progress?.message || "Copying files. This can take a few minutes. Keep Onyx Studio open."}</p> : null}
        {stopped ? (
          <p role="status" className="m-0 text-text-secondary">
            Move cancelled. Your models are still in <span className="text-stone-50">{current}</span>, and nothing was changed there.
          </p>
        ) : null}
        {error ? <ErrorState message={error.message} details={error.details} fixLabel="Try again" onFix={() => void move()} /> : null}
      </div>
    </Dialog>
  );
}

