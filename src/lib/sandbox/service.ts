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

/** A Python card this screen allowed: the secret sent with the answer, and the exact code the person saw. */
interface Approval {
  secret: string;
  code: string;
}

const outputs = new Map<string, RunOutputs>();
const listeners = new Set<() => void>();
const approved = new Map<string, Approval>();
const key = (chatId: string, callId: string) => `${chatId}\u0000${callId}`;

/** The code of a `run_python` call, from its arguments (what the card shows and what may run). */
export function pythonCodeOf(args: string): string {
  try {
    const c = (JSON.parse(args) as { code?: unknown }).code;
    return typeof c === "string" ? c : "";
  } catch {
    return "";
  }
}

function hex(bytes: Uint8Array): string {
  return [...bytes].map((b) => b.toString(16).padStart(2, "0")).join("");
}

/**
 * The person pressed "Allow once" on a Python card on this screen: remember the code they saw and make a secret
 * for this card. Send the secret with the answer (`answerToolCall`); the PC then asks this screen, and only this
 * one, to run the code. Call [`forgetApproval`] if the answer is refused.
 */
export function approveHere(chatId: string, callId: string, code: string): string {
  const secret = hex(crypto.getRandomValues(new Uint8Array(32)));
  approved.set(key(chatId, callId), { secret, code });
  return secret;
}

/** The answer didn't go through (another screen answered first, or the card closed): nothing will run here. */
export function forgetApproval(chatId: string, callId: string) {
  approved.delete(key(chatId, callId));
}

export function getRunOutputs(chatId: string, callId: string): RunOutputs | undefined {
  return outputs.get(key(chatId, callId));
}

export function useRunOutputs(chatId: string | undefined, callId: string | undefined): RunOutputs | undefined {
  return useSyncExternalStore(
    (l) => {
      listeners.add(l);
      return () => listeners.delete(l);
    },
    () => (chatId && callId ? outputs.get(key(chatId, callId)) : undefined),
  );
}

function decode(b64: string): Uint8Array {
  const bin = atob(b64);
  const out = new Uint8Array(bin.length);
  for (let i = 0; i < bin.length; i++) out[i] = bin.charCodeAt(i);
  return out;
}

/** The SHA-256 of `s` as hex (how the PC names the screen that runs a call, without giving its secret away). */
async function sha256Hex(s: string): Promise<string> {
  return hex(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(s))));
}

const empty = { stdout: "", stderr: "", images: [], outputFiles: [] };

/**
 * The most picture data sent back to the PC with one result (base64 characters). A paired phone sends its result
 * over the network, where one request may be at most 2 MB; the pictures still show on this screen.
 */
export const MAX_RESULT_IMAGE_CHARS = 1_500_000;

/** The pictures that fit in one result, in order, and how many were left out. */
export function picturesToSend(images: string[]): { kept: string[]; left: number } {
  let total = 0;
  const kept: string[] = [];
  for (const b of images) {
    if (total + b.length > MAX_RESULT_IMAGE_CHARS) break;
    total += b.length;
    kept.push(b);
  }
  return { kept, left: images.length - kept.length };
}

/**
 * Runs one request the PC sent, only if this screen allowed that card and its answer is the one the PC took
 * (the request names the allowing screen by its secret's SHA-256), and only the exact code the person saw.
 * Every screen gets every request; all but one ignore it.
 */
export async function handleSandboxRequest(req: SandboxRequest, options: RunOptions = {}): Promise<boolean> {
  const k = key(req.chatId, req.callId);
  const mine = approved.get(k);
  if (!mine) return false;
  // Taken now, before anything waits, so the same request can never run twice.
  approved.delete(k);
  if ((await sha256Hex(mine.secret)) !== req.runner) return false;
  const send = (result: Parameters<typeof submitSandboxResult>[3]) => submitSandboxResult(req.chatId, req.callId, mine.secret, result).catch(() => {});
  if (req.code !== mine.code) {
    await send({ ...empty, error: "The code to run wasn't the code the person allowed, so it didn't run." });
    return true;
  }
  let files: InputFile[] = [];
  try {
    if (req.hasFolder) files = (await sandboxInputFiles(req.chatId, req.callId, mine.secret)).map((f) => ({ path: f.path, data: decode(f.dataBase64) }));
  } catch {
    await send({ ...empty, error: "The folder for Python couldn't be read." });
    return true;
  }
  const run = await runInSandbox(mine.code, files, options);
  outputs.set(k, {
    images: run.images.map((b, i) => ({ name: `figure-${i + 1}.png`, url: `data:image/png;base64,${b}` })),
    files: run.files,
  });
  listeners.forEach((l) => l());
  const pictures = picturesToSend(run.images);
  const note = pictures.left > 0 ? `\n[${pictures.left} picture(s) were too big to send to the AI; they show on the screen that ran the code.]` : "";
  await send({
    stdout: truncateOutput(run.stdout, MAX_OUTPUT_BYTES).text + note,
    stderr: truncateOutput(run.stderr, MAX_OUTPUT_BYTES).text,
    error: run.error,
    images: pictures.kept.map((b, i) => ({ name: `figure-${i + 1}.png`, dataBase64: b })),
    outputFiles: run.files.map((f) => f.name),
  });
  return true;
}

/** Starts listening for Python requests (once, for the whole app). Returns a function that stops. */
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
