import { describe, expect, it } from "vitest";
import {
  addModelLink,
  cancelDownload,
  clearHfToken,
  getBasaltConfig,
  getCatalog,
  getFit,
  getMetrics,
  getPowerSettings,
  getServerStatus,
  getSettings,
  getSources,
  inspectLink,
  listDownloads,
  listLocalModels,
  pauseDownload,
  previewSettings,
  recommend,
  saveSettings,
  savePowerSettings,
  setHfToken,
  setSources,
  startDownload,
  startServer,
  stopServer,
  getFfmpegStatus,
  getHardwareReport,
  getInstallStatus,
  installBasalt,
  listDrives,
  onProgress,
  runDoctor,
} from "./index";

describe("Onyx API browser mocks (reference machine)", () => {
  it("reports the RTX 5080 as a host with a memory warning", async () => {
    const r = await getHardwareReport();
    expect(r.role).toBe("host");
    expect(r.gpus[0].computeCap).toBe("12.0");
    expect(r.checks.map((c) => c.id)).toEqual(["gpu", "driver", "memory", "processor", "storage", "os"]);
    expect(r.checks.find((c) => c.id === "memory")?.status).toBe("warn");
  });

  it("lists drives, fastest first", async () => {
    const drives = await listDrives();
    expect(drives[0].speed).toBe("fastest");
  });

  it("returns an installed, healthy Basalt", async () => {
    expect((await getInstallStatus()).doctorOk).toBe(true);
    expect((await installBasalt()).ok).toBe(true);
    expect((await runDoctor()).cublasVersion).toBe("13.11.0");
  });

  it("reports FFmpeg and gives a no-op progress subscription", async () => {
    expect((await getFfmpegStatus()).available).toBe(true);
    const off = await onProgress(() => {});
    expect(typeof off).toBe("function");
    off();
  });
});

describe("Onyx API browser mocks: models, downloads, server (reference values)", () => {
  it("lists the catalog with Qwen4 as the 16 GB pick", async () => {
    const cat = await getCatalog();
    const q = cat.find((m) => m.id === "Qwen4-35B-A3B");
    expect(q?.source).toBe("onyx-pick");
    expect(q?.recommendedForVramGib).toBe(16);
    expect(q?.packs[0].totalSize).toBe(34_384_266_513);
  });

  it("estimates fit: Qwen4 needs RAM help, Gemma 4 12B fits the card", async () => {
    expect((await getFit("Qwen4-35B-A3B")).badge).toBe("ram-help");
    expect((await getFit("Gemma-4-12B")).badge).toBe("fits-gpu");
    expect((await getFit("Qwen4-35B-A3B")).largestContext.int8.starts).toBe(691_200);
  });

  it("recommends only models that cover every goal", async () => {
    const recs = await recommend(["video"]);
    expect(recs.length).toBeGreaterThan(0);
    expect(recs.every((r) => r.modelId !== "Gemma-4-12B")).toBe(true);
    expect(recs[0].modelId).toBe("Qwen4-35B-A3B");
  });

  it("explains links in plain language", async () => {
    expect((await inspectLink("hello")).message).toBe("Paste a Hugging Face model link.");
    const gguf = await inspectLink("https://huggingface.co/someone/model-GGUF");
    expect(gguf.ggufOnly).toBe(true);
    expect(gguf.message).toContain("LM Studio");
    expect((await addModelLink("https://huggingface.co/jesdga/Qwen4-35B-A3B-Basalt")).packs).toHaveLength(1);
  });

  it("starts, pauses and cancels a download", async () => {
    const d = await startDownload("Qwen4-35B-A3B", "Qwen4-35B-A3B-NVFP4.basalt");
    expect(d.state).toBe("downloading");
    await pauseDownload(d.id);
    expect((await listDownloads())[0].state).toBe("paused");
    await cancelDownload(d.id);
    expect(await listDownloads()).toHaveLength(0);
    await expect(startDownload("nope", "x")).rejects.toThrow();
  });

  it("keeps sources, token and settings in the preview", async () => {
    await setSources({ onyxPicks: true, basaltOfficial: true, community: false, addedByMe: true });
    expect((await getSources()).community).toBe(false);
    await setHfToken("hf_x");
    await clearHfToken();
    const s = await getSettings();
    expect(s.simple).toEqual({ conversationLength: "long", thinking: "deep", saveMemory: false });
    await saveSettings({ ...s, simple: { ...s.simple, saveMemory: true } });
    expect((await getSettings()).simple.saveMemory).toBe(true);
  });

  it("guards settings that would not run", async () => {
    const s = await getSettings();
    const longest = { ...s, simple: { ...s.simple, conversationLength: "longest" as const, saveMemory: false } };
    expect((await previewSettings(longest)).badge).toBe("wont-run");
    expect((await previewSettings(s)).badge).toBe("ram-help");
  });

  it("shows the golden Basalt config", async () => {
    const cfg = (await getBasaltConfig()) as { version: number; models: Record<string, unknown>[] };
    expect(cfg.version).toBe(2);
    expect(cfg.models[0]["max-context"]).toBe(131072);
    expect(cfg.models[0].alias).toBe("qwen4");
  });

  it("starts and stops the server and reads power and metrics", async () => {
    expect((await getServerStatus()).state).toBe("stopped");
    expect((await startServer()).state).toBe("running");
    await stopServer();
    expect((await getServerStatus()).state).toBe("stopped");
    expect((await listLocalModels())[0].catalogId).toBe("Qwen4-35B-A3B");
    const p = await getPowerSettings();
    expect(p.idleMinutes).toBe(15);
    await savePowerSettings({ ...p, idleMode: "while-open" });
    expect((await getPowerSettings()).idleMode).toBe("while-open");
    const m = await getMetrics();
    expect(m.tokSLast).toBe(202.7);
    expect(m.expertsSpilled).toBe(4897);
  });
});
