/**
 * The sandbox page's only script (P42). It runs on the sandbox's own address with an anonymous origin (the app
 * shows it in `<iframe sandbox="allow-scripts">`), under a policy that allows no network
 * (`src-tauri/src/sandbox_scheme.rs`). It does one thing: take the app's one request, start the worker that runs
 * Python, and pass the worker's two messages back. It never runs or opens anything it is sent.
 *
 * Kept free of imports the app also uses, so the build puts it in its own file under `sandbox/`.
 */
import type { FromBoot, FromFrame, ToRunner, ToWorker } from "./protocol";
import workerUrl from "./worker.ts?worker&url";

/** The part of a Worker the page uses (tests give a fake). */
export interface PageWorker {
  postMessage(message: ToRunner, transfer: Transferable[]): void;
  onmessage: ((e: { data: unknown }) => void) | null;
  onerror: ((e: unknown) => void) | null;
}

/** The window the page lives in (tests give a fake). */
export interface PageWindow {
  parent: unknown;
  location: { href: string };
  addEventListener(type: "message", listener: (e: { source: unknown; data: unknown }) => void): void;
}

/**
 * The worker's one-line loader. The page's origin is anonymous, so a worker can't be started from the sandbox's
 * address directly (and a module worker can't start at all there): a classic worker made here (a `blob:`
 * address, which shares the page's origin and policy) loads the real worker, a module, from the sandbox's
 * address. `importScripts` is closed first, as in a module worker (Pyodide then loads the way it does in one).
 */
export function loaderSource(scriptUrl: string): string {
  return [
    `self.importScripts = function () { throw new TypeError("importScripts isn't available in the Python sandbox."); };`,
    `import(${JSON.stringify(scriptUrl)}).catch(function () { self.postMessage({ type: "failed" }); });`,
    "",
  ].join("\n");
}

/** Starts the worker (the policy allows `blob:` workers and scripts from the sandbox's address, nothing else). */
export function startWorker(scriptUrl: string): PageWorker {
  const boot = new Blob([loaderSource(scriptUrl)], { type: "text/javascript" });
  return new Worker(URL.createObjectURL(boot)) as unknown as PageWorker;
}

function isRun(m: unknown): m is ToWorker {
  const r = m as ToWorker | null;
  return !!r && r.type === "run" && typeof r.code === "string" && Array.isArray(r.files) && r.files.every((f) => typeof f?.path === "string" && f.data instanceof Uint8Array);
}

/** Wires the page: only the app (the parent window) may ask, only once; only the worker's answers go back. */
export function installRelay(win: PageWindow, toApp: (m: FromFrame) => void, spawn: (url: string) => PageWorker) {
  let started = false;
  win.addEventListener("message", (e) => {
    if (started || e.source !== win.parent || !isRun(e.data)) return;
    started = true;
    let worker: PageWorker;
    try {
      worker = spawn(new URL(workerUrl, win.location.href).href);
    } catch {
      toApp({ type: "crashed" });
      return;
    }
    const { code, files } = e.data;
    let sent = false;
    worker.onmessage = (ev) => {
      const d = ev.data as FromFrame | FromBoot | null;
      if (d?.type === "loaded" && !sent) {
        // The worker is listening: hand it the request (once), with where the bundled Python is.
        sent = true;
        const buffers = [...new Set(files.map((f) => f.data.buffer))] as ArrayBuffer[];
        worker.postMessage({ type: "run", code, files, base: new URL("pyodide/", win.location.href).href }, buffers);
      } else if (d?.type === "failed") {
        toApp({ type: "crashed" });
      } else if (d?.type === "started" || d?.type === "result") {
        toApp(d);
      }
    };
    worker.onerror = () => toApp({ type: "crashed" });
  });
  toApp({ type: "ready" });
}

// In the real page (inside the app's iframe), start at once.
if (typeof window !== "undefined" && window.parent !== window) {
  installRelay(window as unknown as PageWindow, (m) => window.parent.postMessage(m, "*"), startWorker);
}
