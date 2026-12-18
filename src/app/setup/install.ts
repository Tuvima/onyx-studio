import * as api from "../../lib/api";
import type { DownloadItem, OsFamily, ServerStatus } from "../../lib/api";

export type StageId = "basalt" | "ffmpeg" | "model" | "server";
export type StageStatus = "waiting" | "working" | "done" | "skipped" | "warn" | "failed";

export interface StageUpdate {
  id: StageId;
  status: StageStatus;
  /** 0 to 1 while working. */
  fraction?: number;
  note?: string;
  /** Seconds left, when known (model download). */
  etaSecs?: number | null;
}

export const STAGE_LABEL: Record<StageId, string> = {
  basalt: "Installing the Basalt engine",
  ffmpeg: "Adding video support",
  model: "Downloading your model",
  server: "Starting the AI",
};

/** How much of the overall bar each stage is worth. */
export const STAGE_WEIGHT: Record<StageId, number> = { basalt: 0.1, ffmpeg: 0.03, model: 0.82, server: 0.05 };

export const STAGE_ORDER: StageId[] = ["basalt", "ffmpeg", "model", "server"];

/** The pieces of the API the installer uses (replaceable in tests). */
export interface InstallDeps {
  getInstallStatus: typeof api.getInstallStatus;
  installBasalt: typeof api.installBasalt;
  getFfmpegStatus: typeof api.getFfmpegStatus;
  installFfmpeg: typeof api.installFfmpeg;
  listLocalModels: typeof api.listLocalModels;
  listDownloads: typeof api.listDownloads;
  startDownload: typeof api.startDownload;
  pauseDownload: typeof api.pauseDownload;
  getServerStatus: typeof api.getServerStatus;
  startServer: typeof api.startServer;
}

export const realDeps: InstallDeps = {
  getInstallStatus: api.getInstallStatus,
  installBasalt: api.installBasalt,
  getFfmpegStatus: api.getFfmpegStatus,
  installFfmpeg: api.installFfmpeg,
  listLocalModels: api.listLocalModels,
  listDownloads: api.listDownloads,
  startDownload: api.startDownload,
  pauseDownload: api.pauseDownload,
  getServerStatus: api.getServerStatus,
  startServer: api.startServer,
};

export interface InstallPlan {
  video: boolean;
  os: OsFamily;
  modelId: string;
  packFile: string;
  /** Stages finished in an earlier run; they are skipped (and re-checked cheaply). */
  completed: string[];
  signal: AbortSignal;
  report: (u: StageUpdate) => void;
  /** Called after each stage finishes so the wizard can save its progress. */
  onStageDone: (id: StageId) => void | Promise<void>;
  deps?: InstallDeps;
  /** Milliseconds between download polls. */
  pollMs?: number;
}

export class PausedError extends Error {
  constructor() {
    super("Paused");
    this.name = "PausedError";
  }
}

const sleep = (ms: number) => new Promise<void>((r) => setTimeout(r, ms));

function check(signal: AbortSignal) {
  if (signal.aborted) throw new PausedError();
}

/** Where a failed setup left things, in the API's plain-English shape. */
function fail(message: string, fix: string | null): never {
  throw { code: "setup-failed", message, fix };
}

/**
 * Runs the setup: install Basalt, FFmpeg (only if video was ticked), download the model, start the
 * server. Each stage first looks at what is already there, so running it again carries on where it stopped.
 */
export async function runInstall(plan: InstallPlan): Promise<void> {
  const deps = plan.deps ?? realDeps;
  const { report, signal } = plan;
  const finish = async (id: StageId, update: Partial<StageUpdate> = {}) => {
    report({ id, status: "done", fraction: 1, ...update });
    await plan.onStageDone(id);
  };

  for (const id of STAGE_ORDER) {
    check(signal);
    if (id === "ffmpeg" && !plan.video) {
      report({ id, status: "skipped" });
      continue;
    }
    if ((id === "basalt" || id === "ffmpeg") && plan.completed.includes(id)) {
      report({ id, status: "done", fraction: 1 });
      continue;
    }
    report({ id, status: "working" });

    if (id === "basalt") {
      const s = await deps.getInstallStatus();
      if (!(s.installed && s.doctorOk)) {
        const doctor = await deps.installBasalt();
        if (!doctor.ok) {
          const bad = doctor.checks.find((c) => c.status === "fail");
          fail(bad ? `${bad.title}: ${bad.detail}` : "The Basalt engine didn't pass its health check.", bad?.fix ?? "Try again");
        }
      }
      await finish(id);
    } else if (id === "ffmpeg") {
      let status = await deps.getFfmpegStatus();
      if (!status.available && plan.os === "windows") status = await deps.installFfmpeg();
      if (status.available) await finish(id);
      else if (plan.os === "windows") fail("Video support couldn't be added.", status.fix ?? "Try again");
      else {
        // Linux and macOS: FFmpeg comes from the system. Show the command and carry on; video works once it is installed.
        report({ id, status: "warn", note: status.fix ?? "Install FFmpeg with your system's package manager, then restart Onyx Studio." });
        await plan.onStageDone(id);
      }
    } else if (id === "model") {
      const local = (await deps.listLocalModels()).find((m) => m.file === plan.packFile);
      if (!local) {
        const existing = (await deps.listDownloads()).find((d) => d.modelId === plan.modelId && d.file === plan.packFile);
        if (!existing || existing.state === "paused" || existing.state === "failed" || existing.state === "cancelled") {
          await deps.startDownload(plan.modelId, plan.packFile);
        }
        const result = await waitForDownload(plan, deps);
        if (result.state !== "done") fail(result.error ?? "The model download stopped.", "Try again");
      }
      await finish(id);
    } else {
      const local = (await deps.listLocalModels()).find((m) => m.file === plan.packFile);
      const modelId = local?.id;
      const now = await deps.getServerStatus();
      let status: ServerStatus = now.state === "running" ? now : await deps.startServer(modelId);
      for (let i = 0; i < 600 && status.state === "starting"; i++) {
        check(signal);
        report({ id, status: "working", fraction: status.percent == null ? undefined : status.percent / 100 });
        await sleep(plan.pollMs ?? 1000);
        status = await deps.getServerStatus();
      }
      if (status.state !== "running" && status.state !== "external" && status.state !== "asleep") {
        fail(status.message ?? "The AI didn't start.", "Try again");
      }
      await finish(id);
    }
  }
}

async function waitForDownload(plan: InstallPlan, deps: InstallDeps): Promise<DownloadItem> {
  for (;;) {
    if (plan.signal.aborted) {
      const current = (await deps.listDownloads()).find((d) => d.modelId === plan.modelId && d.file === plan.packFile);
      if (current && (current.state === "downloading" || current.state === "queued")) await deps.pauseDownload(current.id);
      throw new PausedError();
    }
    const item = (await deps.listDownloads()).find((d) => d.modelId === plan.modelId && d.file === plan.packFile);
    if (item) {
      plan.report({
        id: "model",
        status: "working",
        fraction: item.totalSize > 0 ? item.doneBytes / item.totalSize : undefined,
        etaSecs: item.etaSecs,
        note: item.state === "verifying" ? "Checking the file is complete" : undefined,
      });
      if (item.state === "done" || item.state === "failed" || item.state === "cancelled") return item;
    }
    await sleep(plan.pollMs ?? 1000);
  }
}

/** Overall progress 0 to 1 from the stage states. */
export function overallFraction(stages: Record<StageId, StageUpdate>, video: boolean): number {
  let total = 0;
  let done = 0;
  for (const id of STAGE_ORDER) {
    if (id === "ffmpeg" && !video) continue;
    const w = STAGE_WEIGHT[id];
    total += w;
    const s = stages[id];
    if (s.status === "done" || s.status === "warn" || s.status === "skipped") done += w;
    else if (s.status === "working") done += w * (s.fraction ?? 0);
  }
  return total > 0 ? done / total : 0;
}

export function timeLeftText(secs: number | null | undefined): string | null {
  if (secs == null || !isFinite(secs)) return null;
  if (secs < 60) return "Less than a minute left";
  const m = Math.round(secs / 60);
  if (m < 60) return `About ${m} ${m === 1 ? "minute" : "minutes"} left`;
  const h = Math.floor(m / 60);
  const rest = m % 60;
  return `About ${h} h ${rest} min left`;
}
