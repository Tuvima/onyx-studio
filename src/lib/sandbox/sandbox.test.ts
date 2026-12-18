import { afterEach, describe, expect, it, vi } from "vitest";
import rustSource from "../../../crates/core/src/sandbox.rs?raw";
import fetchScript from "../../../scripts/fetch-pyodide.mjs?raw";
import { BLOCKED_MESSAGE, NETWORK_DOORS, bundledOnlyFetch, capMemory, lockDown } from "./lockdown";
import { MAX_IMAGES, MAX_MEMORY_BYTES, MAX_OUTPUT_BYTES, MAX_OUTPUT_FILES, PYTHON_PACKAGES, RUN_TIMEOUT_MS, truncateOutput } from "./limits";
import { collectOutput, createRunner, mountInput, type PyodideLike, type WorkerScope } from "./runner";
import { runInSandbox, spawnFrame, type WorkerLike } from "./host";
import { installRelay, loaderSource, type PageWindow, type PageWorker } from "./frame";
import type { FromFrame, FromWorker, ToRunner, ToWorker } from "./protocol";

/** Where the bundled Python is on the sandbox's own address (Mac and Linux spelling). */
const BASE = "onyx-sandbox://localhost/pyodide/";
const runMsg = (code: string): ToRunner => ({ type: "run", code, files: [], base: BASE });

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

  it("closes the copies a worker's scope inherits too (Object.getPrototypeOf(self).fetch)", () => {
    const proto: Record<string, unknown> = {};
    for (const n of ["fetch", "postMessage", "importScripts"]) Object.defineProperty(proto, n, { value: () => "open", configurable: true, writable: true });
    const scope = Object.create(proto) as Record<string, unknown>;
    lockDown(scope, ["postMessage"]);
    for (const n of ["fetch", "postMessage", "importScripts"]) {
      expect(() => (scope[n] as () => void)(), n).toThrow();
      expect(() => (proto[n] as () => void)(), `prototype ${n}`).toThrow();
      expect(() => Object.defineProperty(proto, n, { value: () => "open" }), n).toThrow();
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

  it("start-up fetch reaches only the app's own bundled Python files, on every platform's address", async () => {
    for (const base of [BASE, "http://onyx-sandbox.localhost/pyodide/"]) {
      const real = vi.fn(async () => new Response("x"));
      const f = bundledOnlyFetch(real, base);
      await f("/pyodide/numpy.whl");
      await f("pyodide.asm.wasm");
      await f(`${base}python_stdlib.zip`);
      expect(real).toHaveBeenCalledTimes(3);
      expect(real.mock.calls.map((c) => (c as unknown[])[0])).toEqual([`${base}numpy.whl`, `${base}pyodide.asm.wasm`, `${base}python_stdlib.zip`]);
      const other = base.replace("onyx-sandbox", "evil");
      for (const bad of ["https://example.com/pyodide/x", `${base}../sandbox.html`, `${base}%2e%2e/sandbox.html`, "/other.js", "//evil.test/pyodide/x", other, "onyx-sandbox://evil/pyodide/x", "http://user:pw@onyx-sandbox.localhost/pyodide/x", "data:text/plain,x", "blob:null/1"]) {
        await expect(f(bad), bad).rejects.toThrow(BLOCKED_MESSAGE);
      }
      await expect(f("numpy.whl", { method: "POST" })).rejects.toThrow(BLOCKED_MESSAGE);
      expect(real).toHaveBeenCalledTimes(3);
    }
  });

  it("caps Python's memory for good: growing past the limit is refused and the cap can't be removed", () => {
    const grown: number[] = [];
    class Memory {
      buffer = new ArrayBuffer(65536);
      grow(pages: number) {
        grown.push(pages);
        return 1;
      }
    }
    const wasm = { Memory } as unknown as Parameters<typeof capMemory>[0];
    capMemory(wasm, 4 * 65536);
    const m = new Memory();
    expect(m.grow(3)).toBe(1);
    expect(() => m.grow(4)).toThrow(RangeError);
    expect(grown).toEqual([3]);
    expect(() => Object.defineProperty(Memory.prototype, "grow", { value: () => 1 })).toThrow();
    expect(() => {
      "use strict";
      (Memory.prototype as { grow: unknown }).grow = () => 1;
    }).toThrow();
    expect(MAX_MEMORY_BYTES).toBe(1024 * 1024 * 1024);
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
    await run(runMsg("print('hello')"));
    expect(f.events).toEqual(["prelude", "packages", "code"]);
    expect(posted.map((m) => m.type)).toEqual(["started", "result"]);
    const result = (posted[1] as Extract<FromWorker, { type: "result" }>).result;
    expect(result.stdout).toBe("hello\n");
    expect(result.error).toBeNull();
    // Only one run per worker.
    await run(runMsg("again"));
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
    await run(runMsg("1"));
    expect(real).toHaveBeenCalledTimes(1);
  });

  it("shows a Python error as text for the AI and keeps going", async () => {
    const f = fakePyodide(() => {
      throw new Error("Traceback (most recent call last):\nZeroDivisionError: division by zero");
    });
    const { scope, posted } = fakeScope();
    await createRunner(scope, async () => f.py)(runMsg("1/0"));
    const r = (posted[1] as Extract<FromWorker, { type: "result" }>).result;
    expect(r.stderr).toContain("ZeroDivisionError");
    expect(r.error).toBeNull();
  });

  it("cuts a flood of output at 16 KB", async () => {
    const f = fakePyodide(() => {
      for (let i = 0; i < 5000; i++) f.out("x".repeat(100));
    });
    const { scope, posted } = fakeScope();
    await createRunner(scope, async () => f.py)(runMsg("spam"));
    const r = (posted[1] as Extract<FromWorker, { type: "result" }>).result;
    expect(r.stdout).toContain("[Output shortened");
    expect(new TextEncoder().encode(r.stdout.split("\n[Output shortened")[0]).length).toBeLessThanOrEqual(MAX_OUTPUT_BYTES);
  });

  it("says plainly when Python can't start", async () => {
    const { scope, posted } = fakeScope();
    await createRunner(scope, async () => {
      throw new Error("404");
    })(runMsg("1"));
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

describe("the worker's limits", () => {
  it("caps memory before Python starts and leaves out pictures too big to hand back", async () => {
    const order: string[] = [];
    class Memory {
      buffer = new ArrayBuffer(0);
      grow() {
        return 0;
      }
    }
    const f = fakePyodide(() => {});
    f.py.runPython = (code: string) => (code.includes("_onyx_figures") ? () => ({ toJs: () => ["UE5H", "A".repeat(8 * 1024 * 1024)] }) : undefined);
    const { scope, posted } = fakeScope();
    (scope as Record<string, unknown>).WebAssembly = { Memory };
    const original = Memory.prototype.grow;
    await createRunner(scope, async () => {
      order.push(Memory.prototype.grow === original ? "uncapped" : "capped");
      return f.py;
    })(runMsg("1"));
    expect(order).toEqual(["capped"]);
    expect((posted[1] as Extract<FromWorker, { type: "result" }>).result.images).toEqual(["UE5H"]);
  });
});

describe("the sandbox frame (the app's side)", () => {
  const src = "onyx-sandbox://localhost/sandbox.html";
  const ok = { stdout: "1\n", stderr: "", error: null, images: [], files: [] };

  function setup() {
    const w = spawnFrame(document, src);
    const frame = document.querySelector("iframe")!;
    const sent: unknown[] = [];
    vi.spyOn(frame.contentWindow!, "postMessage").mockImplementation((m: unknown) => void sent.push(m));
    const got: unknown[] = [];
    const errors: unknown[] = [];
    w.onmessage = (e) => got.push(e.data);
    w.onerror = (e) => errors.push(e);
    const fromFrame = (data: FromFrame | unknown, source: unknown = frame.contentWindow) => window.dispatchEvent(new MessageEvent("message", { data, source: source as Window }));
    return { w, frame, sent, got, errors, fromFrame };
  }

  afterEach(() => document.querySelectorAll("iframe").forEach((f) => f.remove()));

  it("is a hidden iframe with scripts only (anonymous origin) on the sandbox's own address", () => {
    const { frame, w } = setup();
    expect(frame.getAttribute("sandbox")).toBe("allow-scripts");
    expect(frame.getAttribute("src")).toBe(src);
    expect(frame.style.display).toBe("none");
    w.terminate();
  });

  it("sends the code only once the frame says it is ready, and listens to that frame only", () => {
    const { w, sent, got, fromFrame } = setup();
    w.postMessage({ type: "run", code: "print(1)", files: [] });
    expect(sent).toHaveLength(0);
    // Another frame or window can't speak for it.
    const stranger = document.createElement("iframe");
    document.body.appendChild(stranger);
    fromFrame({ type: "ready" }, stranger.contentWindow);
    fromFrame({ type: "result", result: ok }, window);
    expect(sent).toHaveLength(0);
    expect(got).toHaveLength(0);
    fromFrame({ type: "ready" });
    fromFrame({ type: "ready" });
    expect(sent).toEqual([{ type: "run", code: "print(1)", files: [] }]);
    fromFrame({ type: "started" });
    fromFrame({ type: "result", result: { stdout: 5 } });
    fromFrame({ type: "result", result: ok });
    expect(got).toEqual([{ type: "started" }, { type: "result", result: ok }]);
    w.terminate();
  });

  it("a worker that couldn't start is an error, and stopping removes the frame and stops listening", () => {
    const { w, frame, errors, got, fromFrame } = setup();
    fromFrame({ type: "crashed" });
    expect(errors).toHaveLength(1);
    const win = frame.contentWindow;
    w.terminate();
    expect(document.contains(frame)).toBe(false);
    window.dispatchEvent(new MessageEvent("message", { data: { type: "started" }, source: win as Window }));
    expect(got).toHaveLength(0);
  });
});

describe("the sandbox page (inside the frame)", () => {
  function page() {
    const parent = {};
    let listener: ((e: { source: unknown; data: unknown }) => void) | null = null;
    const win: PageWindow = { parent, location: { href: "onyx-sandbox://localhost/sandbox.html" }, addEventListener: (_t, l) => (listener = l) };
    const toApp: FromFrame[] = [];
    const workers: (PageWorker & { got: { m: ToRunner; t: Transferable[] }[] })[] = [];
    const spawned: string[] = [];
    const spawn = (url: string) => {
      spawned.push(url);
      const w = { onmessage: null, onerror: null, got: [] as { m: ToRunner; t: Transferable[] }[], postMessage: (m: ToRunner, t: Transferable[]) => void w.got.push({ m, t }) };
      workers.push(w);
      return w;
    };
    installRelay(win, (m) => toApp.push(m), spawn);
    const send = (data: unknown, source: unknown = parent) => listener!({ source, data });
    return { toApp, workers, spawned, send };
  }

  it("says it is ready, takes one request from the app only, and tells the worker where Python is", () => {
    const { toApp, workers, spawned, send } = page();
    expect(toApp).toEqual([{ type: "ready" }]);
    send({ type: "run", code: "x", files: [] }, {});
    send({ type: "eval", code: "x" });
    expect(workers).toHaveLength(0);
    const data = new Uint8Array([1, 2]);
    send({ type: "run", code: "print(1)", files: [{ path: "a.csv", data }] });
    send({ type: "run", code: "again", files: [] });
    expect(workers).toHaveLength(1);
    expect(spawned[0]).toMatch(/^onyx-sandbox:\/\/localhost\//);
    // Nothing is sent until the worker says it is listening, and only once.
    expect(workers[0].got).toHaveLength(0);
    workers[0].onmessage!({ data: { type: "loaded" } });
    workers[0].onmessage!({ data: { type: "loaded" } });
    expect(workers[0].got).toHaveLength(1);
    expect(workers[0].got[0].m).toEqual({ type: "run", code: "print(1)", files: [{ path: "a.csv", data }], base: "onyx-sandbox://localhost/pyodide/" });
    expect(workers[0].got[0].t).toEqual([data.buffer]);
  });

  it("passes back only the worker's two kinds of answer, and a failed start as an error", () => {
    const { toApp, workers, send } = page();
    send({ type: "run", code: "1", files: [] });
    workers[0].onmessage!({ data: { type: "loaded" } });
    workers[0].onmessage!({ data: { type: "started" } });
    workers[0].onmessage!({ data: { type: "navigate", to: "https://example.com" } });
    workers[0].onmessage!({ data: { type: "result", result: { stdout: "", stderr: "", error: null, images: [], files: [] } } });
    workers[0].onerror!(new Error("x"));
    workers[0].onmessage!({ data: { type: "failed" } });
    expect(toApp.map((m) => m.type)).toEqual(["ready", "started", "result", "crashed", "crashed"]);
  });

  it("starts the real worker through a loader that only imports it from the sandbox's address", () => {
    const src = loaderSource("onyx-sandbox://localhost/sandbox/worker-1.js");
    expect(src).toContain(`import("onyx-sandbox://localhost/sandbox/worker-1.js")`);
    expect(src).toContain("self.importScripts = function () { throw new TypeError(");
    // A quote in the address can't break out of the string.
    expect(loaderSource('x");fetch("y')).toContain(`import("x\\");fetch(\\"y")`);
  });
});

describe("the screen's own limits", () => {
  it("a second 'started' can't push the 30 seconds back, and outputs are capped again here", async () => {
    vi.useFakeTimers();
    try {
      let w!: WorkerLike;
      const spawn = (): WorkerLike => {
        w = { onmessage: null, onerror: null, terminate: vi.fn(), postMessage: () => w.onmessage?.({ data: { type: "started" } }) };
        return w;
      };
      const p = runInSandbox("while True: pass", [], { spawn });
      await vi.advanceTimersByTimeAsync(RUN_TIMEOUT_MS - 10);
      w.onmessage?.({ data: { type: "started" } });
      await vi.advanceTimersByTimeAsync(20);
      expect((await p).error).toMatch(/more than 30 seconds/);
      expect(w.terminate).toHaveBeenCalled();
    } finally {
      vi.useRealTimers();
    }
    const many = Array.from({ length: 30 }, (_, i) => ({ name: `f${i}.txt`, data: new Uint8Array(1) }));
    const spawn2 = (): WorkerLike => {
      const w2: WorkerLike = {
        onmessage: null,
        onerror: null,
        terminate: () => {},
        postMessage: () => w2.onmessage?.({ data: { type: "result", result: { stdout: "", stderr: "", error: "e".repeat(5000), images: Array(9).fill("UE5H"), files: many } } }),
      };
      return w2;
    };
    const r = await runInSandbox("x", [], { spawn: spawn2 });
    expect(r.files).toHaveLength(MAX_OUTPUT_FILES);
    expect(r.images).toHaveLength(MAX_IMAGES);
    expect(r.error!.length).toBe(2000);
  });
});
