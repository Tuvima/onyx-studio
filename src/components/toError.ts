/** A program and the memory it uses (GB, one decimal), as the API sends it with a `low-memory` error. */
export interface ShownProgram {
  name: string;
  gb: number;
}

/** A caught error turned into plain text plus an optional fix hint (the API's `message` and `fix`). */
export interface ShownError {
  message: string;
  fix: string | null;
  details: string | null;
  /** The API's error code (for example `low-memory`), when it gave one. */
  code?: string | null;
  /** The engine's own words, when Your AI refused or stopped an answer (shown only behind "Show details"). */
  engineText?: string | null;
  /** `low-memory`: the programs using the most memory right now. */
  programs?: ShownProgram[] | null;
}

function programsOf(v: unknown): ShownProgram[] | null {
  if (!Array.isArray(v)) return null;
  const list = v.filter((p): p is ShownProgram => !!p && typeof p === "object" && typeof (p as ShownProgram).name === "string" && typeof (p as ShownProgram).gb === "number");
  return list.length ? list : null;
}

export function toShownError(e: unknown): ShownError {
  if (e && typeof e === "object") {
    const o = e as { message?: unknown; fix?: unknown; code?: unknown; details?: unknown; programs?: unknown };
    if (typeof o.message === "string") {
      return {
        message: o.message,
        fix: typeof o.fix === "string" ? o.fix : null,
        details: typeof o.code === "string" ? `Error code: ${o.code}` : null,
        code: typeof o.code === "string" ? o.code : null,
        engineText: typeof o.details === "string" && o.details ? o.details : null,
        programs: programsOf(o.programs),
      };
    }
  }
  if (typeof e === "string") return { message: e, fix: null, details: null };
  return { message: "Something went wrong.", fix: null, details: null };
}
