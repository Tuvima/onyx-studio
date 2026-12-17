// The Onyx API. This is the ONLY file group allowed to import @tauri-apps/*.
// Screens call these functions; each one maps to a Tauri command in snake_case.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  DoctorReport,
  DriveInfo,
  FfmpegStatus,
  HardwareReport,
  InstallStatus,
  Progress,
} from "./types";

export type * from "./types";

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

// ---- Progress events ----

/** Subscribes to install/download progress (`onyx://progress`). Returns an unsubscribe function. */
export async function onProgress(handler: (p: Progress) => void): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<Progress>("onyx://progress", (event) => handler(event.payload));
}

// ---- P1: hardware ----

const GIB = 1024 * 1024 * 1024;

/** The reference machine (Windows 11, RTX 5080 16 GB, 31 GB RAM), used in the browser preview. */
export const referenceHardwareReport: HardwareReport = {
  os: { family: "windows", name: "Windows", version: "11", arch: "x64" },
  cpu: { name: "AMD Ryzen 7 9800X3D", cores: 8, threads: 16, avx2: true },
  ram: { totalBytes: 31 * GIB, availableBytes: 13 * GIB },
  gpus: [
    {
      index: 0,
      name: "NVIDIA GeForce RTX 5080",
      vramMib: 16303,
      usedMib: 2227,
      driver: "621.47",
      computeCap: "12.0",
    },
  ],
  glibc: null,
  drives: [
    {
      mount: "E:\\",
      label: "Data",
      kind: "nvme",
      totalBytes: 2000 * GIB,
      freeBytes: 1600 * GIB,
      speed: "fastest",
    },
  ],
  role: "host",
  roleReason: "NVIDIA GeForce RTX 5080 with 16 GB of memory can run Basalt, so this PC can host your AI.",
  checks: [
    { id: "gpu", status: "ok", title: "Graphics card", detail: "NVIDIA GeForce RTX 5080 with 16 GB of memory", fix: null },
    { id: "driver", status: "ok", title: "Graphics driver", detail: "Version 621.47, new enough", fix: null },
    {
      id: "memory",
      status: "warn",
      title: "Memory",
      detail: "31 GB, with 13 GB free right now. We recommend 32 GB, so Onyx Studio will read part of the model from your SSD.",
      fix: null,
    },
    { id: "processor", status: "ok", title: "Processor", detail: "AMD Ryzen 7 9800X3D, 8 cores", fix: null },
    {
      id: "storage",
      status: "ok",
      title: "Storage",
      detail: "1600 GB free on E:\\, a fast SSD. Room for about 45 models.",
      fix: null,
    },
    { id: "os", status: "ok", title: "Operating system", detail: "Windows 11", fix: null },
  ],
};

/** Checks this computer and decides host or client. Maps to `get_hardware_report`. */
export async function getHardwareReport(minDriver?: number): Promise<HardwareReport> {
  if (!isTauri()) {
    return referenceHardwareReport;
  }
  return invoke<HardwareReport>("get_hardware_report", { minDriver: minDriver ?? null });
}

/** Lists drives, fastest first. Maps to `list_drives`. */
export async function listDrives(): Promise<DriveInfo[]> {
  if (!isTauri()) {
    return referenceHardwareReport.drives;
  }
  return invoke<DriveInfo[]>("list_drives");
}

// ---- P2/P3: install ----

export const referenceDoctorReport: DoctorReport = {
  ok: true,
  driverVersion: "621.47",
  cudaVersion: "13.5",
  gpus: [{ index: 0, name: "RTX 5080", arch: "12.0", vramMib: 16303 }],
  cublasVersion: "13.11.0",
  pythonVersion: "3.12.14",
  ramTotalMib: 31 * 1024,
  ramAvailableMib: 13 * 1024,
  diskFreeBytes: 1600 * GIB,
  checks: [
    { id: "driver", status: "ok", title: "Graphics driver", detail: "the NVIDIA driver 621.47 (CUDA 13.5)", fix: null, fixUrl: null },
    { id: "gpu", status: "ok", title: "Graphics card", detail: "GPU 0 RTX 5080 (12.0)", fix: null, fixUrl: null },
    { id: "cublas", status: "ok", title: "Graphics math library (cuBLAS)", detail: "cuBLAS 13.11.0", fix: null, fixUrl: null },
    { id: "python", status: "ok", title: "Python and its packages", detail: "Python 3.12.14", fix: null, fixUrl: null },
  ],
};

const browserInstallStatus: InstallStatus = {
  installed: true,
  version: "0.8.0",
  path: "C:\\Users\\you\\AppData\\Local\\Tuvima\\Onyx Studio\\data\\basalt\\0.8.0",
  doctorOk: true,
};

/** Installs Basalt (progress arrives through `onProgress`). Maps to `install_basalt`. */
export async function installBasalt(): Promise<DoctorReport> {
  if (!isTauri()) {
    return referenceDoctorReport;
  }
  return invoke<DoctorReport>("install_basalt");
}

/** Whether Basalt is installed. Maps to `get_install_status`. */
export async function getInstallStatus(): Promise<InstallStatus> {
  if (!isTauri()) {
    return browserInstallStatus;
  }
  return invoke<InstallStatus>("get_install_status");
}

/** Runs Basalt's health check. Maps to `run_doctor`. */
export async function runDoctor(): Promise<DoctorReport> {
  if (!isTauri()) {
    return referenceDoctorReport;
  }
  return invoke<DoctorReport>("run_doctor");
}

// ---- P13: FFmpeg ----

const browserFfmpeg: FfmpegStatus = { available: true, version: "8", source: "onyx", fix: null };

/** Downloads FFmpeg for video (Windows). Maps to `install_ffmpeg`. */
export async function installFfmpeg(): Promise<FfmpegStatus> {
  if (!isTauri()) {
    return browserFfmpeg;
  }
  return invoke<FfmpegStatus>("install_ffmpeg");
}

/** Whether video support is available. Maps to `get_ffmpeg_status`. */
export async function getFfmpegStatus(): Promise<FfmpegStatus> {
  if (!isTauri()) {
    return browserFfmpeg;
  }
  return invoke<FfmpegStatus>("get_ffmpeg_status");
}
