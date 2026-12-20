import { useCallback, useEffect, useRef, useState } from "react";
import { Link, useNavigate, useParams, useSearchParams, useLocation } from "react-router";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Columns2, Download, Eye, EyeOff, MessageCircle, MessageSquareText, MoreHorizontal, Pencil, Search, Trash2 } from "lucide-react";
import { approveHere, forgetApproval, pythonCodeOf } from "../../lib/sandbox/service";
import { getRouter, answerToolCall, compareMessage, deleteChat, getPendingToolCalls, editMessage, getToolSettings, exportChat, getChat, listInstructions, regenerateMessage, selectBranch, getFfmpegStatus, getInstallStatus, getServerStatus, installFfmpeg, getSettings, saveSettings, getTransportMode, isMobile, listLocalModels, listProviders, listProjects, localModel, makePicture, saveChat, sendMessage, startServer, stopGeneration, stopServer } from "../../lib/api";
import type { Chat, CompareOutcome, ImageModel, IncomingPart, Instruction, ModelRef, Thinking } from "../../lib/api";
import { Badge } from "../../components/Badge";
import { Button } from "../../components/Button";
import { Dialog } from "../../components/Dialog";
import { EmptyState } from "../../components/EmptyState";
import { ErrorState } from "../../components/ErrorState";
import { Menu } from "../../components/Menu";
import { ModelPicker } from "../../components/ModelPicker";
import { ComposerModel } from "./ComposerModel";
import { isLoaded } from "../models/modelRows";
import { bothReadyOnSeparateCards, COMPARE_LOCAL_REFUSAL, routerAliases } from "../../components/routerModels";
import { toShownError, type ShownError } from "../../components/toError";
import { useModelDirectory } from "../../components/useModelDirectory";
import { readAttachment, type Attachment } from "./attachments";
import { Composer } from "./Composer";
import { CompareView, type CompareColumn } from "./CompareView";
import { deliverFile, printToPdf } from "./exportFile";
import { FindBar } from "./FindBar";
import { INSTRUCTIONS_HELP, InstructionPicker } from "./InstructionPicker";
import { MessageList } from "./MessageList";
import { usePrefs } from "./prefs";
import { speak, stopSpeaking } from "../../lib/voice/readAloud";
import { lastSends, useStreamStore, type Stream } from "./streamStore";

const EFFORT: Record<Thinking, string | null> = { off: "none", quick: "low", deep: null };

/** Chat screen. `/chat` starts a new chat (optionally `?project=<id>`); `/chat/:chatId` opens one. */
export function ChatPage() {
  const { chatId } = useParams();
  const [params] = useSearchParams();
  const project = params.get("project");
  return <ChatView key={`${chatId ?? "new"}:${project ?? ""}`} chatId={chatId} projectParam={project} />;
}

function ChatView({ chatId, projectParam }: { chatId?: string; projectParam: string | null }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const directory = useModelDirectory();
  const lastModel = usePrefs((s) => s.lastModel);
  const setLastModel = usePrefs((s) => s.setLastModel);
  const stream: Stream | undefined = useStreamStore((s) => (chatId ? s.streams[chatId] : undefined));

  const chatQuery = useQuery({ queryKey: ["chat", chatId], queryFn: () => getChat(chatId!), enabled: !!chatId });

  // P33: a reloaded PC screen or a reopened phone shows the tool cards that are still waiting for an answer.
  const adoptPending = useStreamStore((s) => s.adoptPending);
  useEffect(() => {
    if (!chatId) return;
    let cancelled = false;
    void getPendingToolCalls(chatId).then((cards) => {
      if (!cancelled && cards.length > 0) adoptPending(chatId, cards);
    });
    return () => {
      cancelled = true;
    };
  }, [chatId, adoptPending]);
  // When a reply this screen only picked up (it didn't start it) ends, load what was saved.
  const wasAdopted = useRef(false);
  const adoptedNow = !!stream?.adopted;
  useEffect(() => {
    if (wasAdopted.current && !stream) void chatQuery.refetch();
    wasAdopted.current = adoptedNow;
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [adoptedNow, !!stream]);
  const projects = useQuery({ queryKey: ["projects"], queryFn: listProjects });
  const settings = useQuery({ queryKey: ["settings"], queryFn: getSettings });
  const server = useQuery({ queryKey: ["server-status"], queryFn: getServerStatus });
  const localModels = useQuery({ queryKey: ["local-models"], queryFn: listLocalModels });
  const router = useQuery({ queryKey: ["router"], queryFn: getRouter, staleTime: 10_000 });
  const providerList = useQuery({ queryKey: ["providers"], queryFn: listProviders });
  const engine = useQuery({ queryKey: ["install-status"], queryFn: getInstallStatus, enabled: getTransportMode() === "local" });

  // P33: tools are offered only when something is turned on in Settings > Tools (on the PC that runs the AI).
  const toolSettings = useQuery({ queryKey: ["tool-settings"], queryFn: getToolSettings });
  const ts = toolSettings.data;
  const toolsAvailable = !!ts && (ts.calculator || ts.currentTime || ts.runPython || (ts.folders.length > 0 && (ts.readFile || ts.listFolder)) || (ts.makePicture && !!ts.imageModel));
  const toolsOnMap = usePrefs((s) => s.toolsOn);
  const setToolsOn = usePrefs((s) => s.setToolsOn);
  const toolsOn = toolsAvailable && !!toolsOnMap[chatId ?? "new"];

  const instructionsQuery = useQuery({ queryKey: ["instructions"], queryFn: listInstructions });
  const instructions: Instruction[] = instructionsQuery.data ?? [];
  const [draftInstruction, setDraftInstruction] = useState<string | null>(null);

  const chat: Chat | undefined = chatQuery.data;
  const instructionId = chat ? (chat.instructionId ?? null) : draftInstruction;
  const projectId = chat?.projectId ?? projectParam;
  const project = (projects.data ?? []).find((p) => p.id === projectId);

  const [draftModel, setDraftModel] = useState<ModelRef | null>(null);
  const draftText = (useLocation().state as { draft?: string } | null)?.draft;
  const model: ModelRef = chat?.model ?? draftModel ?? project?.defaultModel ?? lastModel ?? localModel("");
  const described = directory.describe(model);

  const [chosenThinking, setChosenThinking] = useState<Thinking | null>(null);
  const thinking: Thinking = chosenThinking ?? settings.data?.simple.thinking ?? "quick";

  // P36: "Compare with…" sends the next message to a second model too and shows both answers side by side.
  const [compareWith, setCompareWith] = useState<ModelRef | null>(null);
  const [pickingCompare, setPickingCompare] = useState(false);
  const [compareRefused, setCompareRefused] = useState(false);
  const [comparison, setComparison] = useState<{ models: [ModelRef, ModelRef]; outcome: CompareOutcome | null } | null>(null);

  const [makingPicture, setMakingPicture] = useState(false);
  const [attachments, setAttachments] = useState<Attachment[]>([]);
  const [attachError, setAttachError] = useState<ShownError | null>(null);
  const [dragging, setDragging] = useState(false);
  const [loadingModel, setLoadingModel] = useState<string | null>(null);
  // Each load gets a number; Cancel bumps it so a load that finishes later is ignored.
  const loadToken = useRef(0);
  const previousLoad = useRef<string | null>(null);
  const [switchError, setSwitchError] = useState<ShownError | null>(null);
  const [startError, setStartError] = useState<ShownError | null>(null);
  const [confirmDelete, setConfirmDelete] = useState(false);
  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [pickingInstruction, setPickingInstruction] = useState(false);
  const [exporting, setExporting] = useState(false);
  const draggingDepth = useRef(0);
  const [finding, setFinding] = useState(false);
  const [notice, setNotice] = useState<string | null>(null);
  const [focusId, setFocusId] = useState<string | null>(null);
  const logArea = useRef<HTMLDivElement>(null);
  const lastAction = useRef<(() => void) | null>(null);
  const [searchParams, setSearchParams] = useSearchParams();
  const wantedMessage = searchParams.get("message");

  // P27: no wizard, so a chat can be opened before there is a model or an engine. It waits for both, with a plain message.
  const nothingToChatWith =
    getTransportMode() === "local" && localModels.data?.length === 0 && (providerList.data ?? []).every((p) => !p.connected) && (!chatId || !chat?.messages.length);
  const engineWaiting = getTransportMode() === "local" && model.provider === "local" && !nothingToChatWith && engine.data !== undefined && !engine.data.installed;

  const generating = !!stream && !stream.done;

  // P43: leaving the chat stops anything being read aloud.
  useEffect(() => () => stopSpeaking(), []);
  const aiStopped = model.provider === "local" && server.data !== undefined && server.data.state !== "running" && server.data.state !== "external" && server.data.state !== "asleep";

  // Video needs FFmpeg (a ~100 MB download, Windows). It is offered the first time a video is attached.
  const [ffmpegAsk, setFfmpegAsk] = useState<File[] | null>(null);
  const [ffmpegBusy, setFfmpegBusy] = useState(false);

  async function addVideoSupport() {
    const files = ffmpegAsk ?? [];
    setFfmpegBusy(true);
    try {
      const status = await installFfmpeg();
      if (!status.available) throw { code: "ffmpeg", message: "Video support couldn't be added.", fix: status.fix };
      setFfmpegAsk(null);
      await attach(files, true);
    } catch (e) {
      setFfmpegAsk(null);
      setAttachError(toShownError(e));
    } finally {
      setFfmpegBusy(false);
    }
  }

  async function attach(files: File[], videoReady = false) {
    setAttachError(null);
    if (!videoReady && files.some((f) => f.type.startsWith("video/"))) {
      try {
        if (!(await getFfmpegStatus()).available) {
          setFfmpegAsk(files);
          return;
        }
      } catch {
        // If the check itself fails, carry on: reading the file reports its own problem.
      }
    }
    for (const file of files) {
      try {
        const a = await readAttachment(file);
        setAttachments((prev) => [...prev, a]);
      } catch (e) {
        setAttachError(toShownError(e));
      }
    }
  }

  async function run(parts: IncomingPart[], user: Stream["user"]) {
    // A new message stops whatever was being read aloud.
    stopSpeaking();
    let id = chatId;
    lastAction.current = null;
    setStartError(null);
    try {
      if (!id) {
        const created = await saveChat({ id: "", title: "New chat", projectId: projectId ?? null, createdAt: "", updatedAt: "", model, messages: [], instructionId: draftInstruction });
        id = created.id;
        void qc.invalidateQueries({ queryKey: ["chats"] });
      }
      if (!chatId && toolsOn) setToolsOn(id, true);
      lastSends.set(id, { parts, user });
      useStreamStore.getState().begin(id, user);
      if (!chatId) void navigate(`/chat/${id}`, { replace: true });
      setLastModel(model);
      if (aiStopped) qc.setQueryData(["server-status"], await startServer(model.model || undefined));
      setComparison(null);
      if (compareWith) {
        // Two models answer the same message. Nothing here uses tools.
        const other = compareWith;
        setCompareWith(null);
        setComparison({ models: [model, other], outcome: null });
        useStreamStore.getState().beginCompare(id, user);
        try {
          const outcome = await compareMessage(id, parts, other, { reasoningEffort: EFFORT[thinking] });
          setComparison({ models: [model, other], outcome });
          await qc.invalidateQueries({ queryKey: ["chat", id] });
          void qc.invalidateQueries({ queryKey: ["chats"] });
          useStreamStore.getState().finish(id);
        } catch (e) {
          setComparison(null);
          useStreamStore.getState().finish(id);
          setStartError(toShownError(e));
        }
        return;
      }
      const message = await sendMessage(id, parts, { reasoningEffort: EFFORT[thinking], useTools: toolsOn });
      await qc.invalidateQueries({ queryKey: ["chat", id] });
      void qc.invalidateQueries({ queryKey: ["chats"] });
      useStreamStore.getState().finish(id, message.id);
      // "Read replies aloud automatically" (Settings > Advanced): off unless the person turned it on.
      if (usePrefs.getState().readAloud) speak(message.id, message.parts.map((p) => (p.kind === "text" ? p.text : "")).join(""));
    } catch (e) {
      if (id) useStreamStore.getState().fail(id, e);
      else setStartError(toShownError(e));
    }
  }

  /** "Make a picture": the cost was shown and accepted in the chat box. The picture is added to this chat. */
  async function makePictureFor(prompt: string, m: ImageModel) {
    stopSpeaking();
    setMakingPicture(true);
    try {
      let id = chatId;
      if (!id) {
        const created = await saveChat({ id: "", title: "New chat", projectId: projectId ?? null, createdAt: "", updatedAt: "", model, messages: [], instructionId: draftInstruction });
        id = created.id;
      }
      await makePicture(id, prompt, m.provider, m.model);
      await qc.invalidateQueries({ queryKey: ["chat", id] });
      void qc.invalidateQueries({ queryKey: ["chats"] });
      if (!chatId) void navigate(`/chat/${id}`, { replace: true });
    } finally {
      setMakingPicture(false);
    }
  }

  function send(text: string) {
    const parts: IncomingPart[] = [...(text ? [{ kind: "text" as const, text }] : []), ...attachments];
    const user = { text, files: attachments.map((a) => ({ name: a.name, kind: a.kind, preview: a.kind === "image" ? `data:${a.mime};base64,${a.data}` : undefined })) };
    setAttachments([]);
    void run(parts, user);
  }

  async function retry() {
    if (lastAction.current) {
      lastAction.current();
      return;
    }
    const again = chatId ? lastSends.get(chatId) : undefined;
    if (!again) return;
    if (aiStopped) {
      try {
        qc.setQueryData(["server-status"], await startServer(model.model || undefined));
      } catch (e) {
        useStreamStore.getState().fail(chatId!, e);
        return;
      }
    }
    void run(again.parts, again.user);
  }

  /** "Try again" under a saved error: answers the last message of yours again (nothing is replaced). */
  async function retrySaved() {
    if (!chat || !chatId) return;
    const last = chat.messages[chat.messages.length - 1];
    if (!last || last.role !== "user") return;
    const id = chatId;
    lastAction.current = () => void retrySaved();
    setStartError(null);
    useStreamStore.getState().begin(id, { text: "", files: [] });
    try {
      if (aiStopped) qc.setQueryData(["server-status"], await startServer(model.model || undefined));
      const message = await regenerateMessage(id, last.id, { reasoningEffort: EFFORT[thinking], useTools: toolsOn });
      await qc.invalidateQueries({ queryKey: ["chat", id] });
      void qc.invalidateQueries({ queryKey: ["chats"] });
      useStreamStore.getState().finish(id, message.id);
    } catch (e) {
      useStreamStore.getState().fail(id, e);
      void qc.invalidateQueries({ queryKey: ["chat", id] });
    }
  }

  /** The "almost out of memory" fix: Standard length and Save memory (chosen on the person's behalf), then restart the AI. */
  async function lessMemory() {
    try {
      const s = await getSettings();
      await saveSettings({ ...s, simpleByHand: true, simple: { ...s.simple, conversationLength: "standard", saveMemory: true } });
      await stopServer();
      qc.setQueryData(["server-status"], await startServer());
      void qc.invalidateQueries({ queryKey: ["settings"] });
      void qc.invalidateQueries({ queryKey: ["memory-advice"] });
      setSwitchError(null);
    } catch (e) {
      setSwitchError(toShownError(e));
    }
  }

  /** Edit (a new branch from your message) or write an answer again (a new alternative). The old branch is kept. */
  const branchAction = useCallback(
    async (kind: "edit" | "regenerate", messageId: string, text = "") => {
      if (!chat || !chatId) return;
      const id = chatId;
      const at = chat.messages.findIndex((m) => m.id === messageId);
      if (at < 0) return;
      lastAction.current = () => void branchAction(kind, messageId, text);
      setStartError(null);
      // Show the conversation as it will be: up to the edited message (or the question being answered again).
      qc.setQueryData(["chat", id], { ...chat, messages: chat.messages.slice(0, at) });
      useStreamStore.getState().begin(id, kind === "edit" ? { text, files: [] } : { text: "", files: [] });
      try {
        if (aiStopped) qc.setQueryData(["server-status"], await startServer(model.model || undefined));
        const options = { reasoningEffort: EFFORT[thinking], useTools: toolsOn };
        const message = kind === "edit" ? await editMessage(id, messageId, text, options) : await regenerateMessage(id, messageId, options);
        await qc.invalidateQueries({ queryKey: ["chat", id] });
        void qc.invalidateQueries({ queryKey: ["chats"] });
        useStreamStore.getState().finish(id, message.id);
      } catch (e) {
        useStreamStore.getState().fail(id, e);
        void qc.invalidateQueries({ queryKey: ["chat", id] });
      }
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [chat, chatId, aiStopped, thinking, toolsOn],
  );

  /** "Keep this one": that answer becomes the shown version; the other stays as another version. */
  async function keepAnswer(messageId: string) {
    if (!chatId) return;
    setSwitchError(null);
    try {
      qc.setQueryData(["chat", chatId], await selectBranch(chatId, messageId));
      setComparison(null);
    } catch (e) {
      setSwitchError(toShownError(e));
    }
  }

  const compareColumns = ((): [CompareColumn, CompareColumn] | null => {
    if (!comparison) return null;
    const col = (i: 0 | 1): CompareColumn => {
      const ref = comparison.models[i];
      const d = directory.describe(ref);
      const live = stream?.sides?.[i];
      const answer = comparison.outcome?.answers.find((a) => a.side === i);
      if (live && !answer) return { name: d.name, cloud: d.cloud, text: live.text, done: live.done, error: live.error, stats: live.stats, messageId: null };
      const text = answer?.message?.parts.map((p) => (p.kind === "text" ? p.text : "")).join("") ?? "";
      return { name: d.name, cloud: d.cloud, text, done: true, error: answer?.error ? toShownError(answer.error) : null, stats: answer?.message?.stats ?? null, messageId: answer?.message?.id ?? null };
    };
    return [col(0), col(1)];
  })();

  async function showVersion(messageId: string) {
    if (!chatId) return;
    setSwitchError(null);
    try {
      qc.setQueryData(["chat", chatId], await selectBranch(chatId, messageId));
    } catch (e) {
      setSwitchError(toShownError(e));
    }
  }

  // Opened from search (?message=…): show the branch that holds the message, scroll to it and mark it.
  useEffect(() => {
    if (!wantedMessage || !chat || !chatId) return;
    let cancelled = false;
    void (async () => {
      try {
        if (!chat.messages.some((m) => m.id === wantedMessage)) {
          qc.setQueryData(["chat", chatId], await selectBranch(chatId, wantedMessage));
        }
      } catch {
        // The message is gone (for example the chat was changed): just open the chat.
      }
      if (cancelled) return;
      setFocusId(wantedMessage);
      setSearchParams(
        (p) => {
          p.delete("message");
          return p;
        },
        { replace: true },
      );
    })();
    return () => {
      cancelled = true;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [wantedMessage, chat?.id]);

  useEffect(() => {
    if (!focusId) return;
    const t = setTimeout(() => setFocusId(null), 3000);
    return () => clearTimeout(t);
  }, [focusId]);

  async function chooseInstruction(id: string | null) {
    const picked = instructions.find((i) => i.id === id);
    if (chat) {
      await saveChat({ ...chat, instructionId: id });
      await qc.invalidateQueries({ queryKey: ["chat", chat.id] });
    } else {
      setDraftInstruction(id);
    }
    if (picked?.thinking) setChosenThinking(picked.thinking);
    if (picked?.defaultModel) await switchModel(picked.defaultModel);
  }

  function startRename() {
    setTitleDraft(chat?.title ?? "");
    setEditingTitle(true);
  }
  async function finishTitle(save: boolean) {
    if (!editingTitle) return;
    setEditingTitle(false);
    const next = titleDraft.trim();
    if (!save || !chat || next === "" || next === chat.title) return;
    try {
      await saveChat({ ...chat, title: next });
      await qc.invalidateQueries({ queryKey: ["chat", chat.id] });
      void qc.invalidateQueries({ queryKey: ["chats"] });
    } catch (e) {
      setSwitchError(toShownError(e));
    }
  }

  async function doExport(kind: "markdown" | "pdf") {
    if (!chatId) return;
    setNotice(null);
    try {
      if (kind === "markdown") {
        const done = await deliverFile(await exportChat(chatId, "markdown"));
        if (done !== "cancelled") setNotice(done === "shared" ? "Shared." : done === "saved" ? "Saved." : "Downloaded as a Markdown file.");
      } else {
        const done = await printToPdf(await exportChat(chatId, "html"));
        if (done === "html-file") setNotice("This device can't make a PDF itself, so the chat was saved as a web page (.html). Open it and print it to PDF.");
        else if (done === "print-dialog") setNotice("Choose “Save as PDF” in the print window.");
      }
    } catch (e) {
      setSwitchError(toShownError(e));
    }
  }

  // Ctrl/Cmd+F finds inside this chat.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "f" && chatId) {
        e.preventDefault();
        setFinding(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [chatId]);

  async function switchModel(ref: ModelRef) {
    setSwitchError(null);
    let next = ref;
    // P39: a model the PC keeps ready answers by its name, so switching to it needs no restart.
    const keptAlias = ref.provider === "local" && routerAliases(router.data).includes(ref.model);
    if (ref.provider === "local" && ref.model !== "" && !keptAlias) {
      const token = ++loadToken.current;
      // What was running before, so Cancel can go back to it.
      const was = server.data;
      const prevFile = was && (was.state === "running" || was.state === "asleep") ? (localModels.data ?? []).find((m) => isLoaded(was, m.catalogId ?? m.file, m.file)) : undefined;
      previousLoad.current = prevFile ? prevFile.id : null;
      setLoadingModel(directory.describe(ref).name);
      try {
        const status = await startServer(ref.model);
        if (token !== loadToken.current) return; // cancelled meanwhile
        qc.setQueryData(["server-status"], status);
        next = localModel(status.model ?? "");
      } catch (e) {
        if (token === loadToken.current) setSwitchError(toShownError(e));
        return;
      } finally {
        if (token === loadToken.current) setLoadingModel(null);
      }
    }
    setLastModel(next);
    if (chat) {
      await saveChat({ ...chat, model: next });
      await qc.invalidateQueries({ queryKey: ["chat", chat.id] });
      void qc.invalidateQueries({ queryKey: ["chats"] });
    } else {
      setDraftModel(next);
    }
  }

  /** Cancel on the loading bar: stops the load and starts the model that was running before (if one was). The chat keeps its model. */
  async function cancelLoad() {
    loadToken.current += 1;
    setLoadingModel(null);
    const previous = previousLoad.current;
    previousLoad.current = null;
    try {
      await stopServer();
      qc.setQueryData(["server-status"], previous ? await startServer(previous) : await getServerStatus());
    } catch (e) {
      setSwitchError(toShownError(e));
    }
  }

  const remove = useMutation({
    mutationFn: async () => {
      // An answer still being written is stopped first, so nothing is saved into a deleted chat.
      await stopGeneration(chatId!).catch(() => undefined);
      return deleteChat(chatId!);
    },
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ["chats"] });
      setConfirmDelete(false);
      void navigate(projectId ? `/projects/${projectId}` : "/chat", { replace: true });
    },
  });

  // Dropping files anywhere on the chat attaches them.
  const dropProps = {
    onDragEnter: (e: React.DragEvent) => {
      if (e.dataTransfer.types.includes("Files")) {
        draggingDepth.current += 1;
        setDragging(true);
      }
    },
    onDragOver: (e: React.DragEvent) => {
      if (e.dataTransfer.types.includes("Files")) e.preventDefault();
    },
    onDragLeave: () => {
      draggingDepth.current = Math.max(0, draggingDepth.current - 1);
      if (draggingDepth.current === 0) setDragging(false);
    },
    onDrop: (e: React.DragEvent) => {
      e.preventDefault();
      draggingDepth.current = 0;
      setDragging(false);
      void attach(Array.from(e.dataTransfer.files));
    },
  };

  useEffect(() => {
    document.title = chat?.title ? `${chat.title} · Onyx Studio` : "Onyx Studio";
  }, [chat?.title]);

  if (chatId && chatQuery.isError && !stream) {
    return (
      <div className="p-5 md:p-7">
        <ErrorState message={toShownError(chatQuery.error).message} fixLabel="Back to chat" onFix={() => void navigate("/chat")} />
      </div>
    );
  }

  const title = chat?.title && chat.title !== "" ? chat.title : "New chat";
  const compared = new Set((comparison?.outcome?.answers ?? []).flatMap((a) => (a.message ? [a.message.id] : [])));
  const messages = (chat?.messages ?? []).filter((m) => !compared.has(m.id));
  const empty = messages.length === 0 && !stream;

  const centeredNow = empty && !nothingToChatWith && !(chatId && chatQuery.isLoading && !stream);
  const composer = (
      <Composer
        initialText={draftText}
        attachments={attachments}
        onAttach={(files) => void attach(files)}
        onRemoveAttachment={(i) => setAttachments((prev) => prev.filter((_, j) => j !== i))}
        thinking={thinking}
        onThinking={setChosenThinking}
        generating={generating}
        blocked={!!loadingModel || nothingToChatWith || engineWaiting}
        onSend={send}
        onStop={() => chatId && void stopGeneration(chatId)}
        onMakePicture={makePictureFor}
        makingPicture={makingPicture}
        modelSlot={
          <ComposerModel
            value={model}
            onChange={(ref) => void switchModel(ref)}
            disabled={generating}
            placement="above"
            loading={loadingModel ? { name: loadingModel, percent: server.data?.state === "starting" ? server.data.percent : null } : null}
          />
        }
        loading={loadingModel ? { name: loadingModel, percent: server.data?.state === "starting" ? server.data.percent : null } : null}
        onCancelLoad={() => void cancelLoad()}
        centered={centeredNow}
        dragging={dragging}
        tools={toolsAvailable ? { on: toolsOn, onChange: (on) => setToolsOn(chatId ?? "new", on) } : undefined}
      />
  );

  return (
    <div className="relative flex h-full min-h-0 flex-col" {...dropProps}>
      <header className={isMobile() ? "flex flex-wrap items-center justify-between gap-2 border-b border-stone-850 px-3 py-2" : "flex min-h-[52px] items-center justify-between gap-3 border-b border-stone-850 px-5 md:px-7"}>
        <div className="flex min-w-0 items-center gap-2">
          {project ? (
            <>
              <Link to={`/projects/${project.id}`} className="truncate text-text-secondary no-underline hover:text-stone-50">
                {project.name}
              </Link>
              <span aria-hidden="true" className="text-stone-500">
                /
              </span>
            </>
          ) : null}
          {editingTitle && chat ? (
            <input
              aria-label="Chat name"
              autoFocus
              maxLength={120}
              value={titleDraft}
              onChange={(e) => setTitleDraft(e.target.value)}
              onFocus={(e) => e.currentTarget.select()}
              onBlur={() => void finishTitle(true)}
              onKeyDown={(e) => {
                if (e.key === "Enter") {
                  e.preventDefault();
                  void finishTitle(true);
                } else if (e.key === "Escape") {
                  e.stopPropagation();
                  void finishTitle(false);
                }
              }}
              className="h-8 min-w-0 flex-1 rounded-md border border-stone-700 bg-stone-950 px-2 text-sm font-semibold text-stone-50"
            />
          ) : (
            <>
              <h1 className="m-0 truncate text-sm font-semibold text-stone-50">{title}</h1>
              {chat ? (
                <button type="button" aria-label="Rename this chat" onClick={startRename} className="inline-flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md border-0 bg-transparent text-text-secondary hover:bg-stone-850 hover:text-stone-50">
                  <Pencil size={14} aria-hidden="true" />
                </button>
              ) : null}
            </>
          )}
        </div>
        <div className="flex items-center gap-2">
          {described.cloud ? <Badge>Paid · leaves this PC</Badge> : null}
          <PicturesToggle />
          <Menu
            align="right"
            ariaLabel="Chat options"
            label={<MoreHorizontal size={16} aria-hidden="true" />}
            triggerClassName="size-8 border-0 bg-transparent text-stone-200 px-0 hover:bg-stone-850 aria-expanded:bg-stone-850"
            menuClassName="w-[300px] max-w-[calc(100vw-1.5rem)]"
            items={[
              ...(chat ? [{ id: "rename", label: "Rename", icon: <Pencil size={14} />, onSelect: startRename }] : []),
              { id: "instructions", label: `Instructions: ${instructions.find((i) => i.id === instructionId)?.name ?? "None"}`, description: INSTRUCTIONS_HELP, icon: <MessageSquareText size={14} />, onSelect: () => setPickingInstruction(true) },
              { id: "compare", label: "Compare with another model…", description: "Your next message goes to two models, and their answers show side by side.", icon: <Columns2 size={14} />, disabledReason: generating ? "Wait for the answer to finish." : nothingToChatWith ? "Add a model first." : undefined, onSelect: () => setPickingCompare(true) },
              ...(chatId
                ? [
                    { id: "find", label: "Find in chat", icon: <Search size={14} />, separatorBefore: true, onSelect: () => setFinding(true) },
                    { id: "export", label: "Export…", icon: <Download size={14} />, onSelect: () => setExporting(true) },
                    { id: "delete", label: "Delete chat", icon: <Trash2 size={14} />, danger: true, onSelect: () => setConfirmDelete(true) },
                  ]
                : []),
            ]}
          />
        </div>
      </header>

      {switchError ? (
        <div className="px-5 pt-3 md:px-7">
          <ErrorState message={switchError.message} fixLabel="Dismiss" onFix={() => setSwitchError(null)} details={switchError.details} />
        </div>
      ) : null}

      {notice ? (
        <div role="status" className="flex items-center justify-between gap-3 border-b border-stone-850 px-5 py-2 text-[13px] text-text-secondary md:px-7">
          {notice}
          <Button size="sm" variant="ghost" onClick={() => setNotice(null)}>
            Dismiss
          </Button>
        </div>
      ) : null}
      {compareWith ? (
        <div role="status" className="flex flex-wrap items-center justify-between gap-3 border-b border-stone-850 px-5 py-2 text-[13px] text-stone-200 md:px-7">
          <span>
            Your next message goes to {directory.describe(model).name} and {directory.describe(compareWith).name}.
            {directory.describe(compareWith).cloud ? " The second one is paid and sends your message off this PC." : ""}
          </span>
          <Button size="sm" variant="ghost" onClick={() => setCompareWith(null)}>
            Cancel
          </Button>
        </div>
      ) : null}
      {finding && chatId ? <FindBar scope={logArea} version={`${messages.length}:${stream?.text.length ?? 0}`} onClose={() => setFinding(false)} /> : null}

      {chatId && chatQuery.isLoading && !stream ? (
        <p className="m-0 p-7 text-text-secondary">Opening your chat…</p>
      ) : nothingToChatWith ? (
        <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto">
          <EmptyState
            icon={<MessageCircle size={32} aria-hidden="true" />}
            title="Pick a model to start chatting"
            description="Models run on this PC, so nothing leaves it. Choose one on the Models screen. It downloads in the background while you look around."
            action={
              <Link to="/models" className="inline-flex min-h-11 items-center rounded-lg bg-ember-500 px-5 font-semibold text-stone-950 no-underline">
                Choose a model
              </Link>
            }
          />
        </div>
      ) : empty ? (
        <div className="flex min-h-0 flex-1 flex-col items-center justify-center gap-6 overflow-auto">
          <EmptyState
            icon={<MessageCircle size={32} aria-hidden="true" />}
            title="What can I help with?"
            description={
              engineWaiting
                ? "The AI engine is still getting ready (see the bar at the top). Sending waits until it is ready."
                : aiStopped
                  ? "Your AI isn't running yet. It starts when you send your first message."
                  : "Ask a question, or drop in a picture, video or document."
            }
          />
          {composer}
        </div>
      ) : (
        <div ref={logArea} className="flex min-h-0 flex-1 flex-col">
          <MessageList
            chatId={chatId}
            messages={messages}
            model={model}
            stream={stream}
            onRetry={() => void retry()}
            replyError={chat?.replyError ?? null}
            onRetrySaved={() => void retrySaved()}
            onUseLessMemory={() => void lessMemory()}
            retryLabel={aiStopped ? "Start your AI and try again" : "Try again"}
            onEdit={(id, text) => void branchAction("edit", id, text)}
            onRegenerate={(id) => void branchAction("regenerate", id)}
            onSelectBranch={(id) => void showVersion(id)}
            busy={generating}
            focusId={focusId}
            onToolAnswer={(callId, decision) => {
              if (!chatId) return;
              // P42: the screen that allows a Python card runs it (a phone runs it on the phone), and only the
              // code it showed. Its secret goes with the answer, so no other screen runs it instead.
              const card = stream?.tools.find((t) => t.callId === callId);
              const runner = card?.name === "run_python" && decision === "once" ? approveHere(chatId, callId, pythonCodeOf(card.arguments)) : undefined;
              void answerToolCall(chatId, callId, decision, runner).catch((e) => {
                if (runner) forgetApproval(chatId, callId);
                setSwitchError(toShownError(e));
              });
            }}
          />
          {compareColumns ? (
            <div className="max-h-[60%] overflow-auto px-5 pb-3 md:px-7">
              <CompareView
                columns={compareColumns}
                onKeep={comparison?.outcome ? (id) => void keepAnswer(id) : undefined}
                busy={generating}
              />
            </div>
          ) : null}
        </div>
      )}

      {startError ? (
        <div className="mx-auto w-full max-w-[820px] px-5 md:px-7">
          <ErrorState message={startError.message} details={startError.details} fixLabel="Dismiss" onFix={() => setStartError(null)} />
        </div>
      ) : null}
      {attachError ? (
        <div className="mx-auto w-full max-w-[820px] px-5 md:px-7">
          <ErrorState message={attachError.message} fixLabel="Dismiss" onFix={() => setAttachError(null)} />
        </div>
      ) : null}
      {centeredNow ? null : composer}

      <Dialog
        open={ffmpegAsk !== null}
        onClose={() => setFfmpegAsk(null)}
        title="Add video support?"
        description="To look at a video, Onyx Studio needs a free video tool (FFmpeg), an extra download of about 100 MB. It's only needed once."
        footer={
          <>
            <Button variant="ghost" onClick={() => setFfmpegAsk(null)}>
              Not now
            </Button>
            <Button variant="primary" disabled={ffmpegBusy} onClick={() => void addVideoSupport()}>
              {ffmpegBusy ? "Downloading…" : "Download and attach"}
            </Button>
          </>
        }
      />

      <Dialog
        open={pickingCompare}
        onClose={() => { setPickingCompare(false); setCompareRefused(false); }}
        title="Compare with another model"
        description="Your next message goes to both models, and you see the two answers side by side. Cloud models are paid and send your message off this PC."
        footer={
          <Button variant="ghost" onClick={() => setPickingCompare(false)}>
            Close
          </Button>
        }
      >
        <ModelPicker
          value={compareWith ?? model}
          onChange={(ref) => {
            if (ref.provider !== model.provider || ref.model !== model.model) {
              // Two models on this PC answer at once, so both must be ready on separate graphics cards.
              if (ref.provider === "local" && model.provider === "local" && !bothReadyOnSeparateCards(router.data, model.model, ref.model)) {
                setCompareRefused(true);
                return;
              }
              setCompareRefused(false);
              setCompareWith(ref);
              setPickingCompare(false);
            }
          }}
        />
        {compareRefused ? <p role="alert" className="mt-3 text-sm text-ember-300">{COMPARE_LOCAL_REFUSAL}</p> : null}
      </Dialog>

      <InstructionPicker
        open={pickingInstruction}
        onClose={() => setPickingInstruction(false)}
        instructions={instructions}
        value={instructionId}
        onChange={(id) => void chooseInstruction(id)}
        onManage={() => void navigate("/settings?tab=instructions")}
      />

      <Dialog
        open={exporting}
        onClose={() => setExporting(false)}
        title="Export this chat"
        description="Save the conversation as a file."
        footer={
          <Button variant="ghost" onClick={() => setExporting(false)}>
            Cancel
          </Button>
        }
      >
        <div className="flex flex-col gap-0.5">
          <Button variant="secondary" onClick={() => { setExporting(false); void doExport("markdown"); }}>
            Markdown
          </Button>
          <Button variant="secondary" onClick={() => { setExporting(false); void doExport("pdf"); }}>
            PDF
          </Button>
        </div>
      </Dialog>

      <Dialog
        open={confirmDelete}
        onClose={() => setConfirmDelete(false)}
        title="Delete this chat?"
        description="The conversation is removed from this PC. This can't be undone."
        footer={
          <>
            <Button variant="ghost" onClick={() => setConfirmDelete(false)}>
              Keep it
            </Button>
            <Button variant="danger" disabled={remove.isPending} onClick={() => remove.mutate()}>
              Delete chat
            </Button>
          </>
        }
      >
        {remove.isError ? <ErrorState message={toShownError(remove.error).message} fixLabel="Try again" onFix={() => remove.mutate()} /> : null}
      </Dialog>
    </div>
  );
}

/** 0.9.1: hides or shows pictures in every chat; remembered (the same switch as Settings > General). */
function PicturesToggle() {
  const hidden = usePrefs((s) => s.hidePictures);
  const setHidden = usePrefs((s) => s.setHidePictures);
  const label = hidden ? "Pictures hidden" : "Pictures shown";
  return (
    <button
      type="button"
      aria-pressed={hidden}
      title="Hide or show pictures in every chat (remembered)"
      onClick={() => setHidden(!hidden)}
      className={`inline-flex h-8 shrink-0 cursor-pointer items-center gap-[7px] rounded-lg border-0 px-2.5 text-xs hover:bg-stone-850 ${hidden ? "bg-stone-850 text-stone-50" : "bg-transparent text-stone-200"}`}
    >
      {hidden ? <EyeOff size={15} aria-hidden="true" /> : <Eye size={15} aria-hidden="true" />}
      <span className="max-[480px]:sr-only">{label}</span>
    </button>
  );
}
