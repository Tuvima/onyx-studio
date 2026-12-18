/**
 * Closes every door to the network in a worker's global scope (P42). This is the second lock: the first is the
 * sandbox address's own policy (`src-tauri/src/sandbox_scheme.rs`), which lets nothing in the sandbox reach any
 * other address. The Python code can reach the scope through Pyodide's `js` module, so each way out is
 * replaced with something that only throws, and can't be put back.
 */

/** Everything in a worker that can talk to the outside, or start another worker that could. */
export const NETWORK_DOORS = ["fetch", "XMLHttpRequest", "WebSocket", "WebSocketStream", "WebTransport", "EventSource", "importScripts", "Worker", "SharedWorker", "BroadcastChannel", "RTCPeerConnection", "caches", "indexedDB"] as const;

export const BLOCKED_MESSAGE = "There is no internet in the Python sandbox.";

type Scope = Record<string, unknown>;

/** One shared function, so closing a door that is already closed changes nothing. */
function blocked(): never {
  throw new Error(BLOCKED_MESSAGE);
}

function define(scope: Scope, name: string, value: unknown) {
  Object.defineProperty(scope, name, { value, writable: false, configurable: false, enumerable: false });
}

/**
 * Replaces every network door with one that throws (a constructor throws too), on the scope and on every object
 * it inherits from (browsers keep some, `fetch` and `postMessage` among them, on the scope's prototype too,
 * where `Object.getPrototypeOf(self).fetch` would find the real one). Returns the names it closed.
 */
export function lockDown(scope: Scope, extra: readonly string[] = []): string[] {
  const closed: string[] = [];
  for (const name of [...NETWORK_DOORS, ...extra]) {
    if (!(name in scope)) continue;
    const value = name === "caches" || name === "indexedDB" ? undefined : blocked;
    for (let o: Scope | null = Object.getPrototypeOf(scope); o && o !== Object.prototype; o = Object.getPrototypeOf(o)) {
      const d = Object.getOwnPropertyDescriptor(o, name);
      if (d?.configurable) define(o, name, value);
    }
    define(scope, name, value);
    closed.push(name);
  }
  return closed;
}

/**
 * A `fetch` for the start-up phase only: it may read the app's own bundled Python files (GET, under `base`,
 * for example `onyx-sandbox://localhost/pyodide/`) and nothing else. Python and its packages load through it;
 * it is replaced by the blocked version before any of the person's code runs. The check is on the whole
 * address, because addresses of the app's own scheme have no usable "origin" to compare.
 */
export function bundledOnlyFetch(realFetch: (input: string, init?: RequestInit) => Promise<Response>, base: string) {
  return (input: unknown, init?: RequestInit): Promise<Response> => {
    const raw = typeof input === "string" ? input : input instanceof URL ? input.href : (input as { url?: string })?.url ?? "";
    let url: URL;
    try {
      url = new URL(raw, base);
    } catch {
      return Promise.reject(new Error(BLOCKED_MESSAGE));
    }
    const method = (init?.method ?? (typeof input === "object" && input && "method" in input ? String((input as { method: string }).method) : "GET")).toUpperCase();
    if (method !== "GET" || url.username || url.password || !url.href.startsWith(base)) {
      return Promise.reject(new Error(BLOCKED_MESSAGE));
    }
    return realFetch(url.href, init);
  };
}

/**
 * The most memory Python may use. WebAssembly memory only grows through `WebAssembly.Memory.prototype.grow`
 * (Pyodide asks for more there, and turns a refusal into Python's `MemoryError`), so that one method is
 * replaced, for good, with one that refuses to go past `maxBytes`.
 */
export function capMemory(wasm: { Memory: { prototype: { grow(pages: number): number; buffer: ArrayBuffer } } }, maxBytes: number) {
  const proto = wasm.Memory.prototype;
  const grow = proto.grow;
  const capped = function (this: { buffer: ArrayBuffer }, pages: number): number {
    if (this.buffer.byteLength + pages * 65536 > maxBytes) throw new RangeError("Python used all the memory it may use.");
    return grow.call(this, pages);
  };
  Object.defineProperty(proto, "grow", { value: capped, writable: false, configurable: false, enumerable: false });
}
