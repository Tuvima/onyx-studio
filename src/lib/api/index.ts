// The Onyx API. This is the ONLY file group allowed to import @tauri-apps/*.
// Screens call these functions; each one maps to a Tauri command in snake_case.
import { convertFileSrc, invoke as tauriInvoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import type {
  AppInfo,
  CatalogModel,
  Chat,
  ChatEvent,
  ChatOptions,
  ChatSummary,
  CloudModel,
  DeviceInfo,
  OsSwitch,
  FoundHost,
  IncomingPart,
  Message,
  ModelRef,
  PairedHost,
  PairingInfo,
  Project,
  ProviderConnection,
  ProviderKind,
  Role,
  SharingStatus,
  TransportMode,
  DoctorReport,
  DownloadItem,
  DriveInfo,
  FfmpegStatus,
  Fit,
  Goal,
  HfDetails,
  PackFit,
  BenchOutcome,
  BenchEntry,
  BenchShare,
  HardwareReport,
  InstallStatus,
  AdoptOutcome,
  BasaltCandidate,
  FoundModel,
  ScanResult,
  CleanupItem,
  HfSearchResult,
  ModelUpdates,
  RouterSettings,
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
  UpdateCheck,
  UpdateSettings,
  UpdateResult,
  UpdateState,
  SpeedResult,
} from "./types";

import type { MemoryAdvice, MoreSpeedInfo, GpuModePreview, ConcurrencyPreview, TuneResult, TuneState, UndoReport, KeptTune, AnswerFormat, CompareOutcome, McpImportCandidate, McpServer, McpSummary, NewMcpServer, ConnectInfo, ConnectWriteResult, ExportFormat, ExportedFile, Instruction, SearchHit, ToolDecision, ToolEvent, ToolSettings, ImageModel, AttachmentData, SpeechStatus, SandboxRequest, SandboxFile, SandboxResult, SandboxFolderInfo } from "./types";

export type * from "./types";

// ---- Transport: this PC, or the paired host ----

/** Commands that always run on this device, even when it uses another PC. */
const LOCAL_ONLY = new Set([
  "get_app_info",
  "check_for_update",
  "download_update",
  "restart_to_update",
  "open_release_page",
  "get_update_settings",
  "save_update_settings",
  "get_hardware_report",
  "list_drives",
  "get_role",
  "set_role",
  "get_sharing",
  "set_sharing",
  "set_devices_cloud",
  "start_pairing",
  "pair_with_host",
  "pair_with_qr",
  "get_paired_host",
  "forget_host",
  "list_devices",
  "remove_device",
  "set_device_manage",
  "get_host_elsewhere",
  "get_server_autostart",
  "set_server_autostart",
  "get_onyx_command",
  "set_onyx_command",
  "find_hosts",
  "remote_call",
  "remote_events",
  "get_locations",
  "get_install_dir",
  "set_locations",
  "get_basalt_update_state",
  "check_basalt_update",
  "set_basalt_auto_check",
  "update_basalt",
  "rollback_basalt",
  "get_setup_state",
  "save_setup_state",
  "pick_folder",
  "save_export_file",
  "open_folder",
  "open_logs_folder",
  "cancel_move_models",
  "scan_existing",
  "cancel_scan",
  "inspect_engine_folder",
  "adopt_basalt",
  "repair_adopted_basalt",
  "scan_models_folder",
  "adopt_models",
  "check_official_model",
  // P37/P39: finding, updating and tidying models and choosing which ones stay ready happen on this PC.
  "search_hf_models",
  "get_community_warning",
  "accept_community_warning",
  "get_model_updates",
  "check_model_updates",
  "update_model",
  "list_cleanup",
  "remove_cleanup",
  "save_router",
  // P28: links open on this device; the speed share runs on the PC that owns the graphics card.
  "open_external_url",
  "start_bench",
  "cancel_bench",
  "prepare_bench_share",
  // P33/P35: folders and app settings belong to the PC this app runs on.
  "save_tool_settings",
  // P34/P36: connections and the answer format belong to the PC; a phone reads what it needs through the chat.
  "list_mcp_servers",
  "add_mcp_server",
  "remove_mcp_server",
  "set_mcp_enabled",
  "set_mcp_tool_policy",
  "check_mcp_server",
  "preview_mcp_import",
  "save_answer_format",
  "get_connect_info",
  "write_connect_config",
  // The "Don't ask again" link sites belong to this device (the host has no such remote command).
  "get_trusted_link_sites",
  "add_trusted_link_site",
  "reset_trusted_link_sites",
  // P43/P44: the microphone, the speech model and saving a picture belong to this device.
  "get_speech_status",
  "download_speech_model",
  "remove_speech_model",
  "transcribe_audio",
  "arm_microphone",
  "save_binary_file",
]);

/**
 * "Manage this PC": the owner-only actions a device marked "Can manage this PC" may run on the host from its own
 * screens. They are in `LOCAL_ONLY` for a host (they act on this PC), but on a client paired to a host they go
 * through `remote_call`. Keep in step with `ADMIN_COMMANDS` in `crates/core/src/manage.rs`; `save_settings` and
 * `delete_model` already go to the host. The host refuses everyone else with `manage-refused`.
 */
export const MANAGE_REMOTELY = new Set([
  "check_basalt_update",
  "update_basalt",
  "rollback_basalt",
  "list_devices",
  "remove_device",
  "start_bench",
  "cancel_bench",
]);

/** What a device sees when the owner hasn't turned on "Can manage this PC" for it. */
export const MANAGE_REFUSED_MESSAGE = "Ask the owner to turn on 'Can manage this PC' for this device on the PC.";

/** The host's `manage-refused` answer, in this device's own plain words (any other error is passed on unchanged). */
export function plainManageRefusal(e: unknown): unknown {
  if (typeof e === "object" && e !== null && (e as { code?: unknown }).code === "manage-refused") {
    return { code: "manage-refused", message: MANAGE_REFUSED_MESSAGE };
  }
  return e;
}

/** True when `command` runs on this device (not through the paired host) in the current transport mode. */
export function runsOnThisDevice(command: string): boolean {
  if (transportMode !== "remote") return true;
  return LOCAL_ONLY.has(command) && !MANAGE_REMOTELY.has(command);
}

/** Commands only the PC that runs the AI can do (keys stay there). */
const HOST_ONLY = new Set(["connect_provider", "disconnect_provider"]);

let transportMode: TransportMode = "local";

/** Whether calls run on this device (`local`) or go to the paired host (`remote`). */
export function getTransportMode(): TransportMode {
  return transportMode;
}

/** Switches the transport. `initTransport` does this from the saved role; tests may call it directly. */
export function setTransportMode(mode: TransportMode): void {
  transportMode = mode;
}

/**
 * The one door to the Rust commands. On a client that is paired with a host, everything except the
 * device-only commands is forwarded through `remote_call`, so screens do not change.
 */
async function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  if (!runsOnThisDevice(command)) {
    if (HOST_ONLY.has(command)) {
      throw {
        code: "host-only",
        message: "Cloud keys are added on the PC that runs your AI, not on this device.",
        fix: "Open Onyx Studio on that PC and add the key in Settings.",
      };
    }
    try {
      return await tauriInvoke<T>("remote_call", { command, args: args ?? null });
    } catch (e) {
      throw plainManageRefusal(e);
    }
  }
  return tauriInvoke<T>(command, args);
}

/** True when running inside the Tauri desktop shell (false in a plain browser, e.g. `pnpm dev`). */
export function isTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

let mobileOverride: "android" | "ios" | null | undefined;

/** Which phone system this is running on, or null on a computer. */
export function mobilePlatform(): "android" | "ios" | null {
  if (mobileOverride !== undefined) return mobileOverride;
  if (typeof navigator === "undefined") return null;
  const ua = navigator.userAgent;
  if (/Android/i.test(ua)) return "android";
  // iPadOS pretends to be a Mac; a Mac has no touch screen.
  if (/iPhone|iPad|iPod/i.test(ua) || (/Macintosh/i.test(ua) && navigator.maxTouchPoints > 1)) return "ios";
  return null;
}

/** True in the Android and iOS apps: a client that never runs the AI itself (screens hide host-only features). */
export function isMobile(): boolean {
  return mobilePlatform() !== null;
}

/** Tests and the browser preview can pretend to be a phone (or a computer, with null). Pass `undefined` to undo. */
export function setMobilePlatformForTests(platform: "android" | "ios" | null | undefined): void {
  mobileOverride = platform;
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

function phoneHardwareReport(platform: "android" | "ios"): HardwareReport {
  return {
    os: { family: platform, name: platform === "ios" ? "iPhone" : "Android", version: "", arch: "" },
    cpu: { name: "", cores: 0, threads: 0, avx2: false },
    ram: { totalBytes: 0, availableBytes: 0 },
    gpus: [],
    glibc: null,
    drives: [],
    role: "client",
    roleReason: "Phones use an AI that runs on your PC or in the cloud.",
    checks: [],
  };
}

/** Checks this computer and decides host or client. Maps to `get_hardware_report`. */
export async function getHardwareReport(minDriver?: number): Promise<HardwareReport> {
  const phone = mobilePlatform();
  if (phone) {
    // A phone is always a client and has nothing to check (the command does not exist in the phone apps).
    return phoneHardwareReport(phone);
  }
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

// ---- P17: Basalt updates ----

let browserUpdate: UpdateState = {
  applicable: true,
  autoCheck: true,
  current: "0.8.0",
  latest: "0.8.1",
  status: "ready",
  notes: "Faster replies with long conversations, and fixes for image answers.",
  notesUrl: "https://github.com/jesdga95/basalt/releases/tag/v0.8.1",
  previous: null,
  lastChecked: null,
  unverified: false,
  startFailed: false,
};

/** What is known about Basalt updates, without going online. Maps to `get_basalt_update_state`. */
export async function getBasaltUpdateState(): Promise<UpdateState> {
  if (!isTauri()) {
    return browserUpdate;
  }
  return invoke<UpdateState>("get_basalt_update_state");
}

/** Looks on GitHub for a newer signed Basalt release. Maps to `check_basalt_update`. */
export async function checkBasaltUpdate(): Promise<UpdateState> {
  if (!isTauri()) {
    return browserUpdate;
  }
  return invoke<UpdateState>("check_basalt_update");
}

/** Turns the daily automatic check on or off. Maps to `set_basalt_auto_check`. */
export async function setBasaltAutoCheck(enabled: boolean): Promise<UpdateState> {
  if (!isTauri()) {
    browserUpdate = { ...browserUpdate, autoCheck: enabled };
    return browserUpdate;
  }
  return invoke<UpdateState>("set_basalt_auto_check", { enabled });
}

/**
 * Installs the latest Basalt beside the current one and switches when it works (progress arrives
 * through `onProgress` with job `update`). A failure is a result with `ok: false`, not an exception.
 * Maps to `update_basalt`.
 */
export async function updateBasalt(allowUntested = false): Promise<UpdateResult> {
  if (!isTauri()) {
    const from = browserUpdate.current ?? "0.8.0";
    const to = browserUpdate.latest ?? from;
    browserUpdate = { ...browserUpdate, current: to, previous: from, status: "up-to-date" };
    return { ok: true, version: to, message: `Updated to v${to}.`, details: [] };
  }
  return invoke<UpdateResult>("update_basalt", { allowUntested });
}

/** Goes back to the previous Basalt version that was kept. Maps to `rollback_basalt`. */
export async function rollbackBasalt(): Promise<UpdateResult> {
  if (!isTauri()) {
    const back = browserUpdate.previous ?? "0.8.0";
    const was = browserUpdate.current ?? back;
    browserUpdate = { ...browserUpdate, current: back, previous: null, latest: was, status: "ready" };
    return { ok: true, version: back, message: `Went back to v${back}.`, details: [] };
  }
  return invoke<UpdateResult>("rollback_basalt");
}

/** Subscribes to update state changes (`onyx://update`). Returns an unsubscribe function. */
export async function onUpdateState(handler: (s: UpdateState) => void): Promise<() => void> {
  if (!isTauri()) {
    return () => {};
  }
  return listen<UpdateState>("onyx://update", (event) => handler(event.payload));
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
    downloads: 186000,
    updated: "2026-12-07T10:00:00Z",
    name: "Qwen4 (35B)",
    maker: "Alibaba Qwen",
    description: "Our pick for a 16 GB card: smart, fast, reads pictures and videos, and remembers very long chats.",
    source: "onyx-pick",
    repo: "jesdga/Qwen4-35B-A3B-Basalt",
    abilities: ["text", "pictures", "video", "long-documents", "reasoning", "tools"],
    task: "Image-Text-to-Text",
    baseModel: "Qwen/Qwen4-35B-A3B",
    maxContext: 1_048_576,
    kind: "moe",
    packs: [pack("Qwen4-35B-A3B-NVFP4.basalt", QWEN4_BYTES, "NVFP4")],
    recommendedForVramGib: 16,
    guideUrl: "https://github.com/jesdga95/basalt/blob/main/docs/models/qwen4-35b-a3b.md",
  },
  {
    id: "Gemma-4-12B",
    downloads: 1200000,
    updated: "2026-07-20T10:00:00Z",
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
    downloads: 9400000,
    updated: "2026-08-15T10:00:00Z",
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
    downloads: 42000,
    updated: "2026-11-30T10:00:00Z",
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

/** The browser preview (not the tests) also shows a community upload made by three people, to show grouping. */
const previewCommunity: CatalogModel[] = [
  {
    // A community upload that three people uploaded with exactly the same files: one row, "3 uploads".
    id: "basalt-community/Inkling-2-Mini-Basalt",
    name: "Inkling 2 Mini",
    maker: "basalt-community",
    description: "Made for very long documents and research.",
    source: "community",
    repo: "basalt-community/Inkling-2-Mini-Basalt",
    abilities: ["text", "long-documents"],
    maxContext: 1_048_576,
    kind: "moe",
    packs: [pack("Inkling-2-Mini-NVFP4.basalt", 19_600_000_000, "NVFP4")],
    recommendedForVramGib: null,
    guideUrl: null,
    downloads: 640000,
    updated: "2026-11-08T10:00:00Z",
    uploads: [
      { repo: "basalt-community/Inkling-2-Mini-Basalt", uploader: "basalt-community", downloads: 640000, updated: "2026-11-08T10:00:00Z" },
      { repo: "unsloth/Inkling-2-Mini-Basalt", uploader: "unsloth", downloads: 210000, updated: "2026-12-09T10:00:00Z" },
      { repo: "nvfp4-lab/Inkling-2-Mini-Basalt", uploader: "nvfp4-lab", downloads: 88000, updated: "2026-08-20T10:00:00Z" },
    ],
  },
];

/** Reads the model library. Maps to `get_catalog`. */
export async function getCatalog(): Promise<CatalogModel[]> {
  if (!isTauri()) {
    return import.meta.env.MODE === "test" ? referenceCatalog : [...referenceCatalog, ...previewCommunity];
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
      fileIndex: 1,
      fileCount: p.parts.length || 1,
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
export async function deleteModel(id: string, confirmed = false): Promise<void> {
  if (!isTauri()) {
    const i = browserLocalModels.findIndex((m) => m.id === id);
    if (i >= 0) {
      browserLocalModels.splice(i, 1);
    }
    return;
  }
  return invoke<void>("delete_model", { id, confirmed });
}

/** Moves the models folder (progress arrives as job `move-models` on `onProgress`). Maps to `move_models_folder`. */
export async function moveModelsFolder(newFolder: string): Promise<void> {
  if (!isTauri()) {
    return;
  }
  return invoke<void>("move_models_folder", { newFolder });
}

/** Stops a running models-folder move; copies made so far are removed. Maps to `cancel_move_models`. */
export async function cancelMoveModels(): Promise<void> {
  if (!isTauri()) {
    return;
  }
  return invoke<void>("cancel_move_models");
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
    // The browser preview (not the tests) takes a few seconds to "load" a chosen model, so the loading bar shows.
    if (modelId && import.meta.env.MODE !== "test") {
      const mine = ++browserLoad;
      for (let p = 0; p <= 100; p += 10) {
        if (mine !== browserLoad) throw new Error("Loading was cancelled.");
        browserServer = { ...browserServer, state: "starting", percent: p };
        await new Promise((r) => setTimeout(r, 600));
      }
    }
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

let browserLoad = 0;

/** Stops the AI. Maps to `stop_server`. */
export async function stopServer(): Promise<void> {
  if (!isTauri()) {
    browserLoad += 1;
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

/** Whether free memory is short, with a plain sentence for the settings card. Maps to `get_memory_advice`. */
export async function getMemoryAdvice(): Promise<MemoryAdvice | null> {
  if (!isTauri()) return browserMemoryAdvice;
  return invoke<MemoryAdvice | null>("get_memory_advice");
}
let browserMemoryAdvice: MemoryAdvice | null = null;
/** Browser sample data only (tests set it). */
export function setBrowserMemoryAdvice(a: MemoryAdvice | null): void {
  browserMemoryAdvice = a;
}

/** The guard rail: would these settings run on this PC? Maps to `preview_settings`. */
export async function previewSettings(settings: Settings, modelId?: string): Promise<Fit> {
  if (!isTauri()) {
    const tight = settings.simple.conversationLength === "longest" && !settings.simple.saveMemory;
    return {
      split: {
        gpuModel: 12_966_319_260,
        ramModel: 8_566_565_376,
        conversation: 123_153_408,
        free: 3_976_888_164,
        sentence:
          "On your 17.1 GB graphics card the model uses 13.0 GB and the conversation memory 0.1 GB, leaving 4.0 GB free. Another 8.6 GB of the model sits in RAM.",
      },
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

// ---- P38: more speed (host only) ----

/** The cards in this PC and the speed choices now saved. Maps to `get_more_speed_info`. */
export async function getMoreSpeedInfo(): Promise<MoreSpeedInfo> {
  if (!isTauri()) {
    return { gpus: { cards: [{ index: 0, name: "GeForce RTX 5080", vramMib: 16303, supported: true }], offer: false, gpu: "", explanation: "" }, gpu: "", gpuMode: "", maxRunning: 1, suggestedRequests: 1, pairedDevices: 0, codingApp: false };
  }
  return invoke<MoreSpeedInfo>("get_more_speed_info");
}

/** Each way of using all the graphics cards, checked by the memory planner. Maps to `preview_gpu_modes`. */
export async function previewGpuModes(modelId?: string): Promise<GpuModePreview[]> {
  if (!isTauri()) return [];
  return invoke<GpuModePreview[]>("preview_gpu_modes", { modelId: modelId ?? null });
}

/** The memory cost of answering several requests at once. Maps to `preview_max_running`. */
export async function previewMaxRunning(requests: number, modelId?: string): Promise<ConcurrencyPreview> {
  if (!isTauri()) return { requests, extraBytes: requests > 1 ? 400_000_000 * requests : 0, badge: "fits-gpu", sentence: requests > 1 ? `Answering ${requests} requests at once reserves about ${(0.4 * requests).toFixed(1)} GB more graphics memory.` : "One request at a time. Nothing extra is reserved." };
  return invoke<ConcurrencyPreview>("preview_max_running", { requests, modelId: modelId ?? null });
}

/** Auto-tune: tries a few settings with Basalt's speed test (progress is job `autotune`). Maps to `start_autotune`. */
export async function startAutotune(modelId?: string): Promise<TuneResult> {
  if (!isTauri()) {
    return { model: "qwen4", beforeTokensPerSecond: 198.2, afterTokensPerSecond: 214.6, faster: true, trials: [], changes: [{ key: "spec", value: 12, plain: "Guess 12 words ahead at a time." }] };
  }
  return invoke<TuneResult>("start_autotune", { modelId: modelId ?? null });
}

/** Stops Auto-tune; the settings stay exactly as they were. Maps to `cancel_autotune`. */
export async function cancelAutotune(): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("cancel_autotune");
}

/** The result waiting for Keep and the last kept one. Maps to `get_autotune_state`. */
export async function getAutotuneState(): Promise<TuneState> {
  if (!isTauri()) return { pending: null, kept: null };
  return invoke<TuneState>("get_autotune_state");
}

/** Keeps the found settings. Maps to `keep_autotune`. */
export async function keepAutotune(): Promise<KeptTune> {
  if (!isTauri()) throw new Error("Auto-tune runs in the Onyx Studio app.");
  return invoke<KeptTune>("keep_autotune");
}

/** Forgets a result that was not kept. Maps to `discard_autotune`. */
export async function discardAutotune(): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("discard_autotune");
}

/** Puts back what a kept Auto-tune changed for its model; settings changed since stay and are named. Maps to `undo_autotune`. */
export async function undoAutotune(): Promise<UndoReport> {
  if (!isTauri()) return { model: "", restored: [], keptChanged: [], message: "" };
  return invoke<UndoReport>("undo_autotune");
}

// ---- P20: Test my speed (local model only) ----

const browserSpeedHistory: SpeedResult[] = [];

/** Runs the fixed speed test on the local model and keeps the result. Maps to `run_speed_test`. */
export async function runSpeedTest(): Promise<SpeedResult> {
  if (!isTauri()) {
    const result: SpeedResult = {
      date: new Date().toISOString(),
      model: "Qwen4-35B-A3B",
      preset: "Recommended",
      tokens: 300,
      seconds: 1.48,
      tokensPerSecond: 202.7,
      wordsPerSecond: 152,
    };
    browserSpeedHistory.unshift(result);
    browserSpeedHistory.length = Math.min(browserSpeedHistory.length, 5);
    return result;
  }
  return invoke<SpeedResult>("run_speed_test");
}

/** The last five speed tests, newest first. Maps to `get_speed_history`. */
export async function getSpeedHistory(): Promise<SpeedResult[]> {
  if (!isTauri()) {
    return [...browserSpeedHistory];
  }
  return invoke<SpeedResult[]>("get_speed_history");
}

// ---- P10: chats and projects (the browser preview keeps them in memory) ----

const browserProjects: Project[] = [];
const browserChats = new Map<string, Chat>();
/** Browser preview only: pictures sent in a chat, by their `attachments/<chat id>/<name>` path. */
const browserAttachments = new Map<string, AttachmentData>();
const browserChatListeners = new Set<(e: ChatEvent) => void>();
/** Messages on branches that are not shown, by chat (the preview's copy of `otherMessages`). */
const browserOther = new Map<string, Message[]>();
let browserClock = 0;

/** A time stamp that always moves forward, so versions of a message sort in the order they were made. */
function tick(): string {
  browserClock = Math.max(browserClock + 1, Date.now());
  return new Date(browserClock).toISOString();
}

function withSiblings(chat: Chat): Chat {
  const all = [...chat.messages, ...(browserOther.get(chat.id) ?? [])];
  return {
    ...chat,
    messages: chat.messages.map((m) => {
      const ids = all
        .filter((x) => (x.parentId ?? null) === (m.parentId ?? null))
        .sort((a, b) => a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id))
        .map((x) => x.id);
      return ids.length > 1 ? { ...m, siblings: ids } : { ...m };
    }),
  };
}

/** Shows the branch that holds `messageId` (the preview's version of `select_branch`). */
function showBranch(chat: Chat, messageId: string): void {
  if (chat.messages.some((m) => m.id === messageId)) return;
  const all = [...chat.messages, ...(browserOther.get(chat.id) ?? [])];
  const byId = new Map(all.map((m) => [m.id, m]));
  const path: Message[] = [];
  for (let m = byId.get(messageId); m && !path.includes(m); m = m.parentId ? byId.get(m.parentId) : undefined) path.unshift(m);
  if (path.length === 0) throw new Error("That message isn't in this chat any more.");
  for (;;) {
    const last = path[path.length - 1];
    const next = all
      .filter((x) => (x.parentId ?? null) === last.id && !path.includes(x))
      .sort((a, b) => a.createdAt.localeCompare(b.createdAt) || a.id.localeCompare(b.id))
      .pop();
    if (!next) break;
    path.push(next);
  }
  const ids = new Set(path.map((m) => m.id));
  browserOther.set(chat.id, all.filter((m) => !ids.has(m.id)));
  chat.messages = path;
}
let browserCounter = 0;

function browserId(): string {
  browserCounter += 1;
  return `preview-${browserCounter}`;
}

function nowIso(): string {
  return new Date().toISOString();
}

/** The first six words of a message (the chat's title). */
export function titleFromMessage(text: string): string {
  const words = text.trim().split(/\s+/).filter(Boolean).slice(0, 6).join(" ");
  return words || "New chat";
}

/** All projects. Maps to `list_projects`. */
export async function listProjects(): Promise<Project[]> {
  if (!isTauri()) {
    return [...browserProjects];
  }
  return invoke<Project[]>("list_projects");
}

/** Saves a project (an empty id makes a new one). Maps to `save_project`. */
export async function saveProject(project: Project): Promise<Project> {
  if (!isTauri()) {
    const existing = browserProjects.find((p) => p.id === project.id);
    const saved: Project = existing
      ? { ...project, files: existing.files, createdAt: existing.createdAt }
      : { ...project, id: browserId(), files: [], createdAt: nowIso() };
    const i = browserProjects.findIndex((p) => p.id === saved.id);
    if (i >= 0) browserProjects[i] = saved;
    else browserProjects.push(saved);
    return saved;
  }
  return invoke<Project>("save_project", { project });
}

/** Deletes a project and its files. Maps to `delete_project`. */
export async function deleteProject(id: string): Promise<void> {
  if (!isTauri()) {
    const i = browserProjects.findIndex((p) => p.id === id);
    if (i >= 0) browserProjects.splice(i, 1);
    for (const c of browserChats.values()) if (c.projectId === id) c.projectId = null;
    return;
  }
  return invoke<void>("delete_project", { id });
}

/** Adds a file (base64) to a project. Maps to `add_project_file`. */
export async function addProjectFile(projectId: string, name: string, data: string): Promise<Project> {
  if (!isTauri()) {
    const p = browserProjects.find((x) => x.id === projectId);
    if (!p) throw new Error("That project doesn't exist any more.");
    p.files = [...p.files.filter((f) => f.name !== name), { name, path: `files/${projectId}/${name}`, size: data.length }];
    return p;
  }
  return invoke<Project>("add_project_file", { projectId, name, data });
}

/** Removes a file from a project. Maps to `remove_project_file`. */
export async function removeProjectFile(projectId: string, name: string): Promise<Project> {
  if (!isTauri()) {
    const p = browserProjects.find((x) => x.id === projectId);
    if (!p) throw new Error("That project doesn't exist any more.");
    p.files = p.files.filter((f) => f.name !== name);
    return p;
  }
  return invoke<Project>("remove_project_file", { projectId, name });
}

/** All chats, newest first. Maps to `list_chats`. */
export async function listChats(): Promise<ChatSummary[]> {
  if (!isTauri()) {
    return [...browserChats.values()]
      .sort((a, b) => b.updatedAt.localeCompare(a.updatedAt))
      .map(({ id, title, projectId, updatedAt, model }) => ({ id, title, projectId, updatedAt, model }));
  }
  return invoke<ChatSummary[]>("list_chats");
}

/** One chat with its messages. Maps to `get_chat`. */
export async function getChat(id: string): Promise<Chat> {
  if (!isTauri()) {
    const c = browserChats.get(id);
    if (!c) throw new Error("That chat doesn't exist any more.");
    return structuredClone(withSiblings(c));
  }
  return invoke<Chat>("get_chat", { id });
}

/** Saves a chat (an empty id makes a new one; changing `model` switches models). Maps to `save_chat`. */
export async function saveChat(chat: Chat): Promise<Chat> {
  if (!isTauri()) {
    const stamp = nowIso();
    const saved: Chat = chat.id
      ? { ...chat, updatedAt: stamp }
      : { ...chat, id: browserId(), createdAt: stamp, updatedAt: stamp };
    const shown = new Set(saved.messages.map((m) => m.id));
    const kept = [...(browserChats.get(saved.id)?.messages ?? []), ...(browserOther.get(saved.id) ?? [])].filter((m) => !shown.has(m.id));
    browserOther.set(saved.id, structuredClone(kept));
    browserChats.set(saved.id, structuredClone({ ...saved, messages: saved.messages.map((m) => ({ ...m, siblings: undefined })) }));
    return saved;
  }
  return invoke<Chat>("save_chat", { chat });
}

/** Deletes a chat. Maps to `delete_chat`. */
export async function deleteChat(id: string): Promise<void> {
  if (!isTauri()) {
    browserChats.delete(id);
    return;
  }
  return invoke<void>("delete_chat", { id });
}

/** Subscribes to answers as they are written (`onyx://chat`). Returns an unsubscribe function. */
export async function onChat(handler: (e: ChatEvent) => void): Promise<() => void> {
  if (!isTauri()) {
    browserChatListeners.add(handler);
    return () => {
      browserChatListeners.delete(handler);
    };
  }
  return listen<ChatEvent>("onyx://chat", (event) => handler(event.payload));
}

/**
 * Sends a message and streams the answer through `onChat`; resolves with the finished answer.
 * Maps to `send_message`.
 */
export async function sendMessage(chatId: string, parts: IncomingPart[], options?: ChatOptions): Promise<Message> {
  if (!isTauri()) {
    const chat = browserChats.get(chatId);
    if (!chat) throw new Error("That chat doesn't exist any more.");
    const text = parts.map((p) => (p.kind === "text" ? p.text : `[${p.name}]`)).join("\n");
    if (!chat.messages.some((m) => m.role === "user") && (chat.title === "" || chat.title === "New chat")) {
      chat.title = titleFromMessage(text);
    }
    chat.messages.push({
      id: browserId(),
      role: "user",
      parts: parts.map((p, i) => {
        if (p.kind === "text") return p;
        if (p.kind !== "image") return { kind: "document", file: p.name, name: p.name, mime: p.mime };
        const file = `attachments/${chatId}/${Math.random().toString(16).slice(2, 10).padEnd(8, "0")}-${i}-${p.name}`;
        browserAttachments.set(file, { name: file.slice(file.lastIndexOf("/") + 1), mime: p.mime, data: p.data });
        return { kind: "image", file, mime: p.mime };
      }),
      model: null,
      stats: null,
      reasoning: null,
      createdAt: tick(),
      parentId: chat.messages.length ? chat.messages[chat.messages.length - 1].id : null,
    });
    void options;
    return browserAnswer(chat, chatId);
  }
  return invoke<Message>("send_message", { chatId, parts, options: options ?? null });
}

/** Stops the answer being written (what is written so far is kept). Maps to `stop_generation`. */
export async function stopGeneration(chatId: string): Promise<void> {
  if (!isTauri()) {
    return;
  }
  return invoke<void>("stop_generation", { chatId });
}

/** The preview's streamed answer to the last message of the chat. */
function browserAnswer(chat: Chat, chatId: string): Message {
  const reply = "This is a preview answer. Open the desktop app to chat with your AI.";
  const messageId = browserId();
  for (const word of reply.split(" ")) {
    for (const h of browserChatListeners) h({ chatId, messageId, delta: `${word} `, reasoningDelta: "", done: false, stats: null, error: null });
  }
  const stats = { tokens: reply.split(" ").length, tokS: 200, ttftS: 0.1 };
  for (const h of browserChatListeners) h({ chatId, messageId, delta: "", reasoningDelta: "", done: true, stats, error: null });
  const message: Message = { id: messageId, role: "assistant", parts: [{ kind: "text", text: reply }], model: chat.model, stats, reasoning: null, createdAt: tick(), parentId: chat.messages.length ? chat.messages[chat.messages.length - 1].id : null };
  chat.messages.push(message);
  chat.updatedAt = nowIso();
  return message;
}

// ---- P33: tools the AI can use ----

const noTools: ToolSettings = { readFile: false, listFolder: false, calculator: false, currentTime: false, runPython: false, makePicture: false, imageProvider: "", imageModel: "", folders: [] };

/**
 * What the AI may use (Settings > Tools). On a phone this is the PC's setting, because tools run there.
 * Maps to `get_tool_settings`. Missing or unavailable means everything is off.
 */
export async function getToolSettings(): Promise<ToolSettings> {
  if (!isTauri()) return noTools;
  try {
    return await invoke<ToolSettings>("get_tool_settings");
  } catch {
    return noTools;
  }
}

/** Saves Settings > Tools (PC only). Maps to `save_tool_settings`. */
export async function saveToolSettings(settings: ToolSettings): Promise<ToolSettings> {
  if (!isTauri()) return settings;
  return invoke<ToolSettings>("save_tool_settings", { settings });
}

/**
 * Answers the card for a tool call (works from a paired phone too). Maps to `answer_tool_call`. `runner` is this
 * screen's secret for a Python card it allows: the PC then asks this screen, and only this one, to run the code.
 */
export async function answerToolCall(chatId: string, callId: string, decision: ToolDecision, runner?: string): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("answer_tool_call", runner ? { chatId, callId, decision, runner } : { chatId, callId, decision });
}

/**
 * The tool cards of this chat that are still waiting for an answer, so a screen that opens or reloads (this PC's
 * or a paired phone's) can show them. Maps to `pending_tool_calls`; nothing is waiting when it can't be asked.
 */
export async function getPendingToolCalls(chatId: string): Promise<ToolEvent[]> {
  if (!isTauri()) return [];
  try {
    return await invoke<ToolEvent[]>("pending_tool_calls", { chatId });
  } catch {
    return [];
  }
}

// ---- P42: Python sandbox ----

/** Subscribes to requests to run approved Python code (`onyx://sandbox-run`). Returns an unsubscribe function. */
export async function onSandboxRun(handler: (r: SandboxRequest) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<SandboxRequest>("onyx://sandbox-run", (event) => handler(event.payload));
}

/** The files of the folder picked for this chat, for a run that is waiting (read-only). Maps to `sandbox_input_files`. */
export async function sandboxInputFiles(chatId: string, callId: string, runner: string): Promise<SandboxFile[]> {
  if (!isTauri()) return [];
  return invoke<SandboxFile[]>("sandbox_input_files", { chatId, callId, runner });
}

/** Sends back what the code did. Maps to `sandbox_result`. */
export async function submitSandboxResult(chatId: string, callId: string, runner: string, result: SandboxResult): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("sandbox_result", { chatId, callId, runner, result });
}

/**
 * The address of the Python sandbox page, on the sandbox's own scheme (served by the app; `onyx-sandbox://localhost`
 * on Mac, Linux and iPhone, `http://onyx-sandbox.localhost` on Windows and Android). Empty outside the app.
 */
export function sandboxPageUrl(): string {
  if (!isTauri()) return "";
  return convertFileSrc("sandbox.html", "onyx-sandbox");
}

/** The folder Python may read in this chat, or null. Maps to `get_sandbox_folder`. */
export async function getSandboxFolder(chatId: string): Promise<SandboxFolderInfo | null> {
  if (!isTauri()) return null;
  try {
    return await invoke<SandboxFolderInfo | null>("get_sandbox_folder", { chatId });
  } catch {
    return null;
  }
}

/** Picks (or with null, clears) the folder Python may read in this chat. PC only. Maps to `set_sandbox_folder`. */
export async function setSandboxFolder(chatId: string, path: string | null): Promise<SandboxFolderInfo | null> {
  if (!isTauri()) return null;
  return invoke<SandboxFolderInfo | null>("set_sandbox_folder", { chatId, path });
}

// ---- P34: MCP connections (PC only) ----

const previewServers: McpServer[] = [];

/** The saved connections. Maps to `list_mcp_servers`. */
export async function listMcpServers(): Promise<McpServer[]> {
  if (!isTauri()) return structuredClone(previewServers);
  return invoke<McpServer[]>("list_mcp_servers");
}

/** Adds a connection (it is not started). The command has to be the one that was shown. Maps to `add_mcp_server`. */
export async function addMcpServer(server: NewMcpServer): Promise<McpServer> {
  if (!isTauri()) {
    const added: McpServer = {
      id: `preview-mcp-${previewServers.length + 1}`,
      name: server.name,
      enabled: true,
      kind: server.kind,
      command: server.command,
      args: server.args,
      envNames: server.env.map((e) => e.name),
      url: server.url,
      hasToken: !!server.token,
      tools: [],
      status: "not-checked",
      error: null,
      commandLine: server.kind === "stdio" ? commandLineOnly(server.confirmedCommand) : server.url,
      confirmLine: server.kind === "stdio" ? server.confirmedCommand : server.url,
      changedOutside: false,
    };
    previewServers.push(added);
    return structuredClone(added);
  }
  return invoke<McpServer>("add_mcp_server", { server });
}

/** The first line of a confirmed command (the part before the secret setting names). */
function commandLineOnly(confirmed: string): string {
  return confirmed.split("\n")[0];
}

/** Turns a connection back on after its full command was shown again (it was changed outside the app). Maps to `confirm_mcp_server`. */
export async function confirmMcpServer(id: string, confirmed: string): Promise<void> {
  if (!isTauri()) {
    const s = previewServers.find((x) => x.id === id);
    if (s) {
      s.enabled = true;
      s.changedOutside = false;
    }
    return;
  }
  return invoke<void>("confirm_mcp_server", { id, confirmed });
}

/** Removes a connection and its saved secrets. Maps to `remove_mcp_server`. */
export async function removeMcpServer(id: string): Promise<void> {
  if (!isTauri()) {
    const at = previewServers.findIndex((s) => s.id === id);
    if (at >= 0) previewServers.splice(at, 1);
    return;
  }
  return invoke<void>("remove_mcp_server", { id });
}

/** Turns a connection on or off. Maps to `set_mcp_enabled`. */
export async function setMcpEnabled(id: string, enabled: boolean): Promise<void> {
  if (!isTauri()) {
    const s = previewServers.find((x) => x.id === id);
    if (s) s.enabled = enabled;
    return;
  }
  return invoke<void>("set_mcp_enabled", { id, enabled });
}

/** "Ask every time" or "Allow without asking" for one tool. Maps to `set_mcp_tool_policy`. */
export async function setMcpToolPolicy(id: string, tool: string, allowWithoutAsking: boolean): Promise<void> {
  if (!isTauri()) {
    const t = previewServers.find((x) => x.id === id)?.tools.find((x) => x.name === tool);
    if (t) t.allowWithoutAsking = allowWithoutAsking;
    return;
  }
  return invoke<void>("set_mcp_tool_policy", { id, tool, allowWithoutAsking });
}

/** Starts the connection once, saves what it can do, stops it again. Maps to `check_mcp_server`. */
export async function checkMcpServer(id: string): Promise<McpServer> {
  if (!isTauri()) {
    const s = previewServers.find((x) => x.id === id);
    if (!s) throw new Error("That connection isn't there any more.");
    s.tools = [{ name: "example_tool", description: "A sample tool for the preview.", inputSchema: {}, allowWithoutAsking: false }];
    s.status = "ready";
    return structuredClone(s);
  }
  return invoke<McpServer>("check_mcp_server", { id });
}

/** Reads an mcp.json and shows what each entry would run; adds nothing. Maps to `preview_mcp_import`. */
export async function previewMcpImport(content: string): Promise<McpImportCandidate[]> {
  if (!isTauri()) {
    const parsed = JSON.parse(content) as { mcpServers?: Record<string, { command?: string; args?: string[]; url?: string }> };
    return Object.entries(parsed.mcpServers ?? {}).map(([name, e]) => ({
      name,
      kind: e.url ? "http" : "stdio",
      command: e.command ?? "",
      args: e.args ?? [],
      env: [],
      url: e.url ?? "",
      token: null,
      commandLine: e.url ?? [e.command ?? "", ...(e.args ?? [])].join(" "),
      problem: e.command || e.url ? null : "It has no \"command\" or \"url\".",
    }));
  }
  return invoke<McpImportCandidate[]>("preview_mcp_import", { content });
}

/** How many connections and tools the PC offers (a phone may read this). Maps to `get_mcp_summary`. */
export async function getMcpSummary(): Promise<McpSummary> {
  const none: McpSummary = { servers: 0, tools: 0 };
  if (!isTauri()) return none;
  try {
    return await invoke<McpSummary>("get_mcp_summary");
  } catch {
    return none;
  }
}

// ---- P36: answer format and compare ----

let previewFormat: AnswerFormat = { mode: "text", schema: "" };

/** The answer format (Settings > Advanced). Maps to `get_answer_format`. */
export async function getAnswerFormat(): Promise<AnswerFormat> {
  if (!isTauri()) return previewFormat;
  try {
    return await invoke<AnswerFormat>("get_answer_format");
  } catch {
    return { mode: "text", schema: "" };
  }
}

/** Saves the answer format (PC only). A schema must be a valid JSON Schema. Maps to `save_answer_format`. */
export async function saveAnswerFormat(format: AnswerFormat): Promise<AnswerFormat> {
  if (!isTauri()) {
    previewFormat = format;
    return format;
  }
  return invoke<AnswerFormat>("save_answer_format", { format });
}

/**
 * Sends the next message to the chat's model and to `other`; both answers are kept as versions.
 * Progress arrives through `onChat` with `side` 0 or 1. Maps to `compare_message`.
 */
export async function compareMessage(chatId: string, parts: IncomingPart[], other: ModelRef, options?: ChatOptions): Promise<CompareOutcome> {
  if (!isTauri()) {
    const chat = browserChats.get(chatId);
    if (!chat) throw new Error("That chat doesn't exist any more.");
    const text = parts.map((p) => (p.kind === "text" ? p.text : `[${p.name}]`)).join("\n");
    const user: Message = { id: browserId(), role: "user", parts: [{ kind: "text", text }], model: null, stats: null, reasoning: null, createdAt: tick(), parentId: chat.messages.length ? chat.messages[chat.messages.length - 1].id : null };
    chat.messages.push(user);
    const make = (side: number, model: ModelRef): Message => {
      const reply = side === 0 ? "This is the first preview answer." : "This is the second preview answer, a little different.";
      const id = browserId();
      const stats = { tokens: 9, tokS: side === 0 ? 200 : 60, ttftS: 0.2 };
      for (const h of browserChatListeners) h({ chatId, messageId: id, delta: reply, reasoningDelta: "", done: true, stats, error: null, side });
      return { id, role: "assistant", parts: [{ kind: "text", text: reply }], model, stats, reasoning: null, createdAt: tick(), parentId: user.id };
    };
    const a = make(0, chat.model);
    const b = make(1, other);
    chat.messages.push(a);
    browserOther.set(chatId, [...(browserOther.get(chatId) ?? []), b]);
    return { userMessageId: user.id, answers: [{ side: 0, model: chat.model, message: a, error: null }, { side: 1, model: other, message: b, error: null }] };
  }
  return invoke<CompareOutcome>("compare_message", { chatId, parts, other, options: options ?? null });
}

// ---- P35: connect a coding app ----

/** The address, model name and one card per coding app. Maps to `get_connect_info`. */
export async function getConnectInfo(): Promise<ConnectInfo> {
  if (!isTauri()) {
    return {
      running: true,
      address: "http://127.0.0.1:8080/v1",
      model: "qwen4-35b-a3b",
      needsKey: false,
      apps: [
        { id: "claude-code", name: "Claude Code", support: "no", note: "Claude Code can't use the AI on this PC.", snippet: null, whereToPut: null, configPath: null, fileExists: false, canWrite: false, docUrls: ["https://code.claude.com/docs/en/llm-gateway"] },
        { id: "codex", name: "Codex CLI", support: "unconfirmed", note: "Preview card.", snippet: 'model_provider = "onyx"', whereToPut: "Codex's settings file.", configPath: "~/.codex/config.toml", fileExists: false, canWrite: true, docUrls: ["https://learn.chatgpt.com/docs/config-file/config-advanced"] },
      ],
    };
  }
  return invoke<ConnectInfo>("get_connect_info");
}

/** Writes an app's settings file. An existing file is only replaced when `replace` is true (a copy is kept). Maps to `write_connect_config`. */
export async function writeConnectConfig(appId: string, replace: boolean): Promise<ConnectWriteResult> {
  if (!isTauri()) return { path: "~/.codex/config.toml", backup: replace ? "~/.codex/config.toml.onyx-backup" : null };
  return invoke<ConnectWriteResult>("write_connect_config", { appId, replace });
}

// ---- P31: edit, regenerate, branches, search, export ----

/**
 * Edits one of your messages: the new wording starts a new branch from that point and the answer is written
 * again; the old branch is kept. Maps to `edit_message`.
 */
export async function editMessage(chatId: string, messageId: string, text: string, options?: ChatOptions): Promise<Message> {
  if (!isTauri()) {
    const chat = browserChats.get(chatId);
    const old = chat?.messages.find((m) => m.id === messageId) ?? (browserOther.get(chatId) ?? []).find((m) => m.id === messageId);
    if (!chat || !old || old.role !== "user") throw new Error("Only your own messages can be edited.");
    if (!text.trim()) throw new Error("Type a message first.");
    const all = [...chat.messages, ...(browserOther.get(chatId) ?? [])];
    const mine: Message = { ...old, id: browserId(), parts: [{ kind: "text", text }, ...old.parts.filter((p) => p.kind !== "text")], createdAt: tick(), siblings: undefined };
    const keep: Message[] = [];
    for (let m = old.parentId ? all.find((x) => x.id === old.parentId) : undefined; m; m = m.parentId ? all.find((x) => x.id === m!.parentId) : undefined) keep.unshift(m);
    const shown = new Set([...keep, mine].map((m) => m.id));
    browserOther.set(chatId, all.filter((m) => !shown.has(m.id)));
    chat.messages = [...keep, mine];
    void options;
    return browserAnswer(chat, chatId);
  }
  return invoke<Message>("edit_message", { chatId, messageId, text, options: options ?? null });
}

/** Writes another answer to the same question (a new alternative at that spot). Maps to `regenerate_message`. */
export async function regenerateMessage(chatId: string, messageId: string, options?: ChatOptions): Promise<Message> {
  if (!isTauri()) {
    const chat = browserChats.get(chatId);
    const all = [...(chat?.messages ?? []), ...(browserOther.get(chatId) ?? [])];
    const old = all.find((m) => m.id === messageId);
    if (!chat || !old || old.role !== "assistant" || !old.parentId) throw new Error("Only answers can be written again.");
    const keep: Message[] = [];
    for (let m = all.find((x) => x.id === old.parentId); m; m = m.parentId ? all.find((x) => x.id === m!.parentId) : undefined) keep.unshift(m);
    const shown = new Set(keep.map((m) => m.id));
    browserOther.set(chatId, all.filter((m) => !shown.has(m.id)));
    chat.messages = keep;
    void options;
    return browserAnswer(chat, chatId);
  }
  return invoke<Message>("regenerate_message", { chatId, messageId, options: options ?? null });
}

/** Shows another branch (the one that holds this message). Nothing is deleted. Maps to `select_branch`. */
export async function selectBranch(chatId: string, messageId: string): Promise<Chat> {
  if (!isTauri()) {
    const chat = browserChats.get(chatId);
    if (!chat) throw new Error("That chat doesn't exist any more.");
    showBranch(chat, messageId);
    return structuredClone(withSiblings(chat));
  }
  return invoke<Chat>("select_branch", { chatId, messageId });
}

/** Searches every chat. Maps to `search_chats`. */
export async function searchChats(query: string, limit = 50): Promise<SearchHit[]> {
  if (!isTauri()) {
    const words = query.toLowerCase().split(/\s+/).filter(Boolean);
    if (words.length === 0) return [];
    const hits: SearchHit[] = [];
    for (const chat of browserChats.values()) {
      for (const m of [...chat.messages, ...(browserOther.get(chat.id) ?? [])]) {
        const text = m.parts.map((p) => (p.kind === "text" ? p.text : "")).join("\n");
        const low = text.toLowerCase();
        if (!words.every((w) => low.includes(w))) continue;
        const at = low.indexOf(words[0]);
        hits.push({ chatId: chat.id, chatTitle: chat.title, messageId: m.id, role: m.role, before: text.slice(Math.max(0, at - 40), at), matched: text.slice(at, at + words[0].length), after: text.slice(at + words[0].length, at + words[0].length + 80), date: m.createdAt });
      }
    }
    return hits.slice(0, limit);
  }
  return invoke<SearchHit[]>("search_chats", { query, limit });
}

/** A chat as a Markdown file or a print-friendly page. Maps to `export_chat`. */
export async function exportChat(chatId: string, format: ExportFormat): Promise<ExportedFile> {
  if (!isTauri()) {
    const chat = browserChats.get(chatId);
    if (!chat) throw new Error("That chat doesn't exist any more.");
    const lines = chat.messages.map((m) => `## ${m.role === "user" ? "You" : "Assistant"}\n\n${m.parts.map((p) => (p.kind === "text" ? p.text : "")).join("")}\n`);
    const body = `# ${chat.title}\n\n${lines.join("\n")}`;
    return format === "markdown" ? { fileName: `${chat.title}.md`, mime: "text/markdown", content: body } : { fileName: `${chat.title}.html`, mime: "text/html", content: `<!doctype html><title>${chat.title}</title><pre>${body}</pre>` };
  }
  return invoke<ExportedFile>("export_chat", { chatId, format });
}

/**
 * Asks where to save a file and writes it (computers only; a phone shares it instead). Returns the saved
 * path, or null when cancelled. Always runs on this device. Maps to `save_export_file`.
 */
export async function saveExportFile(fileName: string, content: string): Promise<string | null> {
  if (!isTauri() || isMobile()) throw new Error("Saving to a folder isn't available here.");
  return invoke<string | null>("save_export_file", { fileName, content });
}

// ---- P32: saved instructions ----

let browserInstructions: Instruction[] = [];

/** All saved instructions. Maps to `list_instructions`. */
export async function listInstructions(): Promise<Instruction[]> {
  if (!isTauri()) return structuredClone(browserInstructions);
  return invoke<Instruction[]>("list_instructions");
}

/** Saves an instruction (an empty id makes a new one; an unknown id is kept, which is how Undo works). Maps to `save_instruction`. */
export async function saveInstruction(instruction: Instruction): Promise<Instruction> {
  if (!isTauri()) {
    if (!instruction.name.trim()) throw new Error("Give the instruction a name.");
    const saved: Instruction = { ...instruction, id: instruction.id || browserId(), createdAt: instruction.createdAt || nowIso() };
    browserInstructions = browserInstructions.some((i) => i.id === saved.id) ? browserInstructions.map((i) => (i.id === saved.id ? saved : i)) : [...browserInstructions, saved];
    return structuredClone(saved);
  }
  return invoke<Instruction>("save_instruction", { instruction });
}

/** Deletes an instruction. Maps to `delete_instruction`. */
export async function deleteInstruction(id: string): Promise<void> {
  if (!isTauri()) {
    browserInstructions = browserInstructions.filter((i) => i.id !== id);
    return;
  }
  return invoke<void>("delete_instruction", { id });
}

/** Makes a copy of an instruction. Maps to `duplicate_instruction`. */
export async function duplicateInstruction(id: string): Promise<Instruction> {
  if (!isTauri()) {
    const i = browserInstructions.find((x) => x.id === id);
    if (!i) throw new Error("That instruction doesn't exist.");
    return saveInstruction({ ...i, id: "", name: `${i.name} copy`, createdAt: "" });
  }
  return invoke<Instruction>("duplicate_instruction", { id });
}

/** One instruction as a shareable `.onyx-instructions.json` file. Maps to `export_instruction`. */
export async function exportInstruction(id: string): Promise<ExportedFile> {
  if (!isTauri()) {
    const i = browserInstructions.find((x) => x.id === id);
    if (!i) throw new Error("That instruction doesn't exist.");
    const { name, text, defaultModel, thinking } = i;
    return { fileName: `${name}.onyx-instructions.json`, mime: "application/json", content: JSON.stringify({ format: "onyx-instructions", version: 1, instructions: [{ name, text, defaultModel, thinking }] }, null, 2) };
  }
  return invoke<ExportedFile>("export_instruction", { id });
}

/** Adds the instructions in a shared file (checked first; nothing in it is run). Maps to `import_instructions`. */
export async function importInstructions(content: string): Promise<Instruction[]> {
  if (!isTauri()) {
    let parsed: { format?: string; version?: number; instructions?: Array<{ name?: string; text?: string }> };
    try {
      parsed = JSON.parse(content);
    } catch {
      throw new Error("That isn't an Onyx Studio instructions file.");
    }
    if (parsed.format !== "onyx-instructions" || parsed.version !== 1 || !Array.isArray(parsed.instructions) || parsed.instructions.length === 0) throw new Error("That isn't an Onyx Studio instructions file.");
    const saved: Instruction[] = [];
    for (const i of parsed.instructions) saved.push(await saveInstruction({ id: "", name: String(i.name ?? ""), text: String(i.text ?? "") }));
    return saved;
  }
  return invoke<Instruction[]>("import_instructions", { content });
}

// ---- P15: cloud providers ----

let browserProviders: ProviderConnection[] = [];

/** The connected cloud providers (never with their keys). Maps to `list_providers`. */
export async function listProviders(): Promise<ProviderConnection[]> {
  if (!isTauri()) {
    return [...browserProviders];
  }
  return invoke<ProviderConnection[]>("list_providers");
}

/** Checks a key with the provider, then keeps it in the secure store. Maps to `connect_provider`. */
export async function connectProvider(kind: ProviderKind, key: string, options?: { label?: string; baseUrl?: string }): Promise<ProviderConnection> {
  if (!isTauri()) {
    if (!key.trim()) throw new Error("Paste your key first.");
    const conn: ProviderConnection = {
      id: kind === "compat" ? `compat:${browserId()}` : kind,
      kind,
      label: options?.label || kind,
      baseUrl: options?.baseUrl ?? null,
      connected: true,
    };
    browserProviders = [...browserProviders.filter((p) => p.id !== conn.id), conn];
    return conn;
  }
  return invoke<ProviderConnection>("connect_provider", { kind, label: options?.label ?? null, baseUrl: options?.baseUrl ?? null, key });
}

/** Forgets a provider and deletes its key. Maps to `disconnect_provider`. */
export async function disconnectProvider(id: string): Promise<void> {
  if (!isTauri()) {
    browserProviders = browserProviders.filter((p) => p.id !== id);
    return;
  }
  return invoke<void>("disconnect_provider", { id });
}

/** The models a connected provider offers (all paid, all send data off this PC). Maps to `list_cloud_models`. */
export async function listCloudModels(providerId: string): Promise<CloudModel[]> {
  if (!isTauri()) {
    return browserProviders.some((p) => p.id === providerId)
      ? [{ id: "preview-model", name: "Preview model", readsImages: true, paid: true, provider: providerId }]
      : [];
  }
  return invoke<CloudModel[]>("list_cloud_models", { providerId });
}

/** A model reference for the local AI. */
export function localModel(model = ""): ModelRef {
  return { provider: "local", model };
}

// ---- P14: this PC and other devices ----

let browserRole: Role | null = null;
let browserSharing: SharingStatus = { enabled: false, port: null, devices: 0, allowDevicesCloud: false, restartAi: false };
let browserDevices: DeviceInfo[] = [];
let browserHost: PairedHost | null = null;

/** This computer's role: what was chosen, or what the hardware check suggests. Maps to `get_role`. */
export async function getRole(): Promise<Role> {
  if (!isTauri()) {
    return browserRole ?? referenceHardwareReport.role;
  }
  return tauriInvoke<Role>("get_role");
}

/** Saves the chosen role and re-reads which transport to use. Maps to `set_role`. */
export async function setRole(role: Role): Promise<void> {
  if (mobilePlatform()) return; // a phone is always a client; the command does not exist there
  if (!isTauri()) {
    browserRole = role;
    return;
  }
  await tauriInvoke<void>("set_role", { role });
  await initTransport();
}

/**
 * Chooses the transport from the saved role: a client that is paired with a host sends its calls there
 * (and receives the host's events under their usual names); everything else runs locally.
 * Call once at startup, and after pairing.
 */
export async function initTransport(): Promise<TransportMode> {
  if (!isTauri()) {
    transportMode = "local";
    return transportMode;
  }
  const [role, host] = await Promise.all([tauriInvoke<Role>("get_role"), tauriInvoke<PairedHost | null>("get_paired_host")]);
  const remote = role === "client" && host !== null;
  transportMode = remote ? "remote" : "local";
  await tauriInvoke<void>("remote_events", { enabled: remote });
  return transportMode;
}

/** Whether other devices may use this PC. Maps to `get_sharing`. */
export async function getSharing(): Promise<SharingStatus> {
  if (!isTauri()) {
    return browserSharing;
  }
  return invoke<SharingStatus>("get_sharing");
}

/** Turns "Let other devices use this PC" on or off. Maps to `set_sharing`. */
export async function setSharing(enabled: boolean): Promise<SharingStatus> {
  if (!isTauri()) {
    browserSharing = { ...browserSharing, enabled, port: enabled ? 47600 : null, devices: browserDevices.length, restartAi: false };
    return browserSharing;
  }
  return invoke<SharingStatus>("set_sharing", { enabled });
}

/** Lets paired devices use this PC's cloud models (paid, with this PC's keys), or stops them. Maps to `set_devices_cloud`. */
export async function setDevicesCloud(allowed: boolean): Promise<SharingStatus> {
  if (!isTauri()) {
    browserSharing = { ...browserSharing, allowDevicesCloud: allowed, restartAi: false };
    return browserSharing;
  }
  return invoke<SharingStatus>("set_devices_cloud", { allowed });
}

/** Starts a 6-digit pairing code (valid 5 minutes). Maps to `start_pairing`. */
export async function startPairing(): Promise<PairingInfo> {
  if (!isTauri()) {
    if (!browserSharing.enabled) throw new Error('Turn on "Let other devices use this PC" first.');
    const fingerprint = "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12";
    return {
      code: "482913",
      expiresInSecs: 300,
      fingerprint,
      uri: `onyx://pair?host=192.168.1.20&port=47600&fp=${fingerprint}&code=482913`,
      qrSvg: '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 2 2"><rect width="1" height="1" fill="#000"/></svg>',
    };
  }
  return invoke<PairingInfo>("start_pairing");
}

/** On a client: pairs with the host using the code shown there. Maps to `pair_with_host`. */
export async function pairWithHost(address: string, code: string, deviceName: string, fingerprintHint?: string | null): Promise<PairedHost> {
  if (!isTauri()) {
    if (!/^\d{6}$/.test(code.trim())) throw new Error("That code isn't right.");
    browserHost = { address: address.includes(":") ? address : `${address}:47600`, fingerprint: "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12", hostName: "Desktop PC", deviceName };
    return browserHost;
  }
  const host = await invoke<PairedHost>("pair_with_host", { address, code, deviceName, fingerprintHint: fingerprintHint ?? null });
  await initTransport();
  return host;
}

/** What the pairing QR code on the host's screen says, when the text is one of ours (`onyx://pair?…`). */
export function looksLikePairingCode(text: string): boolean {
  return text.trim().startsWith("onyx://pair?");
}

/** On a phone: pairs with the PC named in a scanned QR code. Maps to `pair_with_qr`. */
export async function pairWithQr(text: string, deviceName: string): Promise<PairedHost> {
  if (!looksLikePairingCode(text)) {
    throw { code: "invalid", message: "That isn't an Onyx Studio pairing code. Scan the code shown on your PC under Settings, then Devices.", fix: "Try again" };
  }
  if (!isTauri()) {
    browserHost = { address: "192.168.1.20:47600", fingerprint: "ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12cd34ef56ab12", hostName: "Desktop PC", deviceName };
    return browserHost;
  }
  const host = await invoke<PairedHost>("pair_with_qr", { text, deviceName });
  await initTransport();
  return host;
}

/**
 * Opens the camera and reads one QR code (phone apps only). Asks for camera permission first. Returns the
 * text, or null if the person cancelled. The screen under the camera must be see-through while it runs.
 */
export async function scanPairingCode(): Promise<string | null> {
  const scanner = await import("@tauri-apps/plugin-barcode-scanner");
  let permission = await scanner.checkPermissions();
  if (permission !== "granted") permission = await scanner.requestPermissions();
  if (permission !== "granted") {
    throw {
      code: "camera-denied",
      message: "Onyx Studio needs the camera to scan the code on your PC.",
      fix: "Allow the camera for Onyx Studio in your phone's settings, or type the 6-digit code instead.",
    };
  }
  try {
    const result = await scanner.scan({ windowed: true, formats: [scanner.Format.QRCode] });
    return result.content;
  } catch (e) {
    if (scanCancelled) return null;
    throw e;
  } finally {
    scanCancelled = false;
  }
}

let scanCancelled = false;

/** Stops the camera started by `scanPairingCode`. */
export async function cancelQrScan(): Promise<void> {
  scanCancelled = true;
  const scanner = await import("@tauri-apps/plugin-barcode-scanner");
  await scanner.cancel();
}

/** On a client: the host this device is paired with. Maps to `get_paired_host`. */
export async function getPairedHost(): Promise<PairedHost | null> {
  if (!isTauri()) {
    return browserHost;
  }
  return invoke<PairedHost | null>("get_paired_host");
}

/** On a client: forgets the host. Maps to `forget_host`. */
export async function forgetHost(): Promise<void> {
  if (!isTauri()) {
    browserHost = null;
    return;
  }
  await invoke<void>("forget_host");
  await initTransport();
}

/** On the host: the paired devices. Maps to `list_devices`. */
export async function listDevices(): Promise<DeviceInfo[]> {
  if (!isTauri()) {
    return [...browserDevices];
  }
  return invoke<DeviceInfo[]>("list_devices");
}

/** On the host: unpairs a device at once. Maps to `remove_device`. */
export async function removeDevice(id: string): Promise<void> {
  if (!isTauri()) {
    browserDevices = browserDevices.filter((d) => d.id !== id);
    return;
  }
  return invoke<void>("remove_device", { id });
}

/** On the host: lets a paired device manage this PC (settings, models, the AI), or takes that away. Maps to `set_device_manage`. */
export async function setDeviceManage(id: string, canManage: boolean): Promise<void> {
  if (!isTauri()) {
    browserDevices = browserDevices.map((d) => (d.id === id ? { ...d, canManage } : d));
    return;
  }
  return invoke<void>("set_device_manage", { id, canManage });
}

/** Whether server mode (`onyx-studio --server`), not this window, is the host for this PC. Maps to `get_host_elsewhere`. */
export async function getHostElsewhere(): Promise<boolean> {
  if (!isTauri()) return false;
  return invoke<boolean>("get_host_elsewhere");
}

let browserServerAutostart: OsSwitch = { supported: true, enabled: false, note: null };
let browserOnyxCommand: OsSwitch = { supported: true, enabled: false, note: null };

/** Whether Onyx Studio starts at sign-in with no window (server mode). Maps to `get_server_autostart`. */
export async function getServerAutostart(): Promise<OsSwitch> {
  if (!isTauri()) return browserServerAutostart;
  return invoke<OsSwitch>("get_server_autostart");
}

/** Turns "start at sign-in without a window" on or off. Maps to `set_server_autostart`. */
export async function setServerAutostart(enabled: boolean): Promise<OsSwitch> {
  if (!isTauri()) {
    browserServerAutostart = { ...browserServerAutostart, enabled };
    return browserServerAutostart;
  }
  return invoke<OsSwitch>("set_server_autostart", { enabled });
}

/** Whether the onyx command is on the PATH. Maps to `get_onyx_command`. */
export async function getOnyxCommand(): Promise<OsSwitch> {
  if (!isTauri()) return browserOnyxCommand;
  return invoke<OsSwitch>("get_onyx_command");
}

/** Adds the onyx command to the PATH, or removes it. Maps to `set_onyx_command`. */
export async function setOnyxCommand(enabled: boolean): Promise<OsSwitch> {
  if (!isTauri()) {
    browserOnyxCommand = { ...browserOnyxCommand, enabled };
    return browserOnyxCommand;
  }
  return invoke<OsSwitch>("set_onyx_command", { enabled });
}

/** Looks for hosts on the local network (about 3 seconds). Maps to `find_hosts`. */
export async function findHosts(): Promise<FoundHost[]> {
  if (!isTauri()) {
    return [{ name: "Desktop PC", address: "192.168.1.20:47600" }];
  }
  return invoke<FoundHost[]>("find_hosts");
}


// ---- P4: setup state, locations and the folder picker ----

/** The folders Onyx Studio uses: app data (fixed), Basalt and models. */
export interface Locations {
  app: string;
  basalt: string;
  models: string;
}

const browserLocations: Locations = {
  app: "C:\\Users\\Shy\\AppData\\Local\\Tuvima\\Onyx Studio\\data",
  basalt: "C:\\Users\\Shy\\AppData\\Local\\Tuvima\\Onyx Studio\\data\\basalt",
  models: "E:\\Onyx Studio Models",
};
const BROWSER_SETUP_KEY = "onyx-preview-setup-state";
const BROWSER_LOCATIONS_KEY = "onyx-preview-locations";

function browserGet<T>(key: string, fallback: T): T {
  try {
    const raw = typeof localStorage === "undefined" ? null : localStorage.getItem(key);
    return raw ? (JSON.parse(raw) as T) : fallback;
  } catch {
    return fallback;
  }
}
function browserSet(key: string, value: unknown): void {
  try {
    if (typeof localStorage !== "undefined") localStorage.setItem(key, JSON.stringify(value));
  } catch {
    // preview only
  }
}

/** The locations in use. Maps to `get_locations`. */
export async function getLocations(): Promise<Locations> {
  if (!isTauri()) return browserGet(BROWSER_LOCATIONS_KEY, browserLocations);
  return invoke<Locations>("get_locations");
}

/** The folder Onyx Studio was installed in, when everything defaults to living there (Windows). Maps to `get_install_dir`. */
export async function getInstallDir(): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string | null>("get_install_dir");
}

/** Creates the Basalt and models folders and remembers them. Maps to `set_locations`. */
export async function setLocations(basalt: string, models: string): Promise<Locations> {
  if (!isTauri()) {
    const next = { ...browserLocations, basalt, models };
    browserSet(BROWSER_LOCATIONS_KEY, next);
    return next;
  }
  return invoke<Locations>("set_locations", { basalt, models });
}

/** The setup wizard's saved progress, or null before the first save. Maps to `get_setup_state`. */
export async function getSetupStateRaw(): Promise<unknown> {
  if (!isTauri()) return browserGet<unknown>(BROWSER_SETUP_KEY, null);
  return invoke<unknown>("get_setup_state");
}

/** Saves the setup wizard's progress. Maps to `save_setup_state`. */
export async function saveSetupStateRaw(state: unknown): Promise<void> {
  if (!isTauri()) {
    browserSet(BROWSER_SETUP_KEY, state);
    return;
  }
  await invoke<void>("save_setup_state", { state });
}

/** Opens the system folder picker. Null when cancelled or in the browser preview. Maps to `pick_folder`. */
export async function pickFolder(start?: string): Promise<string | null> {
  if (!isTauri()) return null;
  return invoke<string | null>("pick_folder", { start: start ?? null });
}

/** Whether a Hugging Face token is saved (never returns the token). Maps to `has_hf_token`. */
export async function hasHfToken(): Promise<boolean> {
  if (!isTauri()) return browserHasHfToken();
  return invoke<boolean>("has_hf_token");
}

/** Opens one of Onyx Studio's folders (or a model file's folder) in the file manager. Maps to `open_folder`. */
export async function openFolder(path: string): Promise<void> {
  if (!isTauri()) throw { code: "preview", message: `In the app this opens: ${path}`, fix: null };
  await invoke<void>("open_folder", { path });
}

/** Opens the logs folder in the file manager. Maps to `open_logs_folder`. */
export async function openLogsFolder(): Promise<void> {
  if (!isTauri()) throw { code: "preview", message: "In the app this opens the logs folder.", fix: null };
  await invoke<void>("open_logs_folder");
}

// ---- P18: app updates (always about this device's own app, never the host's) ----

/** Where people download a new version by hand. */
export const RELEASES_PAGE = "https://github.com/Tuvima/onyx-studio/releases/latest";

/** Looks for a newer Onyx Studio. Maps to `check_for_update`. Never throws: a failed check is a quiet `error` result. */
export async function checkForUpdate(): Promise<UpdateCheck> {
  if (!isTauri()) {
    return { status: "upToDate", version: null, notes: null, canInstall: false, message: null };
  }
  try {
    return await invoke<UpdateCheck>("check_for_update");
  } catch {
    return { status: "error", version: null, notes: null, canInstall: false, message: "Couldn't check for updates. Try again later." };
  }
}

/** Downloads the update found by the last check, in the background. Maps to `download_update`. */
export async function downloadUpdate(): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("download_update");
}

/** Progress of an app update download (`onyx://app-update-progress`): bytes done and the total when known. */
export async function onAppUpdateProgress(handler: (p: { done: number; total: number | null }) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<{ done: number; total: number | null }>("onyx://app-update-progress", (e) => handler(e.payload));
}

/** Installs the downloaded update and restarts the app. Maps to `restart_to_update`. */
export async function restartToUpdate(): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("restart_to_update");
}

/** Opens the releases page in the browser. Maps to `open_release_page`. */
export async function openReleasePage(): Promise<void> {
  if (!isTauri()) {
    window.open(RELEASES_PAGE, "_blank", "noopener");
    return;
  }
  return invoke<void>("open_release_page");
}

let browserUpdateSettings: UpdateSettings = { autoCheck: true };

/** Whether to check for app updates automatically. Maps to `get_update_settings`. */
export async function getUpdateSettings(): Promise<UpdateSettings> {
  if (!isTauri()) return browserUpdateSettings;
  return invoke<UpdateSettings>("get_update_settings");
}

/** Saves the automatic-update-check choice. Maps to `save_update_settings`. */
export async function saveUpdateSettings(settings: UpdateSettings): Promise<void> {
  if (!isTauri()) {
    browserUpdateSettings = settings;
    return;
  }
  return invoke<void>("save_update_settings", { settings });
}

// ---- P29: use the Basalt and models already on this PC ----

/** Looks (without running anything) for a Basalt and for model packs already here. Maps to `scan_existing`. */
export async function scanExisting(extra: string[] = []): Promise<ScanResult> {
  if (!isTauri()) return { basalt: [], modelFolders: [], incomplete: false };
  return invoke<ScanResult>("scan_existing", { extra });
}

/** Stops a scan that is running. Maps to `cancel_scan`. */
export async function cancelScan(): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("cancel_scan");
}

/** Does this folder already hold a Basalt Onyx Studio could use? Runs nothing. Maps to `inspect_engine_folder`. */
export async function inspectEngineFolder(folder: string): Promise<BasaltCandidate | null> {
  if (!isTauri()) return null;
  return invoke<BasaltCandidate | null>("inspect_engine_folder", { folder });
}

/** "Use it": checks that Basalt and uses it as it is. Maps to `adopt_basalt`. */
export async function adoptBasalt(path: string): Promise<AdoptOutcome> {
  if (!isTauri()) return { kind: "adopted", version: "0.8.0", path };
  return invoke<AdoptOutcome>("adopt_basalt", { path });
}

/** "Add them": adds the missing parts into the person's Basalt folder. `consent` must be true. Maps to `repair_adopted_basalt`. */
export async function repairAdoptedBasalt(path: string, consent: boolean): Promise<AdoptOutcome> {
  if (!isTauri()) return { kind: "adopted", version: "0.8.0", path };
  return invoke<AdoptOutcome>("repair_adopted_basalt", { path, consent });
}

/** Model packs in a folder the person chose. Maps to `scan_models_folder`. */
export async function scanModelsFolder(folder: string): Promise<FoundModel[]> {
  if (!isTauri()) return [];
  return invoke<FoundModel[]>("scan_models_folder", { folder });
}

/** Uses the packs in a folder where they are (nothing is copied). Maps to `adopt_models`. */
export async function adoptModels(folder: string, ids?: string[]): Promise<unknown[]> {
  if (!isTauri()) return [];
  return invoke<unknown[]>("adopt_models", { folder, ids });
}

/** Checks an added model against the official pack (reads the whole file; takes a while). Maps to `check_official_model`. */
export async function checkOfficialModel(id: string): Promise<boolean | null> {
  if (!isTauri()) return null;
  return invoke<boolean | null>("check_official_model", { id });
}

// ---- P28: model details, links and speed sharing ----

/** The fit of every version of a model for this PC. Maps to `get_pack_fits`; the screen never waits on it. */
export async function getPackFits(modelId: string): Promise<PackFit[]> {
  if (!isTauri()) {
    const model = referenceCatalog.find((m) => m.id === modelId) ?? referenceCatalog[0];
    const base = referenceFits[model.id] ?? referenceFits["Qwen3.8-27B"];
    // Sample dots: small versions fit the card, middle ones need RAM, huge ones won't run.
    const badge = (bytes: number) => (bytes <= 14e9 ? "fits-gpu" : bytes <= 60e9 ? "ram-help" : "wont-run");
    return model.packs.map((p, i) => ({ file: p.file, quant: p.quant, totalSize: p.totalSize, fit: { ...base, badge: badge(p.totalSize) } as Fit, recommended: i === 0 }));
  }
  return invoke<PackFit[]>("get_pack_fits", { modelId });
}

/** Downloads, likes, licence and model card from Hugging Face (kept 24 h). Maps to `get_hf_details`. */
export async function getHfDetails(repo: string): Promise<HfDetails> {
  if (!isTauri()) {
    return {
      info: {
        repo,
        downloads: 48_213,
        likes: 312,
        lastModified: "2026-12-10T09:41:07.000Z",
        license: "apache-2.0",
        parameters: 35_100_000_000,
        baseModel: "Qwen/Qwen4-35B-A3B",
        task: "Image-Text-to-Text",
        abilities: ["text", "pictures", "reasoning", "tools"],
      },
      card: "# Sample model card\n\nThis is the preview card. [Hugging Face](https://huggingface.co/)",
      fetchedAt: Math.floor(Date.now() / 1000),
      stale: false,
    };
  }
  return invoke<HfDetails>("get_hf_details", { repo });
}

// The "Don't ask again" sites live in the app's settings file (Rust side), not in browser storage. This copy lets
// screens read the list without waiting; `loadTrustedSites` fills it from the app. In the browser preview it is
// the whole store.
let trustedSites: string[] = [];

/** Reads the saved list from the app (call once when a screen that opens links starts). Maps to `get_trusted_link_sites`. */
export async function loadTrustedSites(): Promise<string[]> {
  if (isTauri()) trustedSites = await invoke<string[]>("get_trusted_link_sites");
  return [...trustedSites];
}

/** The sites the person chose "Don't ask again" for (the last list read or changed). */
export function getTrustedSites(): string[] {
  return [...trustedSites];
}

/** Stops asking before opening links to this site. Maps to `add_trusted_link_site`. */
export function trustSite(host: string): Promise<void> {
  const h = host.trim().toLowerCase();
  if (!trustedSites.includes(h)) trustedSites = [...trustedSites, h];
  if (!isTauri()) return Promise.resolve();
  return invoke<string[]>("add_trusted_link_site", { host }).then((all) => {
    trustedSites = all;
  });
}

/** Asks again for every site (Settings > General). Maps to `reset_trusted_link_sites`. */
export function clearTrustedSites(): Promise<void> {
  trustedSites = [];
  if (!isTauri()) return Promise.resolve();
  return invoke<void>("reset_trusted_link_sites");
}

/** Opens a web address in the browser (the screens ask first). Maps to `open_external_url`. */
export async function openExternalUrl(url: string): Promise<void> {
  if (!isTauri()) {
    window.open(url, "_blank", "noopener,noreferrer");
    return;
  }
  return invoke<void>("open_external_url", { url });
}

/** Puts text on the clipboard. */
export async function copyText(text: string): Promise<void> {
  await navigator.clipboard.writeText(text);
}

/** Share your speed, Measure: stops the AI, runs Basalt's community benchmark, restarts. Maps to `start_bench`. */
export async function startBench(submitter: string, modelId?: string): Promise<BenchOutcome> {
  if (!isTauri()) {
    const row = { submitter, model: "Qwen4-35B-A3B", quant: "NVFP4", decode_tps: 201.4, prefill_16k_tps: 5120.3, prefill_64k_tps: 5400.9 };
    const entry: BenchEntry = { row, id: "0123456789ab", model: "Qwen4-35B-A3B", submitter, decodeTps: 201.4, prefill16kTps: 5120.3, prefill64kTps: 5400.9 };
    return { kind: "done", entry };
  }
  return invoke<BenchOutcome>("start_bench", { submitter, modelId: modelId ?? null });
}

/** Stops a running measurement. Maps to `cancel_bench`. */
export async function cancelBench(): Promise<void> {
  if (!isTauri()) return;
  return invoke<void>("cancel_bench");
}

/** The exact public file and GitHub's new-file link. Maps to `prepare_bench_share`. */
export async function prepareBenchShare(entry: BenchEntry, notes: string): Promise<BenchShare> {
  if (!isTauri()) {
    const contents = JSON.stringify({ ...entry.row, ...(notes ? { notes } : {}) }, null, 2) + "\n";
    return {
      fileName: `${entry.id}.json`,
      path: `docs/community/runs/${entry.model.toLowerCase()}/${entry.id}.json`,
      contents,
      newFileUrl: `https://github.com/jesdga95/basalt/new/main/docs/community/runs/${encodeURIComponent(entry.model.toLowerCase())}?filename=${encodeURIComponent(`${entry.id}.json`)}&value=${encodeURIComponent(contents)}`,
    };
  }
  return invoke<BenchShare>("prepare_bench_share", { entry, notes });
}

// ---- P37: find and tidy models ----

const browserCommunity: HfSearchResult = {
  modelId: "Tiny-Chat-Basalt",
  repo: "sample-uploader/Tiny-Chat-Basalt",
  uploader: "sample-uploader",
  downloads: 1204,
  likes: 18,
  lastModified: "2026-12-01T10:00:00.000Z",
  packs: [{ file: "Tiny-Chat-NVFP4.basalt", parts: [{ name: "Tiny-Chat-NVFP4.basalt", size: 4_200_000_000, sha256: "a".repeat(64) }], totalSize: 4_200_000_000, quant: "NVFP4" }],
  community: true,
};
let browserWarningAccepted = false;

/** Searches Hugging Face for repositories that hold Basalt model files. Maps to `search_hf_models`. */
export async function searchHfModels(query: string): Promise<HfSearchResult[]> {
  if (!isTauri()) {
    const q = query.trim().toLowerCase();
    return q === "" || browserCommunity.modelId.toLowerCase().includes(q) ? [browserCommunity] : [];
  }
  return invoke<HfSearchResult[]>("search_hf_models", { query });
}

/** Whether the one-time community warning was accepted. Maps to `get_community_warning`. */
export async function getCommunityWarning(): Promise<boolean> {
  if (!isTauri()) return browserWarningAccepted;
  return invoke<boolean>("get_community_warning");
}

/** Remembers that the community warning was accepted. Maps to `accept_community_warning`. */
export async function acceptCommunityWarning(): Promise<void> {
  if (!isTauri()) {
    browserWarningAccepted = true;
    return;
  }
  return invoke<void>("accept_community_warning");
}

let browserUpdates: ModelUpdates = { checkedAt: null, updates: [] };

/** What is known about newer versions of downloaded models (no network). Maps to `get_model_updates`. */
export async function getModelUpdates(): Promise<ModelUpdates> {
  if (!isTauri()) return browserUpdates;
  return invoke<ModelUpdates>("get_model_updates");
}

/** Looks on Hugging Face now. Maps to `check_model_updates`. */
export async function checkModelUpdates(): Promise<ModelUpdates> {
  if (!isTauri()) {
    browserUpdates = { ...browserUpdates, checkedAt: Math.floor(Date.now() / 1000) };
    return browserUpdates;
  }
  return invoke<ModelUpdates>("check_model_updates");
}

/** Downloads a model's new version beside the old one; it swaps in by itself once verified and started once. Maps to `update_model`. */
export async function updateModel(modelId: string): Promise<ModelUpdates> {
  if (!isTauri()) {
    browserUpdates = { ...browserUpdates, updates: browserUpdates.updates.map((u) => (u.modelId === modelId ? { ...u, status: "downloading", message: null } : u)) };
    return browserUpdates;
  }
  return invoke<ModelUpdates>("update_model", { modelId });
}

/** Subscribes to model update changes (`onyx://model-updates`). */
export async function onModelUpdates(handler: (u: ModelUpdates) => void): Promise<() => void> {
  if (!isTauri()) return () => {};
  return listen<ModelUpdates>("onyx://model-updates", (event) => handler(event.payload));
}

let browserCleanup: CleanupItem[] = [
  { id: "model:Old-Basalt/Old.basalt", kind: "unused-model", title: "Old model", detail: "Not used for 41 days · 6.1 GB", size: 6_100_000_000, lastUsed: 1_760_000_000, confirm: "This permanently deletes Old model (6.1 GB) from E:\\Onyx Models\\Old-Basalt\\Old.basalt. You can download it again later." },
  { id: "basalt:0.7.0", kind: "old-basalt", title: "Basalt 0.7.0", detail: "An older version of the engine · 2.3 GB", size: 2_300_000_000, lastUsed: null, confirm: "This deletes the old Basalt 0.7.0 folder (2.3 GB). The version you use and the one kept for “Go back” stay." },
];

/** What "Free up space" can remove. Maps to `list_cleanup`. */
export async function listCleanup(): Promise<CleanupItem[]> {
  if (!isTauri()) return [...browserCleanup];
  return invoke<CleanupItem[]>("list_cleanup");
}

/** Removes one row after the person confirmed it; returns the bytes freed. Maps to `remove_cleanup`. */
export async function removeCleanup(id: string, confirmed: boolean): Promise<number> {
  if (!isTauri()) {
    const item = browserCleanup.find((i) => i.id === id);
    if (!confirmed || !item) throw new Error("Confirm what will be deleted first.");
    browserCleanup = browserCleanup.filter((i) => i.id !== id);
    return item.size;
  }
  return invoke<number>("remove_cleanup", { id, confirmed });
}

// ---- P39: several models at once ----

let browserRouter: RouterSettings = { enabled: false, models: [], plan: null };

/** The "Keep more than one model ready" choice and the planner's last verdict. Maps to `get_router`. */
export async function getRouter(): Promise<RouterSettings> {
  if (!isTauri()) return browserRouter;
  return invoke<RouterSettings>("get_router");
}

/** Saves the choice (it applies the next time the AI starts) and asks the memory planner. Maps to `save_router`. */
export async function saveRouter(enabled: boolean, models: string[]): Promise<RouterSettings> {
  if (!isTauri()) {
    const [a, b] = models;
    browserRouter = {
      enabled,
      models,
      plan:
        models.length >= 2
          ? {
              fitsTogether: false,
              ready: [{ id: a, name: a, alias: a.toLowerCase(), gpu: 0 }],
              sleeping: [{ id: b, name: b, alias: b.toLowerCase(), why: `${b} sleeps on the drive and loads when you pick it (a little longer); another model then goes to sleep.`, parkedInRam: false, canRun: true }],
              maxLoaded: 1,
              parkMib: 0,
              message: `Only 1 can stay loaded together (${a}). Two loaded models never share a graphics card, so ${b} sleeps until you pick it.`,
            }
          : null,
    };
    return browserRouter;
  }
  return invoke<RouterSettings>("save_router", { enabled, models });
}


// ---- P44: pictures from cloud models (paid; the cost is shown first) ----

/** Picture models of the connected cloud providers; empty (so the action is hidden) when none can make pictures. Maps to `list_image_models`. */
export async function listImageModels(): Promise<ImageModel[]> {
  if (!isTauri()) return [];
  try {
    return await invoke<ImageModel[]>("list_image_models");
  } catch {
    return [];
  }
}

/** What one picture is expected to cost, for example "about $0.04". Maps to `estimate_image_cost`. */
export async function estimateImageCost(providerId: string, model: string): Promise<string> {
  if (!isTauri()) return "about $0.04";
  return invoke<string>("estimate_image_cost", { providerId, model });
}

/** Makes a picture from a description and adds it to the chat (paid; sent to the cloud). Maps to `make_picture`. */
export async function makePicture(chatId: string, prompt: string, providerId: string, model: string): Promise<Message> {
  if (!isTauri()) throw new Error("Pictures need the Onyx Studio app and a connected cloud provider.");
  return invoke<Message>("make_picture", { chatId, prompt, providerId, model });
}

/** True for `attachments/<chat id>/<name>` of a picture (mirrors the check `read_attachment` makes on the PC). */
export function isChatPicturePath(chatId: string, file: string): boolean {
  const prefix = `attachments/${chatId}/`;
  if (!chatId || !file.startsWith(prefix)) return false;
  const name = file.slice(prefix.length);
  return name !== "" && !/\.\.|[/\\:]/.test(name) && /\.(png|jpe?g|gif|webp)$/i.test(name);
}

/** A file kept with a chat (a picture), to show or save. Maps to `read_attachment`. */
export async function readAttachment(chatId: string, file: string): Promise<AttachmentData> {
  if (!isTauri()) {
    // Same rule as the app: only a picture of this chat (`attachments/<chat id>/<name>`).
    const found = isChatPicturePath(chatId, file) ? browserAttachments.get(file) : undefined;
    if (!found) throw new Error("This picture couldn't be shown. It may have been moved.");
    return found;
  }
  return invoke<AttachmentData>("read_attachment", { chatId, file });
}

/** Asks where to save a picture and writes it there; returns the saved path, or null when cancelled. Desktop only. */
export async function saveBinaryFile(fileName: string, data: string): Promise<string | null> {
  if (!isTauri() || isMobile()) throw new Error("Saving to a folder isn't available here.");
  return invoke<string | null>("save_binary_file", { fileName, data });
}

// ---- P43: speaking instead of typing (on this computer; nothing goes to the cloud) ----

const noSpeech: SpeechStatus = { available: false, modelReady: false, modelBytes: 0 };

/** Whether this computer can turn speech into text, and whether the speech model is downloaded. Maps to `get_speech_status`. */
export async function getSpeechStatus(): Promise<SpeechStatus> {
  if (!isTauri() || isMobile()) return noSpeech;
  try {
    return await invoke<SpeechStatus>("get_speech_status");
  } catch {
    return noSpeech;
  }
}

/** Downloads the speech model (about 150 MB, from Hugging Face, checked by SHA-256). Progress arrives through `onProgress` with job `speech`. Maps to `download_speech_model`. */
export async function downloadSpeechModel(): Promise<SpeechStatus> {
  return invoke<SpeechStatus>("download_speech_model");
}

/** Deletes the speech model. Maps to `remove_speech_model`. */
export async function removeSpeechModel(): Promise<SpeechStatus> {
  return invoke<SpeechStatus>("remove_speech_model");
}

/** Turns a recording (16 kHz mono 16-bit samples, base64) into text on this computer. Maps to `transcribe_audio`. */
/** Tells this computer the microphone button was pressed (Linux allows the next microphone request only then). */
export async function armMicrophone(): Promise<void> {
  if (!isTauri() || isMobile()) return;
  try {
    await invoke<void>("arm_microphone");
  } catch {
    // An older app without the command: the system decides on its own.
  }
}

export async function transcribeAudio(pcm: string, language?: string): Promise<string> {
  return invoke<string>("transcribe_audio", { pcm, language: language ?? null });
}
