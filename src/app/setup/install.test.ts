import { describe, expect, it, vi } from "vitest";
import { PausedError, overallFraction, runInstall, timeLeftText, type InstallDeps, type StageUpdate, type StageId } from "./install";

const doctorOk = { ok: true, checks: [] } as never;
const model = { id: "repo/Qwen.basalt", file: "Qwen.basalt", path: "/m/Qwen.basalt", size: 1, catalogId: "Qwen" };

function makeDeps(over: Partial<InstallDeps> = {}): InstallDeps {
  let downloaded = false;
  return {
    getInstallStatus: vi.fn(async () => ({ installed: false, version: null, path: null, doctorOk: false })),
    installBasalt: vi.fn(async () => doctorOk),
    getFfmpegStatus: vi.fn(async () => ({ available: false, version: null, source: "none" as const, fix: "sudo apt install ffmpeg" })),
    installFfmpeg: vi.fn(async () => ({ available: true, version: "8", source: "onyx" as const, fix: null })),
    listLocalModels: vi.fn(async () => (downloaded ? [model] : [])),
    listDownloads: vi.fn(async () =>
      downloaded
        ? [{ id: "d", repo: "repo", modelId: "Qwen", file: "Qwen.basalt", parts: [], totalSize: 10, doneBytes: 10, state: "done" as const, speedBps: 1, etaSecs: 0, error: null, destDir: "" }]
        : [],
    ),
    startDownload: vi.fn(async () => {
      downloaded = true;
      return {} as never;
    }),
    pauseDownload: vi.fn(async () => undefined),
    getServerStatus: vi.fn(async () => ({ state: "stopped" as const, percent: null, model: null, port: null, lastLines: [], message: null })),
    startServer: vi.fn(async () => ({ state: "running" as const, percent: null, model: "Qwen", port: 8080, lastLines: [], message: null })),
    ...over,
  };
}

function run(over: { video?: boolean; os?: "windows" | "linux"; completed?: string[]; deps?: InstallDeps; signal?: AbortSignal } = {}) {
  const updates: StageUpdate[] = [];
  const done: StageId[] = [];
  const deps = over.deps ?? makeDeps();
  const p = runInstall({
    video: over.video ?? false,
    os: over.os ?? "windows",
    modelId: "Qwen",
    packFile: "Qwen.basalt",
    completed: over.completed ?? [],
    signal: over.signal ?? new AbortController().signal,
    report: (u) => updates.push(u),
    onStageDone: (id) => {
      done.push(id);
    },
    deps,
    pollMs: 1,
  });
  return { p, updates, done, deps };
}

describe("runInstall", () => {
  it("runs install, download and server start in order and skips FFmpeg without video", async () => {
    const { p, done, updates, deps } = run();
    await p;
    expect(done).toEqual(["basalt", "model", "server"]);
    expect(updates.some((u) => u.id === "ffmpeg" && u.status === "skipped")).toBe(true);
    expect(deps.installFfmpeg).not.toHaveBeenCalled();
    expect(deps.startServer).toHaveBeenCalledWith("repo/Qwen.basalt");
  });

  it("installs FFmpeg on Windows when video was ticked", async () => {
    const { p, done, deps } = run({ video: true });
    await p;
    expect(done).toEqual(["basalt", "ffmpeg", "model", "server"]);
    expect(deps.installFfmpeg).toHaveBeenCalled();
  });

  it("on Linux shows the fix command for FFmpeg and carries on", async () => {
    const { p, updates, done } = run({ video: true, os: "linux" });
    await p;
    expect(updates.find((u) => u.status === "warn")?.note).toBe("sudo apt install ffmpeg");
    expect(done).toContain("server");
  });

  it("resumes: finished stages are not repeated", async () => {
    const deps = makeDeps();
    const { p } = run({ completed: ["basalt"], deps });
    await p;
    expect(deps.installBasalt).not.toHaveBeenCalled();
    expect(deps.getInstallStatus).not.toHaveBeenCalled();
  });

  it("skips the download when the model is already on this PC", async () => {
    const deps = makeDeps({ listLocalModels: vi.fn(async () => [model]) });
    const { p } = run({ deps });
    await p;
    expect(deps.startDownload).not.toHaveBeenCalled();
  });

  it("stops with a plain message when the health check fails", async () => {
    const deps = makeDeps({
      installBasalt: vi.fn(async () => ({ ok: false, checks: [{ id: "driver", status: "fail", title: "Graphics driver", detail: "is too old", fix: "Update it", fixUrl: null }] }) as never),
    });
    const { p } = run({ deps });
    await expect(p).rejects.toMatchObject({ message: "Graphics driver: is too old", fix: "Update it" });
  });

  it("Cancel pauses a running download and keeps what was downloaded", async () => {
    const ac = new AbortController();
    const item = { id: "d", repo: "repo", modelId: "Qwen", file: "Qwen.basalt", parts: [], totalSize: 10, doneBytes: 4, state: "downloading" as const, speedBps: 1, etaSecs: 5, error: null, destDir: "" };
    const deps = makeDeps({
      listLocalModels: vi.fn(async () => []),
      listDownloads: vi.fn(async () => [item]),
    });
    setTimeout(() => ac.abort(), 20);
    const { p } = run({ deps, signal: ac.signal });
    await expect(p).rejects.toBeInstanceOf(PausedError);
    expect(deps.pauseDownload).toHaveBeenCalledWith("d");
  });
});

describe("progress helpers", () => {
  it("weights the model download most and ignores FFmpeg without video", () => {
    const base = (s: StageUpdate["status"]): StageUpdate => ({ id: "basalt", status: s });
    const stages = { basalt: base("done"), ffmpeg: { id: "ffmpeg" as const, status: "skipped" as const }, model: { id: "model" as const, status: "working" as const, fraction: 0.5 }, server: { id: "server" as const, status: "waiting" as const } };
    expect(overallFraction(stages, false)).toBeGreaterThan(0.4);
    expect(overallFraction(stages, false)).toBeLessThan(0.6);
  });
  it("words the time left", () => {
    expect(timeLeftText(20)).toBe("Less than a minute left");
    expect(timeLeftText(600)).toBe("About 10 minutes left");
    expect(timeLeftText(null)).toBeNull();
  });
});
