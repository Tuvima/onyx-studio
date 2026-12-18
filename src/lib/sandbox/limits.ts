/** The fixed numbers of the Python sandbox (P42). Kept in one place; the PC checks the same limits again (`sandbox.rs`). */

/** How long the code may run once it starts. Then the worker is stopped and a fresh one is used next time. */
export const RUN_TIMEOUT_MS = 30_000;
/** How long starting Python (loading it, and numpy and friends the code uses) may take. */
export const BOOT_TIMEOUT_MS = 90_000;
/** The most output text handed back to the AI. */
export const MAX_OUTPUT_BYTES = 16 * 1024;
/** The most the picked folder may copy into the sandbox. */
export const MAX_INPUT_BYTES = 50 * 1024 * 1024;
/** Files the code writes for the person to download. */
export const MAX_OUTPUT_FILES = 10;
export const MAX_OUTPUT_FILE_BYTES = 20 * 1024 * 1024;
export const MAX_IMAGES = 4;
/** The biggest picture handed back (the PC checks the same, `MAX_IMAGE_BYTES` in `sandbox.rs`). */
export const MAX_IMAGE_BYTES = 5 * 1024 * 1024;
/** The most memory Python may use; past it the code gets Python's `MemoryError`. */
export const MAX_MEMORY_BYTES = 1024 * 1024 * 1024;
/**
 * The packages that ship with the app (and nothing else: there is no network install). Keep equal to
 * `PACKAGES` in `crates/core/src/sandbox.rs` and to `PACKAGES` in `scripts/fetch-pyodide.mjs`.
 * Spec question: adding more is one line here, one in each of those, and a licence check.
 */
export const PYTHON_PACKAGES = ["numpy", "pandas", "matplotlib"] as const;
/** The sandbox's own address (served by the app, `src-tauri/src/sandbox_scheme.rs`) and its page there. */
export const SANDBOX_SCHEME = "onyx-sandbox";
export const SANDBOX_PAGE = "sandbox.html";
/** Where the bundled Python lives on that address (a folder of the app's own files, never the internet). */
export const PYODIDE_PATH = "pyodide/";
/** Where the picked folder appears (read-only) and where the code's own files go (offered as downloads). */
export const DATA_DIR = "/data";
export const OUT_DIR = "/out";

/** Cuts text to `max` bytes without splitting a character. `cut` is the original size when something was removed. */
export function truncateOutput(text: string, max = MAX_OUTPUT_BYTES): { text: string; cut: number | null } {
  const bytes = new TextEncoder().encode(text);
  if (bytes.length <= max) return { text, cut: null };
  let end = max;
  // Step back over UTF-8 continuation bytes so a character is never split.
  while (end > 0 && (bytes[end] & 0xc0) === 0x80) end -= 1;
  const kept = new TextDecoder().decode(bytes.slice(0, end));
  return { text: `${kept}\n[Output shortened: this is the first ${Math.floor(max / 1024)} KB of ${bytes.length} bytes.]`, cut: bytes.length };
}
