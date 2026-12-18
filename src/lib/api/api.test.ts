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
  addProjectFile,
  connectProvider,
  deleteChat,
  deleteProject,
  disconnectProvider,
  findHosts,
  forgetHost,
  getChat,
  getPairedHost,
  getRole,
  getSharing,
  listChats,
  listCloudModels,
  listDevices,
  listProjects,
  listProviders,
  localModel,
  onChat,
  pairWithHost,
  removeProjectFile,
  saveChat,
  saveProject,
  sendMessage,
  setRole,
  setDevicesCloud,
  setSharing,
  startPairing,
  stopGeneration,
  titleFromMessage,
  type ChatEvent,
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

describe("Onyx API chats, providers and devices (browser preview)", () => {
  it("keeps projects with files and removes them cleanly", async () => {
    const p = await saveProject({ id: "", name: "Taxes", instructions: "Be formal", files: [], defaultModel: null, createdAt: "" });
    expect(p.id).not.toBe("");
    expect((await addProjectFile(p.id, "notes.txt", "aGk=")).files[0].name).toBe("notes.txt");
    expect((await removeProjectFile(p.id, "notes.txt")).files).toHaveLength(0);
    expect(await listProjects()).toHaveLength(1);
    await deleteProject(p.id);
    expect(await listProjects()).toHaveLength(0);
  });

  it("streams an answer, titles the chat from the first six words and lists newest first", async () => {
    const chat = await saveChat({ id: "", title: "", projectId: null, createdAt: "", updatedAt: "", model: localModel("qwen4"), messages: [] });
    const events: ChatEvent[] = [];
    const off = await onChat((e) => events.push(e));
    const answer = await sendMessage(chat.id, [{ kind: "text", text: "Tell me a story about a brave little toaster" }], { reasoningEffort: "high" });
    off();
    expect(events.at(-1)?.done).toBe(true);
    expect(events.map((e) => e.delta).join("")).toBe(answer.parts[0].kind === "text" ? answer.parts[0].text.replace(/ $/, "") + " " : "");
    const saved = await getChat(chat.id);
    expect(saved.title).toBe("Tell me a story about a");
    expect(saved.messages).toHaveLength(2);
    expect((await listChats())[0].id).toBe(chat.id);
    await stopGeneration(chat.id);
    await deleteChat(chat.id);
    await expect(getChat(chat.id)).rejects.toThrow();
    expect(titleFromMessage("   ")).toBe("New chat");
  });

  it("connects a cloud provider without ever showing the key, and labels models paid", async () => {
    await expect(connectProvider("openai", "  ")).rejects.toThrow();
    const conn = await connectProvider("openai", "sk-test");
    expect(JSON.stringify(conn)).not.toContain("sk-test");
    expect((await listProviders())[0].id).toBe("openai");
    const models = await listCloudModels("openai");
    expect(models[0].paid).toBe(true);
    await disconnectProvider("openai");
    expect(await listProviders()).toHaveLength(0);
  });

  it("walks through sharing, pairing and the client's host", async () => {
    expect(await getRole()).toBe("host");
    await setRole("client");
    expect(await getRole()).toBe("client");
    await expect(startPairing()).rejects.toThrow();
    expect((await setSharing(true)).port).toBe(47600);
    expect((await getSharing()).enabled).toBe(true);
    expect((await startPairing()).code).toHaveLength(6);
    expect(await listDevices()).toHaveLength(0);
    await expect(pairWithHost("192.168.1.20", "12", "Phone")).rejects.toThrow();
    const host = await pairWithHost("192.168.1.20", "482913", "Phone");
    expect(host.address).toBe("192.168.1.20:47600");
    expect((await getPairedHost())?.hostName).toBe("Desktop PC");
    await forgetHost();
    expect(await getPairedHost()).toBeNull();
    expect((await findHosts())[0].address).toContain(":47600");
  });

  it("keeps paired devices off the cloud models until the owner allows it", async () => {
    expect((await getSharing()).allowDevicesCloud).toBe(false);
    expect((await setDevicesCloud(true)).allowDevicesCloud).toBe(true);
    // turning sharing off and on keeps the choice
    expect((await setSharing(false)).allowDevicesCloud).toBe(true);
    expect((await setDevicesCloud(false)).allowDevicesCloud).toBe(false);
  });
});

