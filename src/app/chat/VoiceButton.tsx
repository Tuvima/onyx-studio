import { useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { Loader2, Mic, Square } from "lucide-react";
import { downloadSpeechModel, getSpeechStatus, isMobile, onProgress, transcribeAudio } from "../../lib/api";
import { micErrorMessage, startRecording, type Recording } from "../../lib/voice/recorder";
import { Button, ErrorState, cx, toShownError } from "../../components";

/** What the system asks the first time, in plain words. */
export const MIC_PROMISE = "Onyx Studio uses the microphone only while you hold the button. Speech is turned into text on this device.";

/** A press longer than this counts as "hold to talk": letting go ends the recording. A short tap toggles instead. */
const HOLD_MS = 500;

type Phase = "idle" | "recording" | "working";

/**
 * The microphone button. Hold it while you talk, or tap once to start and once to stop. The words go into the
 * message box for you to read and change; nothing is sent until you press Send. Speech is turned into text on this
 * computer, so nothing you say goes to the cloud. The first use downloads the speech model (about 150 MB).
 */
export function VoiceButton({ onText }: { onText: (text: string) => void }) {
  const qc = useQueryClient();
  const status = useQuery({ queryKey: ["speech-status"], queryFn: getSpeechStatus });
  const [phase, setPhase] = useState<Phase>("idle");
  const [offer, setOffer] = useState(false);
  const [percent, setPercent] = useState<number | null>(null);
  const [downloading, setDownloading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const rec = useRef<Recording | null>(null);
  const pressedAt = useRef<number | null>(null);
  const stopping = useRef(false);
  // Let go while the microphone was still starting (a long hold): stop as soon as it has started.
  const releasedWhileStarting = useRef(false);
  const alive = useRef(true);

  useEffect(() => {
    let off: (() => void) | undefined;
    void onProgress((p) => {
      if (p.job === "speech") setPercent(p.total > 0 ? Math.round((p.done / p.total) * 100) : null);
    }).then((u) => (off = u));
    alive.current = true;
    return () => {
      alive.current = false;
      off?.();
      rec.current?.cancel();
      rec.current = null;
    };
  }, []);

  if (isMobile() || !status.data?.available) return null;

  async function begin() {
    setError(null);
    releasedWhileStarting.current = false;
    try {
      const r = await startRecording();
      if (!alive.current) {
        // The chat closed while the microphone was starting: turn it off at once.
        r.cancel();
        return;
      }
      rec.current = r;
      setPhase("recording");
      if (releasedWhileStarting.current) {
        releasedWhileStarting.current = false;
        void finish();
      }
    } catch (e) {
      setError(micErrorMessage(e));
    }
  }

  async function finish() {
    const r = rec.current;
    if (!r || stopping.current) return;
    stopping.current = true;
    rec.current = null;
    setPhase("working");
    try {
      const pcm = await r.stop();
      const text = (await transcribeAudio(pcm)).trim();
      if (text) onText(text);
      else setError("Nothing was heard. Try again, a little closer to the microphone.");
    } catch (e) {
      setError(toShownError(e).message);
    } finally {
      stopping.current = false;
      setPhase("idle");
    }
  }

  function press() {
    if (phase === "working") return;
    if (phase === "recording") {
      pressedAt.current = null;
      void finish();
      return;
    }
    if (!status.data?.modelReady) {
      setOffer(true);
      return;
    }
    pressedAt.current = Date.now();
    void begin();
  }

  function release() {
    const at = pressedAt.current;
    pressedAt.current = null;
    if (at === null || Date.now() - at <= HOLD_MS) return;
    // A hold: stop listening now, or as soon as the microphone has started.
    if (rec.current) void finish();
    else releasedWhileStarting.current = true;
  }

  async function download() {
    setDownloading(true);
    setError(null);
    setPercent(0);
    try {
      qc.setQueryData(["speech-status"], await downloadSpeechModel());
      setOffer(false);
    } catch (e) {
      setError(toShownError(e).message);
    } finally {
      setDownloading(false);
      setPercent(null);
    }
  }

  const recording = phase === "recording";
  const mb = Math.round((status.data.modelBytes || 0) / 1_000_000);
  return (
    <>
      {/* Same 32 px round button as + and Send, with a 16 px icon. */}
      <button
        type="button"
        className={cx(
          "inline-flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-full transition-colors disabled:cursor-not-allowed disabled:opacity-60",
          recording ? "border-0 bg-ember-500 text-stone-950 hover:bg-ember-400" : "border border-stone-700 bg-transparent text-stone-200 hover:bg-stone-850",
        )}
        aria-label={recording ? "Stop and turn what you said into text" : "Speak instead of typing"}
        aria-pressed={recording}
        title={MIC_PROMISE}
        disabled={phase === "working"}
        onPointerDown={(e) => {
          if (e.button === 0) press();
        }}
        onPointerUp={release}
        // A screen reader's "activate" sends a click with no press before it.
        onClick={(e) => {
          if (e.detail === 0) press();
        }}
        onKeyDown={(e) => {
          // Keyboard: Space or Enter toggles (a held key can't tell hold from tap).
          if ((e.key === " " || e.key === "Enter") && !e.repeat) {
            e.preventDefault();
            press();
          }
        }}
      >
        {phase === "working" ? <Loader2 size={16} aria-hidden="true" className="animate-spin" /> : recording ? <Square size={16} aria-hidden="true" /> : <Mic size={16} aria-hidden="true" />}
      </button>
      {recording ? (
        <span role="status" className="flex items-center gap-2 text-ember-400">
          <span className="size-2 animate-pulse rounded-full bg-ember-500" aria-hidden="true" />
          Listening… let go, or tap again, to finish
        </span>
      ) : null}
      {phase === "working" ? (
        <span role="status" className="text-text-secondary">
          Turning your words into text…
        </span>
      ) : null}
      {offer && !status.data.modelReady ? (
        <div role="group" aria-label="Download the speech model" className="flex basis-full flex-col gap-2 rounded-lg bg-stone-950 p-3">
          <p className="m-0 text-stone-200">
            To type what you say, Onyx Studio needs a speech model: a one-time download of about {mb} MB from Hugging Face. {MIC_PROMISE}
          </p>
          <div className="flex gap-2">
            <Button variant="primary" size="sm" disabled={downloading} onClick={() => void download()}>
              {downloading ? (percent ? `Downloading ${percent}%` : "Downloading…") : `Download (${mb} MB)`}
            </Button>
            <Button variant="ghost" size="sm" disabled={downloading} onClick={() => setOffer(false)}>
              Not now
            </Button>
          </div>
        </div>
      ) : null}
      {error ? (
        <div className="basis-full">
          <ErrorState message={error} fixLabel="Dismiss" onFix={() => setError(null)} />
        </div>
      ) : null}
    </>
  );
}
