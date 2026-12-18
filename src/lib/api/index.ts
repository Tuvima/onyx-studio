// The Onyx API. This is the ONLY file group allowed to import @tauri-apps/*.
// Screens call these functions; each one maps to a Tauri command in snake_case.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  CatalogModel,
  DoctorReport,
  DownloadItem,
  DriveInfo,
  FfmpegStatus,
  Fit,
  Goal,
  HardwareReport,
  InstallStatus,
  LinkInspection,
  LocalModel,
  Metrics,
  Pack,
  PowerSettings,
  Progress,
  Recommendation,
  ServerStatus,
  Settings,
  Sources,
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

// ---- P5: model catalog (browser mocks use the reference values) ----

const QWEN4_BYTES = 34_384_266_513;
const GEMMA12_BYTES = 14_400_000_000;

function pack(file: string, totalSize: number, quant: string): Pack {
  return { file, totalSize, quant, parts: [{ name: file, size: totalSize, sha256: "0".repeat(64) }] };
}

export const referenceCatalog: CatalogModel[] = [
  {
    id: "Qwen4-35B-A3B",
    name: "Qwen4 (35B)",
    maker: "Alibaba Qwen",
    description: "Our pick for a 16 GB card: smart, fast, reads pictures and videos, and remembers very long chats.",
    source: "onyx-pick",
    repo: "jesdga/Qwen4-35B-A3B-Basalt",
    abilities: ["text", "pictures", "video", "long-documents"],
    maxContext: 1_048_576,
    kind: "moe",
    packs: [pack("Qwen4-35B-A3B-NVFP4.basalt", QWEN4_BYTES, "NVFP4")],
    recommendedForVramGib: 16,
    guideUrl: "https://github.com/jesdga95/basalt/blob/main/docs/models/qwen4-35b-a3b.md",
  },
  {
    id: "Gemma-4-12B",
    name: "Gemma 4 (12B)",
    maker: "Google",
    description: "A quick, friendly all-rounder that fits comfortably on a 12 GB card. Great for everyday chat and writing.",
    source: "onyx-pick",
    repo: "jesdga/Gemma-4-Basalt",
    abilities: ["text", "long-documents"],
    maxContext: 262_144,
    kind: "dense",
    packs: [pack("Gemma-4-12B-FP8.basalt", GEMMA12_BYTES, "FP8")],
    recommendedForVramGib: 12,
    guideUrl: null,
  },
  {
    id: "Qwen3.8-27B",
    name: "Qwen3.8 (27B)",
    maker: "Alibaba Qwen",
    description: "A thoughtful, high-quality model for 24 GB cards. Reads pictures and videos too.",
    source: "onyx-pick",
    repo: "jesdga/Qwen3.8-27B-Basalt",
    abilities: ["text", "pictures", "video", "long-documents"],
    maxContext: 262_144,
    kind: "dense",
    packs: [pack("Qwen3.8-27B-FP8.basalt", 28_000_000_000, "FP8")],
    recommendedForVramGib: 24,
    guideUrl: null,
  },
  {
    id: "ERNIE-5.5-Flash",
    name: "ERNIE 5.5 Flash",
    maker: "Baidu",
    description: "",
    source: "basalt-official",
    repo: "florian862-art/ERNIE-5.5-Flash-Preview-Basalt",
    abilities: ["text", "long-documents"],
    maxContext: 1_048_576,
    kind: "moe",
    packs: [pack("ERNIE-5.5-Flash-FP8.basalt", 900_000_000_000, "FP8")],
    recommendedForVramGib: null,
    guideUrl: null,
  },
];

/** Reads the model library. Maps to `get_catalog`. */
export async function getCatalog(): Promise<CatalogModel[]> {
  if (!isTauri()) {
    return referenceCatalog;
  }
  return invoke<CatalogModel[]>("get_catalog");
}

/** Looks at a pasted Hugging Face link. Maps to `inspect_link`. */
export async function inspectLink(url: string): Promise<LinkInspection> {
  if (!isTauri()) {
    if (!/^https:\/\/huggingface\.co\/[^/]+\/[^/]+/.test(url.trim())) {
      return { repo: "", packs: [], ggufOnly: false, message: "Paste a Hugging Face model link." };
    }
    if (/gguf/i.test(url)) {
      return {
        repo: "someone/model-GGUF",
        packs: [],
        ggufOnly: true,
        message: "This model is made for other apps like LM Studio. Basalt can't run it yet.",
      };
    }
    return {
      repo: "jesdga/Qwen4-35B-A3B-Basalt",
      packs: referenceCatalog[0].packs,
      ggufOnly: false,
      message: "Found 1 model file you can download.",
    };
  }
  return invoke<LinkInspection>("inspect_link", { url });
}

/** Adds the model behind a link to "Added by me". Maps to `add_model_link`. */
export async function addModelLink(url: string): Promise<LinkInspection> {
  if (!isTauri()) {
    return inspectLink(url);
  }
  return invoke<LinkInspection>("add_model_link", { url });
}

let browserHfToken = false;

/** Checks a Hugging Face token and keeps it in the secure store. Maps to `set_hf_token`. */
export async function setHfToken(token: string): Promise<void> {
  if (!isTauri()) {
    browserHfToken = token.trim().length > 0;
    return;
  }
  return invoke<void>("set_hf_token", { token });
}

/** Removes the saved Hugging Face token. Maps to `clear_hf_token`. */
export async function clearHfToken(): Promise<void> {
  if (!isTauri()) {
    browserHfToken = false;
    return;
  }
  return invoke<void>("clear_hf_token");
}

/** Whether the browser preview "has" a token (only meaningful outside the desktop app). */
export function browserHasHfToken(): boolean {
  return browserHfToken;
}

let browserSources: Sources = { onyxPicks: true, basaltOfficial: true, community: true, addedByMe: true };

/** Which model sources are on. Maps to `get_sources`. */
export async function getSources(): Promise<Sources> {
  if (!isTauri()) {
    return browserSources;
  }
  return invoke<Sources>("get_sources");
}

/** Turns model sources on or off. Maps to `set_sources`. */
export async function setSources(sources: Sources): Promise<void> {
  if (!isTauri()) {
    browserSources = sources;
    return;
  }
  return invoke<void>("set_sources", { sources });
}

// ---- P6: downloads ----

const browserDownloads: DownloadItem[] = [];

/** Queues a model download. Maps to `start_download`. */
export async function startDownload(modelId: string, packFile: string): Promise<DownloadItem> {
  if (!isTauri()) {
    const model = referenceCatalog.find((m) => m.id === modelId);
    const p = model?.packs.find((x) => x.file === packFile);
    if (!model || !p) {
      throw new Error("That model isn't in the list any more.");
    }
    const item: DownloadItem = {
      id: `${model.repo}/${p.file}`,
      modelId,
      repo: model.repo,
      file: p.file,
      parts: p.parts,
      totalSize: p.totalSize,
      doneBytes: Math.round(p.totalSize * 0.42),
      state: "downloading",
      speedBps: 85_000_000,
      etaSecs: 230,
      error: null,
      destDir: `E:\\Onyx Models\\${model.repo.split("/")[1]}`,
    };
    browserDownloads.push(item);
    return item;
  }
  return invoke<DownloadItem>("start_download", { modelId, packFile });
}

/** Pauses a download. Maps to `pause_download`. */
export async function pauseDownload(id: string): Promise<void> {
  if (!isTauri()) {
    const d = browserDownloads.find((x) => x.id === id);
    if (d) {
      d.state = "paused";
      d.speedBps = 0;
    }
    return;
  }
  return invoke<void>("pause_download", { id });
}

/** Cancels a download and deletes its partial file. Maps to `cancel_download`. */
export async function cancelDownload(id: string): Promise<void> {
  if (!isTauri()) {
    const i = browserDownloads.findIndex((x) => x.id === id);
    if (i >= 0) {
      browserDownloads.splice(i, 1);
    }
    return;
  }
  return invoke<void>("cancel_download", { id });
}

/** All downloads. Maps to `list_downloads`. */
export async function listDownloads(): Promise<DownloadItem[]> {
  if (!isTauri()) {
    return [...browserDownloads];
  }
  return invoke<DownloadItem[]>("list_downloads");
}

/** Subscribes to download progress (`onyx://download`). Returns an unsubscribe function. */
export async function onDownload(handler: (d: DownloadItem) => void): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<DownloadItem>("onyx://download", (event) => handler(event.payload));
}

const browserLocalModels: LocalModel[] = [
  {
    id: "Qwen4-35B-A3B-Basalt/Qwen4-35B-A3B-NVFP4.basalt",
    file: "Qwen4-35B-A3B-NVFP4.basalt",
    path: "E:\\Onyx Models\\Qwen4-35B-A3B-Basalt\\Qwen4-35B-A3B-NVFP4.basalt",
    size: QWEN4_BYTES,
    catalogId: "Qwen4-35B-A3B",
  },
];

/** Models on this computer. Maps to `list_local_models`. */
export async function listLocalModels(): Promise<LocalModel[]> {
  if (!isTauri()) {
    return [...browserLocalModels];
  }
  return invoke<LocalModel[]>("list_local_models");
}

/** Deletes a downloaded model. Maps to `delete_model`. */
export async function deleteModel(id: string): Promise<void> {
  if (!isTauri()) {
    const i = browserLocalModels.findIndex((m) => m.id === id);
    if (i >= 0) {
      browserLocalModels.splice(i, 1);
    }
    return;
  }
  return invoke<void>("delete_model", { id });
}

/** Moves the models folder (progress arrives as job `move-models` on `onProgress`). Maps to `move_models_folder`. */
export async function moveModelsFolder(newFolder: string): Promise<void> {
  if (!isTauri()) {
    return;
  }
  return invoke<void>("move_models_folder", { newFolder });
}

// ---- P7: fit and recommendations ----

const referenceLargestContext = {
  fp16: { starts: 378_880, fits: 0 },
  int8: { starts: 691_200, fits: 0 },
  nvfp4: { starts: 1_048_576, fits: 0 },
  k8v4: { starts: 843_776, fits: 0 },
  k8v5: { starts: 764_928, fits: 0 },
};

export const referenceFits: Record<string, Fit> = {
  "Qwen4-35B-A3B": {
    badge: "ram-help",
    estimate: false,
    why: "This model runs well, using some of your computer's RAM as well as your graphics card.",
    largestContext: referenceLargestContext,
  },
  "Gemma-4-12B": {
    badge: "fits-gpu",
    estimate: true,
    why: "Should fit entirely in your graphics card's memory (estimated from the file size).",
    largestContext: {},
  },
  "Qwen3.8-27B": {
    badge: "ram-help",
    estimate: true,
    why: "Should run, using some of your computer's RAM as well (estimated from the file size).",
    largestContext: {},
  },
  "ERNIE-5.5-Flash": {
    badge: "wont-run",
    estimate: true,
    why: "This is probably too big for your PC (estimated from the file size).",
    largestContext: {},
  },
};

/** How well a model runs on this PC. Maps to `get_fit`. */
export async function getFit(modelId: string): Promise<Fit> {
  if (!isTauri()) {
    return referenceFits[modelId] ?? referenceFits["Qwen3.8-27B"];
  }
  return invoke<Fit>("get_fit", { modelId });
}

/** Models that suit this PC and the user's goals. Maps to `recommend`. */
export async function recommend(goals: Goal[]): Promise<Recommendation[]> {
  if (!isTauri()) {
    const need = (m: CatalogModel) =>
      goals.every((g) => {
        if (g === "pictures") return m.abilities.includes("pictures");
        if (g === "video") return m.abilities.includes("video");
        if (g === "long-documents") return m.abilities.includes("long-documents");
        return true;
      });
    return referenceCatalog
      .filter((m) => need(m) && referenceFits[m.id]?.badge !== "wont-run")
      .map((m) => ({
        modelId: m.id,
        pack: m.packs[0],
        fit: referenceFits[m.id],
        reason:
          referenceFits[m.id].badge === "fits-gpu"
            ? "Does everything you ticked and fits entirely in your RTX 5080's memory."
            : "Does everything you ticked and runs well on your RTX 5080 with help from your RAM.",
      }));
  }
  return invoke<Recommendation[]>("recommend", { goals });
}

// ---- P8: server, settings, power ----

let browserServer: ServerStatus = {
  state: "stopped",
  percent: null,
  model: null,
  port: null,
  lastLines: [],
  message: null,
};

/** Starts the AI with a downloaded model (the last one used when empty). Maps to `start_server`. */
export async function startServer(modelId?: string): Promise<ServerStatus> {
  if (!isTauri()) {
    browserServer = {
      state: "running",
      percent: null,
      model: "qwen4",
      port: 8080,
      lastLines: ["[server] ready", "[server] loaded qwen4"],
      message: null,
    };
    return browserServer;
  }
  return invoke<ServerStatus>("start_server", { modelId: modelId ?? null });
}

/** Stops the AI. Maps to `stop_server`. */
export async function stopServer(): Promise<void> {
  if (!isTauri()) {
    browserServer = { ...browserServer, state: "stopped", model: null, port: null };
    return;
  }
  return invoke<void>("stop_server");
}

/** Where the AI is: stopped, starting, running, asleep, crashed or external. Maps to `get_server_status`. */
export async function getServerStatus(): Promise<ServerStatus> {
  if (!isTauri()) {
    return browserServer;
  }
  return invoke<ServerStatus>("get_server_status");
}

/** The last lines of Basalt's log. Maps to `get_server_log`. */
export async function getServerLog(lines?: number): Promise<string[]> {
  if (!isTauri()) {
    return browserServer.lastLines;
  }
  return invoke<string[]>("get_server_log", { lines: lines ?? null });
}

/** Subscribes to server status changes (`onyx://server`). Returns an unsubscribe function. */
export async function onServerStatus(handler: (s: ServerStatus) => void): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<ServerStatus>("onyx://server", (event) => handler(event.payload));
}

export const defaultSettings: Settings = {
  simple: { conversationLength: "long", thinking: "deep", saveMemory: false },
  advanced: {},
  presets: [],
};

let browserSettings: Settings = defaultSettings;

/** The saved settings. Maps to `get_settings`. */
export async function getSettings(): Promise<Settings> {
  if (!isTauri()) {
    return browserSettings;
  }
  return invoke<Settings>("get_settings");
}

/** Saves the settings. Maps to `save_settings`. */
export async function saveSettings(settings: Settings): Promise<void> {
  if (!isTauri()) {
    browserSettings = settings;
    return;
  }
  return invoke<void>("save_settings", { settings });
}

/** The guard rail: would these settings run on this PC? Maps to `preview_settings`. */
export async function previewSettings(settings: Settings, modelId?: string): Promise<Fit> {
  if (!isTauri()) {
    const tight = settings.simple.conversationLength === "longest" && !settings.simple.saveMemory;
    return {
      badge: tight ? "wont-run" : "ram-help",
      estimate: false,
      why: tight
        ? "This model is too big for your PC with these settings."
        : "This model runs well, using some of your computer's RAM as well as your graphics card.",
      largestContext: referenceLargestContext,
    };
  }
  return invoke<Fit>("preview_settings", { settings, modelId: modelId ?? null });
}

/** The Basalt config Onyx Studio writes (for "Show details"). Maps to `get_basalt_config`. */
export async function getBasaltConfig(modelId?: string): Promise<Record<string, unknown>> {
  if (!isTauri()) {
    return {
      version: 2,
      models: [
        {
          model: "E:\\Onyx Models\\Qwen4-35B-A3B-Basalt\\Qwen4-35B-A3B-NVFP4.basalt",
          alias: "qwen4",
          gpu: "0",
          kv: "int8",
          "max-context": 131072,
          vision: "dynamic",
          "ple-io": "direct",
          "mmap-experts": true,
          "checkpoint-pool-mib": 1024,
          "idle-unload": 900,
        },
      ],
      server: { host: "127.0.0.1", port: 8080 },
    };
  }
  return invoke<Record<string, unknown>>("get_basalt_config", { modelId: modelId ?? null });
}

export const defaultPowerSettings: PowerSettings = {
  startWithOs: true,
  openWindowAtStart: false,
  idleMode: "idle",
  idleMinutes: 15,
  freeGpuForGames: true,
  deviceHours: {
    enabled: false,
    start: "07:00",
    end: "23:30",
    days: ["mon", "tue", "wed", "thu", "fri", "sat", "sun"],
  },
  keepAwakeWhileSharing: true,
};

let browserPower: PowerSettings = defaultPowerSettings;

/** The saved power settings. Maps to `get_power_settings`. */
export async function getPowerSettings(): Promise<PowerSettings> {
  if (!isTauri()) {
    return browserPower;
  }
  return invoke<PowerSettings>("get_power_settings");
}

/** Saves power settings (and turns start-with-the-computer on or off). Maps to `save_power_settings`. */
export async function savePowerSettings(settings: PowerSettings): Promise<void> {
  if (!isTauri()) {
    browserPower = settings;
    return;
  }
  return invoke<void>("save_power_settings", { settings });
}

// ---- P9: metrics ----

export const referenceMetrics: Metrics = {
  tokSLast: 202.7,
  ttftS: 0.13,
  draftsAcceptRate: 216 / 349,
  vramUsedMib: 15125,
  vramTotalMib: 16303,
  expertsOnGpu: 5343,
  expertsTotal: 10240,
  expertsSpilled: 4897,
  contextUsed: 0,
  contextCapacity: 131072,
  state: "idle",
};

/** Live numbers from the running AI. Maps to `get_metrics`. */
export async function getMetrics(): Promise<Metrics> {
  if (!isTauri()) {
    return referenceMetrics;
  }
  return invoke<Metrics>("get_metrics");
}
