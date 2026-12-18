/// <reference lib="webworker" />
// The sandbox worker's entry (P42). It runs inside the sandbox page (its own address, `frame.ts`), started
// from there; the logic is in runner.ts.
import { createRunner, type Loader, type WorkerScope } from "./runner";

const load: Loader = async (options) => {
  // Pyodide's own files ship inside the app, on the sandbox's address under /pyodide/ (scripts/fetch-pyodide.mjs).
  const mod = (await import(/* @vite-ignore */ `${options.indexURL}pyodide.mjs`)) as { loadPyodide: (o: object) => Promise<never> };
  return mod.loadPyodide({ indexURL: options.indexURL, lockFileURL: options.lockFileURL, packageCacheDir: undefined }) as never;
};

const run = createRunner(self as unknown as WorkerScope, load);
self.addEventListener("message", (e: MessageEvent) => void run(e.data));
// Started by a one-line loader (see frame.ts), this file arrives a moment after the worker itself: say when it
// is listening, so the page sends the request only then.
self.postMessage({ type: "loaded" });
