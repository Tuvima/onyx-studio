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

// ---- P1: hardware ----

export type OsFamily = "windows" | "linux" | "macos";
export type Role = "host" | "limited-host" | "client";
export type CheckStatus = "ok" | "warn" | "fail";
export type DriveKind = "nvme" | "ssd" | "hdd" | "network" | "removable" | "unknown";
export type DriveSpeed = "fastest" | "fast" | "slow" | "unknown";

export interface OsInfo {
  family: OsFamily;
  name: string;
  version: string;
  arch: string;
}

export interface CpuInfo {
  name: string;
  cores: number;
  threads: number;
  avx2: boolean;
}

export interface RamInfo {
  totalBytes: number;
  availableBytes: number;
}

export interface GpuInfo {
  index: number;
  name: string;
  vramMib: number;
  usedMib: number;
  driver: string;
  computeCap: string;
}

export interface DriveInfo {
  mount: string;
  label: string;
  kind: DriveKind;
  totalBytes: number;
  freeBytes: number;
  speed: DriveSpeed;
}

export interface Check {
  id: string;
  status: CheckStatus;
  title: string;
  detail: string;
  fix: string | null;
}

export interface HardwareReport {
  os: OsInfo;
  cpu: CpuInfo;
  ram: RamInfo;
  gpus: GpuInfo[];
  glibc: string | null;
  drives: DriveInfo[];
  role: Role;
  roleReason: string;
  checks: Check[];
}

// ---- P2/P3: install ----

/** Progress event payload (`onyx://progress`). */
export interface Progress {
  job: string;
  stage: string;
  done: number;
  total: number;
  message: string;
}

export interface InstallStatus {
  installed: boolean;
  version: string | null;
  path: string | null;
  doctorOk: boolean;
}

export interface DoctorGpu {
  index: number;
  name: string;
  arch: string | null;
  vramMib: number | null;
}

export interface DoctorCheck {
  id: string;
  status: CheckStatus;
  title: string;
  detail: string;
  fix: string | null;
  fixUrl: string | null;
}

export interface DoctorReport {
  ok: boolean;
  driverVersion: string | null;
  cudaVersion: string | null;
  gpus: DoctorGpu[];
  cublasVersion: string | null;
  pythonVersion: string | null;
  ramTotalMib: number | null;
  ramAvailableMib: number | null;
  diskFreeBytes: number | null;
  checks: DoctorCheck[];
}

// ---- P13: FFmpeg ----

export interface FfmpegStatus {
  available: boolean;
  version: string | null;
  source: "onyx" | "system" | "none";
  fix: string | null;
}
