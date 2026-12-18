/**
 * Closes every door to the network in a worker's global scope (P42). The Python code can reach the scope
 * through Pyodide's `js` module, so each way out is replaced with something that only throws.
 */

/** Everything in a worker that can talk to the outside, or start another worker that could. */
export const NETWORK_DOORS = ["fetch", "XMLHttpRequest", "WebSocket", "WebTransport", "EventSource", "importScripts", "Worker", "SharedWorker", "BroadcastChannel", "RTCPeerConnection", "caches", "indexedDB"] as const;

export const BLOCKED_MESSAGE = "There is no internet in the Python sandbox.";

type Scope = Record<string, unknown>;

/** One shared function, so closing a door that is already closed changes nothing. */
function blocked(): never {
  throw new Error(BLOCKED_MESSAGE);
}

function define(scope: Scope, name: string, value: unknown) {
  Object.defineProperty(scope, name, { value, writable: false, configurable: false, enumerable: false });
}

/** Replaces every network door with one that throws (a constructor throws too). Returns the names it closed. */
export function lockDown(scope: Scope): string[] {
  const closed: string[] = [];
  for (const name of NETWORK_DOORS) {
    if (!(name in scope)) continue;
    define(scope, name, name === "caches" || name === "indexedDB" ? undefined : blocked);
    closed.push(name);
  }
  return closed;
}

/**
 * A `fetch` for the start-up phase only: it may read the app's own bundled Python files (GET, same place the
 * app came from, under `base`) and nothing else. Python and its packages load through it; it is replaced by
 * the blocked version before any of the person's code runs.
 */
export function bundledOnlyFetch(realFetch: (input: string, init?: RequestInit) => Promise<Response>, origin: string, base: string) {
  return (input: unknown, init?: RequestInit): Promise<Response> => {
    const raw = typeof input === "string" ? input : input instanceof URL ? input.href : (input as { url?: string })?.url ?? "";
    let url: URL;
    try {
      url = new URL(raw, origin);
    } catch {
      return Promise.reject(new Error(BLOCKED_MESSAGE));
    }
    const method = (init?.method ?? (typeof input === "object" && input && "method" in input ? String((input as { method: string }).method) : "GET")).toUpperCase();
    if (method !== "GET" || url.origin !== origin || !url.pathname.startsWith(base)) {
      return Promise.reject(new Error(BLOCKED_MESSAGE));
    }
    return realFetch(url.href, init);
  };
}
