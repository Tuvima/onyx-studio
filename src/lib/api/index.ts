// The Onyx API. This is the ONLY file group allowed to import @tauri-apps/*.
// Screens call these functions; each one maps to a Tauri command in snake_case.
import { invoke } from "@tauri-apps/api/core";
import type { AppInfo } from "./types";

export type { AppInfo, ApiError } from "./types";

/** True when running inside the Tauri desktop shell (false in a plain browser, e.g. `pnpm dev`). */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

const browserAppInfo: AppInfo = {
  name: "Onyx Studio",
  version: "0.1.0",
  platform: "browser",
  arch: "preview",
};

/** Returns name, version and platform. Maps to the `get_app_info` command. */
export async function getAppInfo(): Promise<AppInfo> {
  if (!isTauri()) {
    return browserAppInfo;
  }
  return invoke<AppInfo>("get_app_info");
}
