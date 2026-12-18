import { MAX_SECONDS, samplesToBase64, toSpeechSamples } from "./pcm";

/** A microphone recording in progress. The sound stays on this computer. */
export interface Recording {
  /** Stops listening and returns the sound as 16 kHz mono 16-bit samples (base64). */
  stop: () => Promise<string>;
  /** Stops listening and throws the sound away. */
  cancel: () => void;
}

/** Plain words for why the microphone couldn't be used. */
export function micErrorMessage(e: unknown): string {
  const name = typeof e === "object" && e !== null ? (e as { name?: string }).name : undefined;
  if (name === "NotAllowedError" || name === "SecurityError") return "Onyx Studio isn't allowed to use the microphone. Allow it in your computer's privacy settings, then try again.";
  if (name === "NotFoundError" || name === "OverconstrainedError") return "No microphone was found. Plug one in, then try again.";
  if (name === "NotReadableError") return "The microphone is being used by another app. Close that app and try again.";
  return e instanceof Error && e.message ? e.message : "The microphone couldn't be used.";
}

/** Starts listening. Asks the system for the microphone the first time. */
export async function startRecording(): Promise<Recording> {
  if (typeof navigator === "undefined" || !navigator.mediaDevices?.getUserMedia) {
    throw new Error("This computer's web view can't use the microphone.");
  }
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true } });
  const ctx = new AudioContext();
  const source = ctx.createMediaStreamSource(stream);
  // A script processor is old but needs no extra file, which keeps the app's strict content rules.
  const node = ctx.createScriptProcessor(4096, 1, 1);
  const chunks: Float32Array[] = [];
  let samples = 0;
  const limit = ctx.sampleRate * MAX_SECONDS;
  node.onaudioprocess = (e) => {
    if (samples >= limit) return;
    const data = new Float32Array(e.inputBuffer.getChannelData(0));
    chunks.push(data);
    samples += data.length;
  };
  source.connect(node);
  node.connect(ctx.destination);
  const rate = ctx.sampleRate;
  const release = () => {
    node.onaudioprocess = null;
    node.disconnect();
    source.disconnect();
    stream.getTracks().forEach((t) => t.stop());
    void ctx.close();
  };
  return {
    stop: async () => {
      release();
      return samplesToBase64(toSpeechSamples(chunks, rate));
    },
    cancel: release,
  };
}
