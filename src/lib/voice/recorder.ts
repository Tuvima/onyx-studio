import { armMicrophone } from "../api";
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
  // Linux only allows the microphone right after the button is pressed; elsewhere this does nothing.
  await armMicrophone();
  const stream = await navigator.mediaDevices.getUserMedia({ audio: { channelCount: 1, echoCancellation: true, noiseSuppression: true }, video: false });
  let ctx: AudioContext;
  let source: MediaStreamAudioSourceNode;
  let node: ScriptProcessorNode;
  try {
    ctx = new AudioContext();
    source = ctx.createMediaStreamSource(stream);
    // A script processor is old but needs no extra file, which keeps the app's strict content rules.
    node = ctx.createScriptProcessor(4096, 1, 1);
  } catch (e) {
    // Never leave the microphone on when listening couldn't start.
    stream.getTracks().forEach((t) => t.stop());
    throw e;
  }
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
