/** Messages between the screen and the sandbox worker (P42). */

export interface InputFile {
  /** Path inside the picked folder, with `/` between parts. */
  path: string;
  data: Uint8Array;
}

export interface OutputFile {
  name: string;
  data: Uint8Array;
}

export type ToWorker = { type: "run"; code: string; files: InputFile[] };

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
