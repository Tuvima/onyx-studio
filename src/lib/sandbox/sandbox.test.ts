import { afterEach, describe, expect, it, vi } from "vitest";
import rustSource from "../../../crates/core/src/sandbox.rs?raw";
import fetchScript from "../../../scripts/fetch-pyodide.mjs?raw";
import { BLOCKED_MESSAGE, NETWORK_DOORS, bundledOnlyFetch, lockDown } from "./lockdown";
import { MAX_OUTPUT_BYTES, PYTHON_PACKAGES, RUN_TIMEOUT_MS, truncateOutput } from "./limits";
import { collectOutput, createRunner, mountInput, type PyodideLike, type WorkerScope } from "./runner";
import { runInSandbox, type WorkerLike } from "./host";
import type { FromWorker, ToWorker } from "./protocol";

const bytes = (s: string) => new TextEncoder().encode(s);

describe("limits", () => {
  it("cuts output at 16 KB with a note, never in the middle of a character", () => {
    const r = truncateOutput("é".repeat(20_000));
    expect(r.cut).toBe(40_000);
    expect(r.text).toContain("[Output shortened: this is the first 16 KB of 40000 bytes.]");
    const body = r.text.split("\n[Output shortened")[0];
    expect(new TextEncoder().encode(body).length).toBeLessThanOrEqual(MAX_OUTPUT_BYTES);
    expect(body).not.toContain("\uFFFD");
    expect(truncateOutput("short")).toEqual({ text: "short", cut: null });
  });

  it("lists the same bundled packages in the app, the PC side and the fetch script", () => {
    const list = PYTHON_PACKAGES.join(", ");
    const rust = rustSource;
    expect(rust).toContain(`pub const PACKAGES: &[&str] = &[${PYTHON_PACKAGES.map((p) => `"${p}"`).join(", ")}];`);
    const script = fetchScript;
    expect(script).toContain(`export const PACKAGES = [${PYTHON_PACKAGES.map((p) => `"${p}"`).join(", ")}];`);
    expect(list).toBe("numpy, pandas, matplotlib");
  });
});

describe("network doors", () => {
  const fakeScope = () => {
    const s: Record<string, unknown> = {};
    for (const n of NETWORK_DOORS) s[n] = () => "open";
    return s;
  };

  it("closes fetch, XMLHttpRequest, WebSocket, importScripts and every other way out", () => {
    const scope = fakeScope();
    const closed = lockDown(scope);
    expect(closed).toEqual([...NETWORK_DOORS]);
    for (const n of ["fetch", "XMLHttpRequest", "WebSocket", "EventSource", "importScripts", "Worker", "SharedWorker"]) {
      expect(() => (scope[n] as () => void)(), n).toThrow(BLOCKED_MESSAGE);
    }
  });

  it("can't be opened again by the code", () => {
    const scope = fakeScope();
    lockDown(scope);
    expect(() => {
      "use strict";
      scope.fetch = () => "open";
    }).toThrow();
    expect(() => Object.defineProperty(scope, "fetch", { value: () => "open" })).toThrow();
    expect(() => (scope.fetch as () => void)()).toThrow(BLOCKED_MESSAGE);
  });

  it("start-up fetch reaches only the app's own bundled Python files", async () => {
    const real = vi.fn(async () => new Response("x"));
    const f = bundledOnlyFetch(real, "http://app.local", "/pyodide/");
    await f("/pyodide/numpy.whl");
    await f("http://app.local/pyodide/pyodide.asm.wasm");
    expect(real).toHaveBeenCalledTimes(2);
    for (const bad of ["https://example.com/pyodide/x", "http://app.local/other.js", "//evil.test/pyodide/x", "http://app.local/pyodide/../secret"]) {
      await expect(f(bad), bad).rejects.toThrow(BLOCKED_MESSAGE);
    }
    await expect(f("/pyodide/x", { method: "POST" })).rejects.toThrow(BLOCKED_MESSAGE);
    expect(real).toHaveBeenCalledTimes(2);
  });
});

/** A tiny in-memory Pyodide: a file system that records chmod, and a run hook. */
function fakePyodide(onRun: (code: string) => void | Promise<void>) {
  const files = new Map<string, { data: Uint8Array; mode: number }>();
  const dirs = new Map<string, number>();
  const events: string[] = [];
  const py: PyodideLike = {
    runPython: (code) => {
      if (code.includes("_onyx_figures")) return () => ({ toJs: () => ["UE5H"] });
      events.push("prelude");
      return undefined;
    },
    runPythonAsync: async (code) => {
      events.push("code");
      await onRun(code);
    },
    loadPackagesFromImports: async () => {
      events.push("packages");
    },
    setStdout: ({ batched }) => {
      (py as unknown as { out: (l: string) => void }).out = batched;
    },
    setStderr: ({ batched }) => {
      (py as unknown as { err: (l: string) => void }).err = batched;
    },
    globals: { get: () => () => ({}) },
    FS: {
      mkdirTree: (p) => void dirs.set(p, dirs.get(p) ?? 0o777),
      writeFile: (p, d) => void files.set(p, { data: d, mode: 0o666 }),
      chmod: (p, m) => {
        if (files.has(p)) files.get(p)!.mode = m;
        else dirs.set(p, m);
      },
      chdir: () => {},
      readdir: (p) => [...files.keys()].filter((f) => f.startsWith(`${p}/`)).map((f) => f.slice(p.length + 1)).filter((n) => !n.includes("/")),
      readFile: (p) => files.get(p)!.data,
      stat: (p) => ({ mode: files.has(p) ? 0o100666 : 0o040777, size: files.get(p)?.data.length ?? 0 }),
      isDir: (m) => (m & 0o170000) === 0o040000,
    },
  };
  return { py, files, dirs, events, out: (l: string) => (py as unknown as { out: (l: string) => void }).out(l), err: (l: string) => (py as unknown as { err: (l: string) => void }).err(l) };
}

function fakeScope() {
  const posted: FromWorker[] = [];
  const scope = {
    location: { origin: "http://app.local" },
    fetch: vi.fn(async () => new Response("")),
    postMessage: (m: FromWorker) => void posted.push(m),
  } as unknown as WorkerScope;
  for (const n of NETWORK_DOORS) if (!(n in scope)) (scope as Record<string, unknown>)[n] = () => "open";
  return { scope, posted };
}

describe("the worker", () => {
  it("closes the network before the person's code runs, and the code can't get out or fake an answer", async () => {
    const f = fakePyodide(async () => {
      for (const n of ["fetch", "XMLHttpRequest", "WebSocket", "importScripts"]) expect(() => (scope[n] as () => void)(), n).toThrow(BLOCKED_MESSAGE);
      expect(() => scope.postMessage({ type: "result" }, [])).toThrow();
      f.out("hello");
    });
    const { scope, posted } = fakeScope();
    const run = createRunner(scope, async () => f.py);
    await run({ type: "run", code: "print('hello')", files: [] });
    expect(f.events).toEqual(["prelude", "packages", "code"]);
    expect(posted.map((m) => m.type)).toEqual(["started", "result"]);
    const result = (posted[1] as Extract<FromWorker, { type: "result" }>).result;
    expect(result.stdout).toBe("hello\n");
    expect(result.error).toBeNull();
    // Only one run per worker.
    await run({ type: "run", code: "again", files: [] });
    expect(posted).toHaveLength(2);
  });

  it("reads Python's own files only through the bundled-only fetch while starting", async () => {
    const { scope } = fakeScope();
    const real = scope.fetch as unknown as ReturnType<typeof vi.fn>;
    const f = fakePyodide(() => {});
    const run = createRunner(scope, async () => {
      await expect(scope.fetch("https://example.com/x")).rejects.toThrow(BLOCKED_MESSAGE);
      await scope.fetch("/pyodide/numpy.whl");
      return f.py;
    });
    await run({ type: "run", code: "1", files: [] });
    expect(real).toHaveBeenCalledTimes(1);
  });

  it("shows a Python error as text for the AI and keeps going", async () => {
    const f = fakePyodide(() => {
      throw new Error("Traceback (most recent call last):\nZeroDivisionError: division by zero");
    });
    const { scope, posted } = fakeScope();
    await createRunner(scope, async () => f.py)({ type: "run", code: "1/0", files: [] });
    const r = (posted[1] as Extract<FromWorker, { type: "result" }>).result;
    expect(r.stderr).toContain("ZeroDivisionError");
    expect(r.error).toBeNull();
  });

  it("cuts a flood of output at 16 KB", async () => {
    const f = fakePyodide(() => {
      for (let i = 0; i < 5000; i++) f.out("x".repeat(100));
    });
    const { scope, posted } = fakeScope();
    await createRunner(scope, async () => f.py)({ type: "run", code: "spam", files: [] });
    const r = (posted[1] as Extract<FromWorker, { type: "result" }>).result;
    expect(r.stdout).toContain("[Output shortened");
    expect(new TextEncoder().encode(r.stdout.split("\n[Output shortened")[0]).length).toBeLessThanOrEqual(MAX_OUTPUT_BYTES);
  });

  it("says plainly when Python can't start", async () => {
    const { scope, posted } = fakeScope();
    await createRunner(scope, async () => {
      throw new Error("404");
    })({ type: "run", code: "1", files: [] });
    const r = (posted[0] as Extract<FromWorker, { type: "result" }>).result;
    expect(r.error).toMatch(/couldn't start/);
  });

  it("copies the picked folder in read-only and offers what the code wrote as downloads", () => {
    const f = fakePyodide(() => {});
    mountInput(f.py, [
      { path: "a.csv", data: bytes("x,y") },
      { path: "sub/b.txt", data: bytes("b") },
      { path: "../escape.txt", data: bytes("no") },
    ]);
    expect(f.files.get("/data/a.csv")!.mode).toBe(0o444);
    expect(f.files.get("/data/sub/b.txt")!.mode).toBe(0o444);
    expect(f.files.has("/escape.txt")).toBe(false);
    expect(f.files.get("/data/escape.txt")!.mode).toBe(0o444);
    expect(f.dirs.get("/data")).toBe(0o555);
    expect(f.dirs.get("/data/sub")).toBe(0o555);
    f.files.set("/out/result.csv", { data: bytes("1,2"), mode: 0o666 });
    f.dirs.set("/out", 0o777);
    expect(collectOutput(f.py).map((o) => o.name)).toEqual(["result.csv"]);
  });
});

describe("the screen's side", () => {
  afterEach(() => vi.useRealTimers());

  function fakeWorker(script: (w: WorkerLike, m: ToWorker) => void) {
    const made: (WorkerLike & { terminated: boolean })[] = [];
    const spawn = () => {
      const w: WorkerLike & { terminated: boolean } = {
        terminated: false,
        onmessage: null,
        onerror: null,
        postMessage(m) {
          script(w, m);
        },
        terminate() {
          w.terminated = true;
        },
      };
      made.push(w);
      return w;
    };
    return { spawn, made };
  }
  const reply = (w: WorkerLike, m: FromWorker) => w.onmessage?.({ data: m });
  const ok = { stdout: "42\n", stderr: "", error: null, images: [], files: [] };

  it("gives every run a fresh worker and throws it away after", async () => {
    const { spawn, made } = fakeWorker((w) => {
      reply(w, { type: "started" });
      reply(w, { type: "result", result: ok });
    });
    const a = await runInSandbox("print(42)", [], { spawn });
    await runInSandbox("print(42)", [], { spawn });
    expect(a.stdout).toBe("42\n");
    expect(made).toHaveLength(2);
    expect(made.every((w) => w.terminated)).toBe(true);
  });

  it("stops runaway code after 30 seconds by terminating the worker", async () => {
    vi.useFakeTimers();
    const { spawn, made } = fakeWorker((w) => reply(w, { type: "started" })); // never answers: an endless loop
    const p = runInSandbox("while True: pass", [], { spawn });
    await vi.advanceTimersByTimeAsync(RUN_TIMEOUT_MS - 1);
    expect(made[0].terminated).toBe(false);
    await vi.advanceTimersByTimeAsync(2);
    const r = await p;
    expect(made[0].terminated).toBe(true);
    expect(r.error).toMatch(/more than 30 seconds and was stopped/);
    expect(RUN_TIMEOUT_MS).toBe(30_000);
  });

  it("the 30 seconds start when the code starts, not while Python loads", async () => {
    vi.useFakeTimers();
    const { spawn } = fakeWorker(() => {});
    const p = runInSandbox("1", [], { spawn, bootMs: 90_000 });
    await vi.advanceTimersByTimeAsync(60_000);
    let settled = false;
    void p.then(() => (settled = true));
    await vi.advanceTimersByTimeAsync(1);
    expect(settled).toBe(false);
    await vi.advanceTimersByTimeAsync(30_000);
    expect((await p).error).toMatch(/too long to start/);
  });

  it("refuses a folder over 50 MB without starting anything", async () => {
    const { spawn, made } = fakeWorker(() => {});
    const r = await runInSandbox("1", [{ path: "big.bin", data: new Uint8Array(50 * 1024 * 1024 + 1) }], { spawn });
    expect(r.error).toMatch(/50 MB/);
    expect(made).toHaveLength(0);
  });

  it("cuts output again on the screen even if the worker sent too much", async () => {
    const { spawn } = fakeWorker((w) => {
      reply(w, { type: "started" });
      reply(w, { type: "result", result: { ...ok, stdout: "y".repeat(100_000) } });
    });
    const r = await runInSandbox("x", [], { spawn });
    expect(r.stdout).toContain("[Output shortened: this is the first 16 KB of 100000 bytes.]");
  });
});
