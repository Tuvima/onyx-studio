// @vitest-environment node
// Optional smoke test with the REAL Pyodide (needs `pnpm fetch-pyodide` first; skipped otherwise).
import { describe, expect, it } from "vitest";
import { existsSync } from "node:fs";
import { resolve } from "node:path";
import { pathToFileURL } from "node:url";
import { NETWORK_DOORS } from "./lockdown";
import { createRunner, type Loader, type WorkerScope } from "./runner";
import type { FromWorker, InputFile } from "./protocol";

const dir = resolve(process.cwd(), "public", "pyodide");
const have = existsSync(resolve(dir, "pyodide-lock.json"));

async function runReal(code: string, files: InputFile[] = []) {
  const posted: FromWorker[] = [];
  // In a real worker the scope IS the global object, which is what Python's `js` module sees. Do the same here.
  const scope = globalThis as unknown as WorkerScope;
  Object.defineProperty(scope, "location", { value: { origin: "http://app.local" }, configurable: true });
  Object.defineProperty(scope, "postMessage", { value: (m: FromWorker) => void posted.push(m), configurable: true, writable: true });
  Object.defineProperty(scope, "fetch", { value: async () => new Response(""), configurable: true, writable: true });
  for (const n of NETWORK_DOORS) if (!(n in scope)) Object.defineProperty(scope, n, { value: () => "open", configurable: true, writable: true });
  const loader: Loader = async () => {
    const mod = await import(/* @vite-ignore */ pathToFileURL(resolve(dir, "pyodide.mjs")).href);
    return mod.loadPyodide({ indexURL: `${dir}/`, lockFileURL: resolve(dir, "pyodide-lock.json") });
  };
  await createRunner(scope, loader)({ type: "run", code, files, base: `${pathToFileURL(dir).href}/` });
  return (posted.find((m) => m.type === "result") as Extract<FromWorker, { type: "result" }>).result;
}

describe.skipIf(!have)("real Pyodide", () => {
  it("runs numpy, pandas and matplotlib, reads the folder read-only, offers outputs, can't use the network and has a memory cap", async () => {
    const r = await runReal(
      `
import numpy as np, pandas as pd
print(np.arange(5).sum())
print(pd.read_csv("/data/a.csv")["x"].sum())
try:
    open("/data/a.csv", "w").write("no")
except Exception as e:
    print("write refused:", type(e).__name__)
open("result.txt", "w").write("hi")
import js
for name in ("fetch", "XMLHttpRequest", "WebSocket"):
    try:
        getattr(js, name)("http://example.com")
        print(name, "OPEN")
    except Exception as e:
        print(name, "blocked")
import matplotlib.pyplot as plt
plt.plot([1, 2, 3])
try:
    import micropip
    print("micropip OPEN")
except Exception:
    print("micropip blocked")
import js
from pyodide.code import run_js
from pyodide.ffi import to_js
def attempt(label, f):
    try:
        f()
        print(label, "OPEN")
    except Exception as e:
        print(label, "blocked")
attempt("run_js fetch", lambda: run_js("fetch('http://example.com')"))
attempt("Function fetch", lambda: js.Function.new("return fetch('http://example.com')")())
attempt("globalThis fetch", lambda: run_js("globalThis.fetch")("http://example.com"))
attempt("XMLHttpRequest", lambda: js.XMLHttpRequest.new())
attempt("WebSocket", lambda: js.WebSocket.new("ws://example.com"))
attempt("put fetch back", lambda: run_js("Object.defineProperty(globalThis, 'fetch', {value: () => 1}); globalThis.fetch()") == 1 or (_ for _ in ()).throw(Exception()))
attempt("lift cap", lambda: run_js("Object.defineProperty(WebAssembly.Memory.prototype, 'grow', {value: function(){return 0}})"))
try:
    big = bytearray(1536 * 1024 * 1024)
    print("memory OPEN", len(big))
except MemoryError:
    print("memory capped")
print("still running")
`,
      [{ path: "a.csv", data: new TextEncoder().encode("x\n1\n2\n3\n") }],
    );
    expect(r.stderr).toBe("");
    expect(r.stdout).toContain("10\n6\n");
    expect(r.stdout).toContain("write refused: PermissionError");
    expect(r.stdout).not.toContain("OPEN");
    expect(r.stdout).toContain("fetch blocked");
    expect(r.stdout).toContain("micropip blocked");
    expect(r.files.map((f) => f.name)).toEqual(["result.txt"]);
    expect(r.images).toHaveLength(1);
    // JavaScript reached from Python (pyodide.code, js.Function) can't open the network or lift the memory cap.
    expect(r.stdout).toContain("run_js fetch blocked");
    expect(r.stdout).toContain("lift cap blocked");
    expect(r.stdout).toContain("memory capped");
    expect(r.stdout).toContain("still running");
    expect(atob(r.images[0]).startsWith("\x89PNG")).toBe(true);
  }, 120_000);
});
