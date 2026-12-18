import { sandboxPageUrl } from "../api";
import { BOOT_TIMEOUT_MS, MAX_IMAGE_BYTES, MAX_IMAGES, MAX_INPUT_BYTES, MAX_OUTPUT_FILE_BYTES, MAX_OUTPUT_FILES, RUN_TIMEOUT_MS, truncateOutput } from "./limits";
import type { FromFrame, FromWorker, InputFile, OutputFile, ToWorker } from "./protocol";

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
  /** Makes a fresh sandbox. Every run gets its own and it is thrown away after. */
  spawn?: () => WorkerLike;
  runMs?: number;
  bootMs?: number;
}

/** True when `m` is a well-formed answer (the sandbox is not trusted to send one). */
function validResult(m: Extract<FromWorker, { type: "result" }>): boolean {
  const r = m.result as Partial<SandboxRun> | undefined;
  return (
    !!r &&
    typeof r.stdout === "string" &&
    typeof r.stderr === "string" &&
    (r.error === null || typeof r.error === "string") &&
    Array.isArray(r.images) &&
    r.images.every((i) => typeof i === "string") &&
    Array.isArray(r.files) &&
    r.files.every((f) => typeof f?.name === "string" && f.data instanceof Uint8Array)
  );
}

/**
 * A fresh sandbox: a hidden `<iframe sandbox="allow-scripts">` on the sandbox's own address (anonymous origin,
 * no network, its own policy), which starts the worker that runs Python. Talking to it looks like talking to a
 * worker. Only messages from that very frame are listened to; `terminate` removes the frame, which ends its
 * worker and anything still running in it.
 */
export function spawnFrame(doc: Document = document, src: string = sandboxPageUrl()): WorkerLike {
  const frame = doc.createElement("iframe");
  frame.setAttribute("sandbox", "allow-scripts");
  frame.setAttribute("aria-hidden", "true");
  frame.setAttribute("title", "Python sandbox");
  frame.tabIndex = -1;
  frame.style.display = "none";
  const win = doc.defaultView ?? window;
  let ready = false;
  let waiting: ToWorker | null = null;
  const send = (m: ToWorker) => {
    // The frame's origin is anonymous, so it can't be named here; the message goes to this one frame only.
    const buffers = [...new Set(m.files.map((f) => f.data.buffer))] as ArrayBuffer[];
    frame.contentWindow?.postMessage(m, "*", buffers);
  };
  const listen = (e: MessageEvent) => {
    if (!frame.contentWindow || e.source !== frame.contentWindow) return;
    const d = e.data as FromFrame | null;
    if (d?.type === "ready") {
      if (!ready) {
        ready = true;
        if (waiting) send(waiting);
        waiting = null;
      }
    } else if (d?.type === "crashed") {
      w.onerror?.({});
    } else if (d?.type === "started" || (d?.type === "result" && validResult(d))) {
      w.onmessage?.({ data: d });
    }
  };
  const w: WorkerLike = {
    onmessage: null,
    onerror: null,
    postMessage(m) {
      if (ready) send(m);
      else waiting = m;
    },
    terminate() {
      win.removeEventListener("message", listen);
      frame.remove();
    },
  };
  win.addEventListener("message", listen);
  frame.src = src;
  doc.body.appendChild(frame);
  return w;
}

const secs = (ms: number) => Math.round(ms / 1000);

/**
 * Runs Python code in a brand-new sandbox. The code gets `runMs` (30 s) once it has started; past that the
 * sandbox is removed, so runaway code (an endless loop, a huge allocation) can't keep running. The timers are
 * kept here, outside the sandbox, so nothing inside it can stop them.
 */
export function runInSandbox(code: string, files: InputFile[] = [], options: RunOptions = {}): Promise<SandboxRun> {
  const { spawn = spawnFrame, runMs = RUN_TIMEOUT_MS, bootMs = BOOT_TIMEOUT_MS } = options;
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
    let running = false;
    worker.onmessage = (e) => {
      const m = e.data;
      if (m.type === "started") {
        // Only the first "started" counts: nothing from the sandbox can push the 30 seconds back.
        if (running) return;
        running = true;
        clearTimeout(timer);
        timer = setTimeout(
          () => finish({ ...empty, error: `The code ran for more than ${secs(runMs)} seconds and was stopped. Nothing it made was kept.` }),
          runMs,
        );
      } else if (m.type === "result") {
        const r = m.result;
        // The limits are applied again here, whatever the sandbox sent.
        let total = 0;
        const kept = r.files.slice(0, MAX_OUTPUT_FILES).filter((f) => (total += f.data.byteLength) <= MAX_OUTPUT_FILE_BYTES);
        finish({
          stdout: truncateOutput(r.stdout).text,
          stderr: truncateOutput(r.stderr).text,
          error: r.error === null ? null : r.error.slice(0, 2000),
          images: r.images.slice(0, MAX_IMAGES).filter((b) => b.length <= (MAX_IMAGE_BYTES / 3) * 4),
          files: kept,
        });
      }
    };
    worker.onerror = () => finish({ ...empty, error: "Python stopped unexpectedly." });
    worker.postMessage({ type: "run", code, files });
  });
}
