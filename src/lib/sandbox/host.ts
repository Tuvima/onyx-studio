import { BOOT_TIMEOUT_MS, MAX_INPUT_BYTES, RUN_TIMEOUT_MS, truncateOutput } from "./limits";
import type { FromWorker, InputFile, OutputFile, ToWorker } from "./protocol";

/** The part of a Worker the screen uses (tests give a fake). */
export interface WorkerLike {
  postMessage(message: ToWorker): void;
  terminate(): void;
  onmessage: ((e: { data: FromWorker }) => void) | null;
  onerror: ((e: { message?: string }) => void) | null;
}

export interface SandboxRun {
  stdout: string;
  stderr: string;
  /** Set when the code could not run or was stopped (time, memory, Python missing). */
  error: string | null;
  images: string[];
  files: OutputFile[];
}

export interface RunOptions {
  /** Makes a fresh worker. Every run gets its own and it is thrown away after. */
  spawn?: () => WorkerLike;
  runMs?: number;
  bootMs?: number;
}

export function spawnWorker(): WorkerLike {
  return new Worker(new URL("./worker.ts", import.meta.url), { type: "module" }) as unknown as WorkerLike;
}

const secs = (ms: number) => Math.round(ms / 1000);

/**
 * Runs Python code in a brand-new isolated worker. The code gets `runMs` (30 s) once it has started; past
 * that the worker is terminated, so runaway code (an endless loop, a huge allocation) can't keep running.
 */
export function runInSandbox(code: string, files: InputFile[] = [], options: RunOptions = {}): Promise<SandboxRun> {
  const { spawn = spawnWorker, runMs = RUN_TIMEOUT_MS, bootMs = BOOT_TIMEOUT_MS } = options;
  const empty = { stdout: "", stderr: "", images: [], files: [] };
  if (files.reduce((n, f) => n + f.data.byteLength, 0) > MAX_INPUT_BYTES) {
    return Promise.resolve({ ...empty, error: "The folder is bigger than 50 MB, so it can't be copied in for Python." });
  }
  return new Promise<SandboxRun>((resolve) => {
    let worker: WorkerLike;
    try {
      worker = spawn();
    } catch {
      resolve({ ...empty, error: "Python couldn't start in this copy of Onyx Studio." });
      return;
    }
    let timer: ReturnType<typeof setTimeout>;
    let finished = false;
    const finish = (run: SandboxRun) => {
      if (finished) return;
      finished = true;
      clearTimeout(timer);
      worker.onmessage = null;
      worker.onerror = null;
      worker.terminate();
      resolve(run);
    };
    timer = setTimeout(() => finish({ ...empty, error: "Python took too long to start and was stopped." }), bootMs);
    worker.onmessage = (e) => {
      const m = e.data;
      if (m.type === "started") {
        clearTimeout(timer);
        timer = setTimeout(
          () => finish({ ...empty, error: `The code ran for more than ${secs(runMs)} seconds and was stopped. Nothing it made was kept.` }),
          runMs,
        );
      } else if (m.type === "result") {
        const r = m.result;
        finish({
          stdout: truncateOutput(r.stdout).text,
          stderr: truncateOutput(r.stderr).text,
          error: r.error,
          images: r.images,
          files: r.files,
        });
      }
    };
    worker.onerror = () => finish({ ...empty, error: "Python stopped unexpectedly." });
    worker.postMessage({ type: "run", code, files });
  });
}
