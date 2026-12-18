import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { downloadSpeechModel, getSpeechStatus, onProgress, removeSpeechModel } from "../../lib/api";
import { canReadAloud } from "../../lib/voice/readAloud";
import { Button, ErrorState, toShownError } from "../../components";
import { usePrefs } from "../chat/prefs";
import { SwitchRow } from "./ui";

/** Settings > General > Advanced: "Read replies aloud automatically" (the system's voices; nothing is sent anywhere). */
export function ReadAloudRow() {
  const on = usePrefs((s) => s.readAloud);
  const setOn = usePrefs((s) => s.setReadAloud);
  if (!canReadAloud()) return null;
  return (
    <div className="border-b border-stone-850 px-5 py-3.5">
      <SwitchRow
        first
        title="Read replies aloud automatically"
        description="Each new reply is read out with your computer's own voice. Nothing is sent anywhere. You can also press the speaker button under any reply."
        checked={on}
        onChange={setOn}
      />
    </div>
  );
}

/** The speech model used by the microphone button: download or remove it (about 150 MB). */
export function SpeechModelRow() {
  const qc = useQueryClient();
  const status = useQuery({ queryKey: ["speech-status"], queryFn: getSpeechStatus });
  const [percent, setPercent] = useState<number | null>(null);
  useEffect(() => {
    let off: (() => void) | undefined;
    void onProgress((p) => {
      if (p.job === "speech") setPercent(p.stage === "done" || p.total === 0 ? null : Math.round((p.done / p.total) * 100));
    }).then((u) => (off = u));
    return () => off?.();
  }, []);
  const download = useMutation({ mutationFn: downloadSpeechModel, onSuccess: (s) => qc.setQueryData(["speech-status"], s) });
  const remove = useMutation({ mutationFn: removeSpeechModel, onSuccess: (s) => qc.setQueryData(["speech-status"], s) });
  const s = status.data;
  if (!s?.available) return null;
  const mb = Math.round(s.modelBytes / 1_000_000);
  return (
    <div className="flex flex-col gap-2 border-b border-stone-850 px-5 py-3.5">
      <div className="flex items-center gap-4">
        <div className="flex min-w-0 flex-1 flex-col gap-0.5">
          <span className="font-semibold text-stone-50">Speaking instead of typing</span>
          <span className="leading-snug text-text-secondary">
            Speech is turned into text on this computer with a {mb} MB model from Hugging Face. Nothing you say is sent to the cloud.
            {s.modelReady ? " The model is ready." : " It downloads the first time you use the microphone button, or here."}
          </span>
        </div>
        {s.modelReady ? (
          <Button variant="secondary" disabled={remove.isPending} onClick={() => remove.mutate()}>
            Remove the model
          </Button>
        ) : (
          <Button variant="secondary" disabled={download.isPending} onClick={() => download.mutate()}>
            {download.isPending ? (percent === null ? "Downloading…" : `Downloading ${percent}%`) : `Download (${mb} MB)`}
          </Button>
        )}
      </div>
      {download.error ? <ErrorState message={toShownError(download.error).message} /> : null}
      {remove.error ? <ErrorState message={toShownError(remove.error).message} /> : null}
    </div>
  );
}
