// TypeScript mirror of the core's serde types (camelCase). Keep in step with crates/core.

/** Name, version and platform of this build. */
export interface AppInfo {
  name: string;
  version: string;
  platform: string;
  arch: string;
}

/** Errors from the core, in plain English, with one optional fix. */
export interface ApiError {
  code: string;
  message: string;
  fix: string | null;
}
