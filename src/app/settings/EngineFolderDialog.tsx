import { useEffect, useState } from "react";
import { useQueryClient } from "@tanstack/react-query";
import { pickFolder, setLocations } from "../../lib/api";
import { Button, Dialog, ErrorState, toShownError } from "../../components";
import type { ShownError } from "../../components";
import { inputClass } from "./ui";

/** Changes where the Basalt engine lives. The engine is installed again there; the old folder is left alone. */
export function EngineFolderDialog({ open, onClose, current, models }: { open: boolean; onClose: () => void; current: string; models: string }) {
  const qc = useQueryClient();
  const [folder, setFolder] = useState("");
  const [busy, setBusy] = useState(false);
  const [done, setDone] = useState(false);
  const [error, setError] = useState<ShownError | null>(null);

  useEffect(() => {
    if (open) {
      setFolder("");
      setBusy(false);
      setDone(false);
      setError(null);
    }
  }, [open]);

  async function choose() {
    try {
      const picked = await pickFolder(current);
      if (picked) setFolder(picked);
    } catch (e) {
      setError(toShownError(e));
    }
  }

  async function save() {
    setBusy(true);
    setError(null);
    try {
      await setLocations(folder.trim(), models);
      await qc.refetchQueries({ queryKey: ["locations"] });
      // The engine banner notices there is no engine in the new folder and installs it there.
      void qc.invalidateQueries({ queryKey: ["install-status"] });
      setDone(true);
    } catch (e) {
      setError(toShownError(e));
    } finally {
      setBusy(false);
    }
  }

  const same = folder.trim() === current;
  return (
    <Dialog
      open={open}
      onClose={onClose}
      title="Change the engine folder"
      description="Onyx Studio will set the AI engine up again in the new folder (about 3 GB, downloaded in the background). Your models and chats are not touched. The old engine folder stays where it is, so you can delete it yourself."
      footer={
        done ? (
          <Button variant="primary" onClick={onClose}>
            Done
          </Button>
        ) : (
          <>
            <Button variant="ghost" onClick={onClose} disabled={busy}>
              Cancel
            </Button>
            <Button variant="primary" onClick={() => void save()} disabled={busy || folder.trim() === "" || same}>
              {busy ? "Saving…" : "Use this folder"}
            </Button>
          </>
        )
      }
    >
      <div className="flex flex-col gap-3">
        <p className="m-0 text-text-secondary">Now in: <span className="text-stone-50">{current}</span></p>
        {done ? (
          <p role="status" className="m-0 text-ok">Saved. The engine is being set up in the new folder.</p>
        ) : (
          <>
            <label htmlFor="engine-folder" className="text-[13px] text-text-secondary">
              New folder
            </label>
            <div className="flex flex-wrap gap-2.5">
              <input id="engine-folder" value={folder} onChange={(e) => setFolder(e.target.value)} disabled={busy} placeholder="D:\Onyx Studio\basalt" className={`${inputClass} flex-1`} />
              <Button onClick={() => void choose()} disabled={busy}>
                Choose a folder
              </Button>
            </div>
            {same ? <p className="m-0 text-[13px] text-ember-300">That's where the engine already is.</p> : null}
          </>
        )}
        {error ? <ErrorState message={error.message} details={error.details} fixLabel="Try again" onFix={() => void save()} /> : null}
      </div>
    </Dialog>
  );
}
