/** A caught error turned into plain text plus an optional fix hint (the API's `message` and `fix`). */
export interface ShownError {
  message: string;
  fix: string | null;
  details: string | null;
}

export function toShownError(e: unknown): ShownError {
  if (e && typeof e === "object") {
    const o = e as { message?: unknown; fix?: unknown; code?: unknown };
    if (typeof o.message === "string") {
      return {
        message: o.message,
        fix: typeof o.fix === "string" ? o.fix : null,
        details: typeof o.code === "string" ? `Error code: ${o.code}` : null,
      };
    }
  }
  if (typeof e === "string") return { message: e, fix: null, details: null };
  return { message: "Something went wrong.", fix: null, details: null };
}
