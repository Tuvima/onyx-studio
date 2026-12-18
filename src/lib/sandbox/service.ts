import { useSyncExternalStore } from "react";
import { onSandboxRun, sandboxInputFiles, submitSandboxResult } from "../api";
import type { SandboxRequest } from "../api";
import { MAX_OUTPUT_BYTES, truncateOutput } from "./limits";
import { runInSandbox, type RunOptions } from "./host";
import type { InputFile, OutputFile } from "./protocol";

/** What a finished run left on this screen: pictures and files to download. They are never written to disk by us. */
export interface RunOutputs {
  images: { name: string; url: string }[];
  files: OutputFile[];
}

const outputs = new Map<string, RunOutputs>();
const listeners = new Set<() => void>();
const approved = new Set<string>();
const key = (chatId: string, callId: string) => `${chatId}\u0000${callId}`;

/** The screen where the person pressed "Allow once" is the one that runs the code. Call before answering the card. */
export function markApproved(chatId: string, callId: string) {
  approved.add(key(chatId, callId));
}

export function getRunOutputs(callId: string): RunOutputs | undefined {
  return outputs.get(callId);
}

export function useRunOutputs(callId: string | undefined): RunOutputs | undefined {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => (callId ? outputs.get(callId) : undefined),
  );
}

function decode(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** Runs one request the PC sent, if this screen approved it, and sends the result back. */
export async function handleSandboxRequest(req: SandboxRequest, options: RunOptions = {}): Promise<boolean> {
  const k = key(req.chatId, req.callId);
  if (!approved.delete(k)) return false;
  let files: InputFile[] = [];
  try {
    if (req.hasFolder) files = (await sandboxInputFiles(req.chatId, req.callId)).map((f) => ({ path: f.path, data: decode(f.dataBase64) }));
  } catch {
    await submitSandboxResult(req.chatId, req.callId, { stdout: "", stderr: "", error: "The folder for Python couldn't be read.", images: [], outputFiles: [] }).catch(() => {});
    return true;
  }
  const run = await runInSandbox(req.code, files, options);
  outputs.set(req.callId, {
    images: run.images.map((b, i) => ({ name: `figure-${i + 1}.png`, url: `data:image/png;base64,${b}` })),
    files: run.files,
  });
  listeners.forEach((l) => l());
  await submitSandboxResult(req.chatId, req.callId, {
    stdout: truncateOutput(run.stdout, MAX_OUTPUT_BYTES).text,
    stderr: truncateOutput(run.stderr, MAX_OUTPUT_BYTES).text,
    error: run.error,
    images: run.images.map((b, i) => ({ name: `figure-${i + 1}.png`, dataBase64: b })),
    outputFiles: run.files.map((f) => f.name),
  }).catch(() => {});
  return true;
}

/** Starts listening for Python requests. Returns a function that stops. */
export function startSandboxService(): () => void {
  let stop: (() => void) | null = null;
  let cancelled = false;
  void onSandboxRun((req) => void handleSandboxRequest(req)).then((u) => {
    if (cancelled) u();
    else stop = u;
  });
  return () => {
    cancelled = true;
    stop?.();
  };
}
