/// <reference lib="webworker" />
// The sandbox worker's entry (P42). Bundled by Vite as a module worker; the logic is in runner.ts.
import { createRunner, type Loader, type WorkerScope } from "./runner";

const load: Loader = async (options) => {
  // Pyodide's own files ship inside the app under /pyodide/ (see scripts/fetch-pyodide.mjs).
  const mod = (await import(/* @vite-ignore */ `${options.indexURL}pyodide.mjs`)) as { loadPyodide: (o: object) => Promise<never> };
  return mod.loadPyodide({ indexURL: options.indexURL, lockFileURL: options.lockFileURL, packageCacheDir: undefined }) as never;
};

const run = createRunner(self as unknown as WorkerScope, load);
self.addEventListener("message", (e: MessageEvent) => void run(e.data));
