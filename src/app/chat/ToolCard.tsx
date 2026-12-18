import { useState } from "react";
import { Check, ChevronRight, CircleSlash, Download, FolderOpen, Loader2, TriangleAlert, Wrench, X } from "lucide-react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import { getSandboxFolder, getTransportMode, pickFolder, setSandboxFolder } from "../../lib/api";
import type { ToolDecision, ToolStatus } from "../../lib/api";
import { pythonCodeOf, useRunOutputs } from "../../lib/sandbox/service";
import { Button } from "../../components/Button";
import { cx } from "../../components/cx";

export interface ToolCardProps {
  summary: string;
  name: string;
  /** The arguments as JSON text. */
  args: string;
  status: ToolStatus;
  result?: string | null;
  /** The MCP connection the tool comes from (P34). Missing for the built-in tools. */
  server?: string | null;
  /** The call's id and chat, used by the Python card (folder choice, downloads). */
  callId?: string;
  chatId?: string;
  /** Given while the card is waiting for an answer. */
  onAnswer?: (d: ToolDecision) => void;
}

const WORDS: Record<ToolStatus, string> = {
  asking: "Waiting for you",
  running: "Working…",
  done: "Done",
  declined: "You said no",
  failed: "Didn't run",
};

function Icon({ status }: { status: ToolStatus }) {
  const p = { size: 16, "aria-hidden": true } as const;
  if (status === "done") return <Check {...p} />;
  if (status === "declined") return <CircleSlash {...p} />;
  if (status === "failed") return <TriangleAlert {...p} />;
  if (status === "running") return <Loader2 {...p} className="animate-spin" />;
  return <Wrench {...p} />;
}

/** The folder the code may read in this chat: none unless the person picks one here. It is copied in read-only. */
function PythonFolder({ chatId, canChange }: { chatId: string; canChange: boolean }) {
  const qc = useQueryClient();
  const folder = useQuery({ queryKey: ["sandbox-folder", chatId], queryFn: () => getSandboxFolder(chatId) });
  const [problem, setProblem] = useState<string | null>(null);
  const change = async (path: string | null) => {
    setProblem(null);
    try {
      qc.setQueryData(["sandbox-folder", chatId], await setSandboxFolder(chatId, path));
    } catch (e) {
      setProblem((e as { message?: string })?.message ?? "That folder couldn't be used.");
    }
  };
  const f = folder.data;
  return (
    <div className="flex flex-col gap-1.5 text-[13px] text-text-secondary">
      <span>{f ? `The code can read a copy of “${f.name}” (${f.files} files). It can't change your originals.` : "The code can't see any of your files."}</span>
      {canChange ? (
        <div className="flex flex-wrap gap-2">
          <Button variant="secondary" size="sm" onClick={() => void pickFolder().then((p) => (p ? change(p) : undefined))}>
            <FolderOpen size={14} aria-hidden="true" /> {f ? "Choose a different folder" : "Let it read a folder"}
          </Button>
          {f ? (
            <Button variant="ghost" size="sm" onClick={() => void change(null)}>
              <X size={14} aria-hidden="true" /> Stop sharing the folder
            </Button>
          ) : null}
        </div>
      ) : null}
      {problem ? <span role="alert" className="text-ember-500">{problem}</span> : null}
    </div>
  );
}

function download(name: string, data: Uint8Array) {
  const url = URL.createObjectURL(new Blob([data.slice().buffer]));
  const a = document.createElement("a");
  a.href = url;
  a.download = name.split("/").pop() || "file";
  a.click();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

const HIDDEN = /\p{Cf}/gu;

/** Shows invisible format characters (bidirectional controls, zero-width marks, BOM...) as ⟦U+202E⟧. */
export function revealHidden(code: string): { text: string; hidden: boolean } {
  let hidden = false;
  const text = code.replace(HIDDEN, (c) => {
    hidden = true;
    return `⟦U+${c.codePointAt(0)!.toString(16).toUpperCase().padStart(4, "0")}⟧`;
  });
  return { text, hidden };
}

/** One tool the AI wants to use or used: plain words, the three choices while it waits, details on request. */
export function ToolCard({ summary, name, args, status, result, server, callId, chatId, onAnswer }: ToolCardProps) {
  const [open, setOpen] = useState(false);
  const asking = status === "asking" && !!onAnswer;
  const python = name === "run_python";
  // Code and pictures (paid, each with its own cost) are asked about every time: no "Always allow".
  const askEveryTime = python || name === "make_picture";
  const code = python ? pythonCodeOf(args) : "";
  const shown = revealHidden(code);
  const outputs = useRunOutputs(python ? chatId : undefined, python ? callId : undefined);
  return (
    <div role="group" aria-label={`Tool: ${summary}`} className={cx("flex max-w-[680px] flex-col gap-2.5 rounded-[12px] border bg-stone-900 p-3.5", asking ? "border-ember-500" : "border-stone-800")}>
      <div className="flex flex-wrap items-center gap-2">
        <span className="text-text-secondary">
          <Icon status={status} />
        </span>
        <span className="min-w-0 flex-1 break-words font-semibold text-stone-50">{asking ? `The AI wants to: ${summary}` : summary}</span>
        <span className="text-xs text-text-secondary" aria-live="polite">
          {WORDS[status]}
        </span>
      </div>
      {python && shown.hidden ? (
        <p role="alert" className="m-0 text-[13px] font-semibold text-ember-500">This code contains hidden characters that can make it look different from what runs.</p>
      ) : null}
      {python && code ? (
        <pre aria-label="The Python code" className="m-0 max-h-72 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-stone-950 p-2.5 text-[13px] text-stone-200">{shown.text}</pre>
      ) : null}
      {python && asking && chatId ? <PythonFolder chatId={chatId} canChange={getTransportMode() === "local"} /> : null}
      {python && outputs?.images.map((im) => <img key={im.url} src={im.url} alt="A picture the code drew" className="max-w-full rounded-lg bg-stone-950" />)}
      {python && outputs?.files.length ? (
        <div className="flex flex-wrap gap-2">
          {outputs.files.map((f) => (
            <Button key={f.name} variant="secondary" size="sm" onClick={() => download(f.name, f.data)}>
              <Download size={14} aria-hidden="true" /> Download {f.name}
            </Button>
          ))}
        </div>
      ) : null}
      {server ? <span className="text-[13px] text-text-secondary">From the connection “{server}”, a program or service you added.</span> : null}
      {asking ? (
        <div className="flex flex-wrap gap-2">
          <Button variant="primary" onClick={() => onAnswer?.("once")}>
            Allow once
          </Button>
          {askEveryTime ? null : (
            <Button variant="secondary" onClick={() => onAnswer?.("always")}>
              Always allow for this chat
            </Button>
          )}
          <Button variant="ghost" onClick={() => onAnswer?.("deny")}>
            Don’t allow
          </Button>
        </div>
      ) : null}
      <button type="button" aria-expanded={open} onClick={() => setOpen(!open)} className="inline-flex min-h-8 cursor-pointer items-center gap-1.5 self-start border-0 bg-transparent p-0 text-[13px] text-text-secondary">
        <ChevronRight size={12} aria-hidden="true" className={cx("transition-transform", open && "rotate-90")} />
        Show details
      </button>
      {open ? (
        <div className="flex flex-col gap-2 text-[13px] text-text-secondary">
          <span>Tool: {name}</span>
          <pre className="m-0 whitespace-pre-wrap break-words rounded-lg bg-stone-950 p-2.5 text-stone-200">{args || "{}"}</pre>
          {result ? <pre className="m-0 max-h-60 overflow-auto whitespace-pre-wrap break-words rounded-lg bg-stone-950 p-2.5 text-stone-200">{result}</pre> : null}
        </div>
      ) : null}
    </div>
  );
}
