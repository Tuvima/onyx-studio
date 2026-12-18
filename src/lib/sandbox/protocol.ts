/**
 * Messages of the Python sandbox (P42). Three places talk: the app's screen, the sandbox page (a hidden iframe on
 * its own address, `frame.ts`) and the worker inside it that runs Python (`worker.ts`).
 */

export interface InputFile {
  /** Path inside the picked folder, with `/` between parts. */
  path: string;
  data: Uint8Array;
}

export interface OutputFile {
  name: string;
  data: Uint8Array;
}

/** The screen's one request to the sandbox page. */
export type ToWorker = { type: "run"; code: string; files: InputFile[] };

/** What the sandbox page passes on to its worker: the request, plus where the bundled Python is. */
export type ToRunner = ToWorker & { base: string };

/** The worker's one answer. `error` is set when the code could not run or was stopped. */
export interface WorkerResult {
  stdout: string;
  stderr: string;
  error: string | null;
  /** PNG pictures (matplotlib figures) as base64. */
  images: string[];
  files: OutputFile[];
}

export type FromWorker = { type: "started" } | { type: "result"; result: WorkerResult };

/** What the worker tells the sandbox page while it loads: it is listening now, or it couldn't load. */
export type FromBoot = { type: "loaded" } | { type: "failed" };

/** What the sandbox page itself says: it is ready for the request, or its worker failed to start. */
export type FromFrame = FromWorker | { type: "ready" } | { type: "crashed" };
