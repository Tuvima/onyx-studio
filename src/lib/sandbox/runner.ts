import { bundledOnlyFetch, capMemory, lockDown } from "./lockdown";
import { DATA_DIR, MAX_IMAGE_BYTES, MAX_IMAGES, MAX_MEMORY_BYTES, MAX_OUTPUT_FILE_BYTES, MAX_OUTPUT_FILES, OUT_DIR, truncateOutput } from "./limits";
import type { FromWorker, InputFile, OutputFile, ToRunner, WorkerResult } from "./protocol";

/** The small part of Pyodide the sandbox uses (tests give a fake). */
export interface PyodideLike {
  runPython(code: string): unknown;
  runPythonAsync(code: string, options?: { globals?: unknown }): Promise<unknown>;
  loadPackagesFromImports(code: string): Promise<void>;
  setStdout(options: { batched: (line: string) => void }): void;
  setStderr(options: { batched: (line: string) => void }): void;
  globals: { get(name: string): unknown };
  FS: {
    mkdirTree(path: string): void;
    writeFile(path: string, data: Uint8Array): void;
    chmod(path: string, mode: number): void;
    chdir(path: string): void;
    readdir(path: string): string[];
    readFile(path: string): Uint8Array;
    stat(path: string): { mode: number; size: number };
    isDir(mode: number): boolean;
  };
}

export type Loader = (options: { indexURL: string; lockFileURL: string }) => Promise<PyodideLike>;

/** The pieces of a worker's global scope that the runner touches. */
export interface WorkerScope extends Record<string, unknown> {
  fetch: (input: string, init?: RequestInit) => Promise<Response>;
  postMessage: (message: unknown, transfer?: Transferable[]) => void;
  WebAssembly?: Parameters<typeof capMemory>[0];
}

/**
 * Python's side of the lock: no `pyodide.http`, no `micropip`, matplotlib draws to a picture and never to a
 * screen. This is a second lock; the first is that the JavaScript doors are closed (see `lockdown.ts`).
 */
export const PRELUDE = `
import sys, os, warnings
os.environ["MPLBACKEND"] = "Agg"
warnings.filterwarnings("ignore", category=DeprecationWarning)
for _name in ("micropip", "pyodide.http", "pyodide_http", "urllib3", "requests"):
    sys.modules[_name] = None
del _name
`;

/** Collects every open matplotlib figure as a base64 PNG, then closes them. */
export const FIGURES = `
def _onyx_figures(limit):
    import sys, io, base64
    plt = sys.modules.get("matplotlib.pyplot")
    if plt is None:
        return []
    out = []
    for n in plt.get_fignums()[:limit]:
        buf = io.BytesIO()
        plt.figure(n).savefig(buf, format="png", dpi=100, bbox_inches="tight")
        out.append(base64.b64encode(buf.getvalue()).decode("ascii"))
    plt.close("all")
    return out
_onyx_figures
`;

const READ_ONLY_FILE = 0o444;
const READ_ONLY_DIR = 0o555;

/** Copies the picked folder in and makes every file and folder read-only. */
export function mountInput(py: PyodideLike, files: InputFile[]) {
  const dirs = new Set<string>([DATA_DIR]);
  py.FS.mkdirTree(DATA_DIR);
  for (const f of files) {
    const clean = f.path.split("/").filter((p) => p && p !== "." && p !== "..");
    if (clean.length === 0) continue;
    for (let i = 1; i < clean.length; i++) {
      const d = `${DATA_DIR}/${clean.slice(0, i).join("/")}`;
      if (!dirs.has(d)) {
        py.FS.mkdirTree(d);
        dirs.add(d);
      }
    }
    const full = `${DATA_DIR}/${clean.join("/")}`;
    py.FS.writeFile(full, f.data);
    py.FS.chmod(full, READ_ONLY_FILE);
  }
  // Folders last (deepest first), because a read-only folder can't be written into.
  for (const d of [...dirs].sort((a, b) => b.length - a.length)) py.FS.chmod(d, READ_ONLY_DIR);
}

/** The files the code left in the writable folder, to be offered as downloads (never written to disk). */
export function collectOutput(py: PyodideLike): OutputFile[] {
  const out: OutputFile[] = [];
  let total = 0;
  const walk = (dir: string, prefix: string) => {
    for (const name of py.FS.readdir(dir)) {
      if (name === "." || name === "..") continue;
      const path = `${dir}/${name}`;
      const st = py.FS.stat(path);
      if (py.FS.isDir(st.mode)) {
        walk(path, `${prefix}${name}/`);
      } else if (out.length < MAX_OUTPUT_FILES && total + st.size <= MAX_OUTPUT_FILE_BYTES) {
        total += st.size;
        out.push({ name: `${prefix}${name}`, data: py.FS.readFile(path) });
      }
    }
  };
  walk(OUT_DIR, "");
  return out;
}

const BOOT_FAILED = "Python couldn't start. This copy of Onyx Studio may be missing its bundled Python files.";

/**
 * Handles one run inside a worker: starts Python (the only moment files are read, and only the app's own),
 * closes the network doors, runs the code, and answers once. The worker is thrown away after that.
 */
export function createRunner(scope: WorkerScope, loader: Loader) {
  // The real way to talk to the screen stays here; the global one is closed before the code runs.
  const post = scope.postMessage.bind(scope) as (m: FromWorker, t?: Transferable[]) => void;
  const realFetch = scope.fetch.bind(scope);
  let used = false;

  const answer = (result: WorkerResult) => post({ type: "result", result }, result.files.map((f) => f.data.buffer));
  const failed = (error: string, partial: Partial<WorkerResult> = {}) => answer({ stdout: "", stderr: "", images: [], files: [], ...partial, error });

  return async function onMessage(msg: ToRunner) {
    if (msg?.type !== "run" || used) return;
    used = true;
    let py: PyodideLike;
    try {
      // Python may never use more than its share of memory (before Python exists, so it can't undo it).
      if (scope.WebAssembly) capMemory(scope.WebAssembly, MAX_MEMORY_BYTES);
      // Start-up may read the app's own bundled Python files (under `base`, on the sandbox's own address) and
      // nothing else.
      const base = String(msg.base);
      Object.defineProperty(scope, "fetch", { value: bundledOnlyFetch(realFetch, base), writable: true, configurable: true });
      py = await loader({ indexURL: base, lockFileURL: `${base}pyodide-lock.json` });
      py.runPython(PRELUDE);
      mountInput(py, msg.files);
      py.FS.mkdirTree(OUT_DIR);
      py.FS.chdir(OUT_DIR);
      await py.loadPackagesFromImports(msg.code);
    } catch {
      return failed(BOOT_FAILED);
    }
    // From here on nothing can leave: every network door throws, and so does the global postMessage, so the
    // code can't send a forged answer. Only `post` above (out of its reach) can.
    lockDown(scope, ["postMessage"]);

    let stdout = "";
    let stderr = "";
    const room = (s: string) => s.length < 4 * 16 * 1024;
    py.setStdout({ batched: (l) => { if (room(stdout)) stdout += `${l}\n`; } });
    py.setStderr({ batched: (l) => { if (room(stderr)) stderr += `${l}\n`; } });
    post({ type: "started" });
    let error: string | null = null;
    try {
      const globals = (py.globals.get("dict") as () => unknown)();
      await py.runPythonAsync(msg.code, { globals });
    } catch (e) {
      const text = e instanceof Error ? e.message : String(e);
      if (/memory|out of bounds|RangeError/i.test(text) && !/Traceback/.test(text)) {
        error = "Python ran out of memory and was stopped.";
      } else {
        stderr += `${text}\n`;
      }
    }
    let images: string[] = [];
    let files: OutputFile[] = [];
    try {
      const figures = py.runPython(FIGURES) as (limit: number) => { toJs(): string[] };
      // A picture too big to hand back is left out (base64 is 4 characters for every 3 bytes).
      images = figures(MAX_IMAGES).toJs().filter((b) => b.length <= (MAX_IMAGE_BYTES / 3) * 4);
      files = collectOutput(py);
    } catch {
      // Nothing to offer; the text still goes back.
    }
    answer({ stdout: truncateOutput(stdout).text, stderr: truncateOutput(stderr).text, error, images, files });
  };
}
