import { useEffect, useState } from "react";
import { useMutation, useQuery } from "@tanstack/react-query";
import { downloadUpdate, listDownloads, onAppUpdateProgress, openReleasePage, restartToUpdate } from "../lib/api";
import { anyDownloadRunning, restartBlock, restartQuestion, useUpdateCheck, useUpdateStore } from "../lib/updates";
import { useStreamStore } from "../app/chat/streamStore";
import { Button } from "./Button";
import { Dialog } from "./Dialog";
import { toShownError } from "./toError";

/**
 * A quiet line in the sidebar footer when a newer Onyx Studio exists. The download happens in the
 * background after the person clicks; the app never restarts while a reply streams or a model downloads.
 */
export function UpdateNotice() {
  const check = useUpdateCheck();
  const { phase, asking, restartWhenIdle, setPhase, setAsking, setRestartWhenIdle } = useUpdateStore();
  const [notesOpen, setNotesOpen] = useState(false);
  const [percent, setPercent] = useState<number | null>(null);
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    void onAppUpdateProgress((p) => setPercent(p.total ? Math.min(100, Math.floor((p.done / p.total) * 100)) : null)).then((f) => {
      if (gone) f();
      else off = f;
    });
    return () => {
      gone = true;
      off?.();
    };
  }, []);
  const update = check.data?.status === "available" ? check.data : null;

  const replyStreaming = useStreamStore((s) => Object.values(s.streams).some((x) => !x.done));
  const downloads = useQuery({
    queryKey: ["update-busy-downloads"],
    queryFn: listDownloads,
    enabled: update !== null && phase === "ready",
    refetchInterval: 4000,
  });
  const modelDownloading = anyDownloadRunning(downloads.data ?? []);
  const block = restartBlock({ replyStreaming, modelDownloading });

  const download = useMutation({
    mutationFn: downloadUpdate,
    onMutate: () => {
      setPercent(null);
      setPhase("downloading");
    },
    onSuccess: () => setPhase("ready"),
    onError: () => setPhase("failed"),
  });
  const restart = useMutation({ mutationFn: restartToUpdate });

  // A restart the person asked for goes ahead as soon as nothing is running.
  useEffect(() => {
    if (restartWhenIdle && block === null && !restart.isPending) {
      setRestartWhenIdle(false);
      restart.mutate();
    }
  }, [restartWhenIdle, block, restart, setRestartWhenIdle]);

  if (!update) return null;
  const name = `Onyx Studio ${update.version ?? ""}`.trim();
  const whatsNew = (
    <button type="button" className="cursor-pointer border-0 bg-transparent p-0 text-xs text-text-secondary underline" onClick={() => setNotesOpen(true)}>
      What's new
    </button>
  );

  let body;
  if (!update.canInstall) {
    // The .deb cannot replace itself: send the person to the download page.
    body = (
      <>
        <span className="font-semibold text-stone-50">A new version is out</span>
        <span className="text-xs text-text-secondary">{name}</span>
        <Button size="sm" variant="secondary" className="mt-1 self-start" onClick={() => void openReleasePage()}>
          Download
        </Button>
      </>
    );
  } else if (phase === "downloading") {
    body = (
      <span className="text-xs text-text-secondary">
        Downloading {name} in the background…{percent !== null ? ` ${percent}%` : ""}
      </span>
    );
  } else if (phase === "ready") {
    body = (
      <>
        <span className="font-semibold text-stone-50">{name} is ready</span>
        {restartWhenIdle ? (
          <span className="text-xs text-text-secondary">Restarting as soon as the {block === "download" ? "download" : "reply"} finishes.</span>
        ) : asking && block ? (
          <>
            <span className="text-xs text-text-secondary">{restartQuestion(block)}</span>
            <span className="mt-1 flex gap-2">
              <Button size="sm" variant="secondary" onClick={() => { setAsking(false); setRestartWhenIdle(true); }}>
                Yes
              </Button>
              <Button size="sm" variant="ghost" onClick={() => setAsking(false)}>
                Not now
              </Button>
            </span>
          </>
        ) : (
          <Button size="sm" variant="secondary" className="mt-1 self-start" disabled={restart.isPending} onClick={() => (block ? setAsking(true) : restart.mutate())}>
            Restart to update
          </Button>
        )}
      </>
    );
  } else {
    body = (
      <>
        <span className="font-semibold text-stone-50">{name} is available</span>
        {phase === "failed" ? <span className="text-xs text-error">{download.error ? toShownError(download.error).message : "Couldn't download the update. Try again."}</span> : null}
        <Button size="sm" variant="secondary" className="mt-1 self-start" onClick={() => download.mutate()}>
          {phase === "failed" ? "Try again" : "Update"}
        </Button>
      </>
    );
  }

  return (
    <div role="status" className="flex flex-col gap-1 rounded-[10px] bg-stone-950 p-3">
      {body}
      {update.notes ? whatsNew : null}
      {restart.isError ? <span className="text-xs text-error">{toShownError(restart.error).message}</span> : null}
      <Dialog open={notesOpen} onClose={() => setNotesOpen(false)} title={`What's new in ${name}`} footer={<Button variant="primary" onClick={() => setNotesOpen(false)}>Close</Button>}>
        <p className="m-0 whitespace-pre-wrap text-stone-200">{update.notes}</p>
      </Dialog>
    </div>
  );
}
