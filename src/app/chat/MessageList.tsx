import { useEffect, useRef, useState } from "react";
import { ChevronRight, FileText, Image as ImageIcon } from "lucide-react";
import type { Message, ModelRef, Part } from "../../lib/api";
import { Badge } from "../../components/Badge";
import { ErrorState } from "../../components/ErrorState";
import { cx } from "../../components/cx";
import { useModelDirectory } from "../../components/useModelDirectory";
import { Markdown } from "./Markdown";
import { findSwitchPoints } from "./switches";
import { useStreamStore, type Stream } from "./streamStore";

export interface MessageListProps {
  messages: Message[];
  /** The chat's current model (for the "Switched to" divider after a change). */
  model: ModelRef | null;
  /** The answer being written, if any. */
  stream?: Stream | null;
  /** Called by the error box's one fix button. */
  onRetry?: () => void;
  retryLabel?: string;
}

function Attachment({ part }: { part: Part }) {
  if (part.kind === "text") return null;
  const Icon = part.kind === "image" ? ImageIcon : FileText;
  const name = part.kind === "image" ? part.file : part.name;
  return (
    <div className="flex items-center gap-2.5 rounded-[10px] bg-stone-850 px-3 py-2 text-stone-200">
      <Icon size={18} aria-hidden="true" />
      {name}
    </div>
  );
}

function UserBubble({ text, files }: { text: string; files: Array<{ name: string; kind: "image" | "document" }> }) {
  return (
    <div className="flex max-w-[520px] flex-col items-end gap-2 self-end">
      {files.map((f) => (
        <Attachment key={f.name} part={f.kind === "image" ? { kind: "image", file: f.name, mime: "" } : { kind: "document", file: f.name, name: f.name, mime: "" }} />
      ))}
      {text ? <p className="m-0 whitespace-pre-wrap rounded-[14px_14px_4px_14px] bg-stone-800 px-4 py-3 leading-[1.55] text-stone-50">{text}</p> : null}
    </div>
  );
}

/** Saved thinking time as whole seconds for "Thought for N seconds" (at least 1), or null when unknown. */
export function thoughtSeconds(ms: number | null | undefined): number | null {
  return ms === null || ms === undefined || ms < 0 ? null : Math.max(1, Math.round(ms / 1000));
}

function Reasoning({ text, secs, live }: { text: string; secs: number | null; live: boolean }) {
  const [open, setOpen] = useState(false);
  const label = live ? "Thinking…" : secs ? `Thought for ${secs} ${secs === 1 ? "second" : "seconds"}` : "Thought process";
  return (
    <div className="flex flex-col gap-2">
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
        className="inline-flex min-h-8 cursor-pointer items-center gap-1.5 self-start rounded-full border border-stone-800 bg-transparent px-2.5 text-[13px] text-text-secondary"
      >
        <ChevronRight size={12} aria-hidden="true" className={cx("transition-transform", open && "rotate-90")} />
        {label}
      </button>
      {open ? <p className="m-0 whitespace-pre-wrap border-l-2 border-stone-700 pl-3 text-[13px] leading-relaxed text-text-secondary">{text}</p> : null}
    </div>
  );
}

function ModelLine({ model, stats, writing }: { model: ModelRef | null; stats?: Message["stats"]; writing?: boolean }) {
  const { describe } = useModelDirectory();
  if (!model) return null;
  const d = describe(model);
  const bits = [d.name, d.cloud ? d.where : "on this PC"];
  if (writing) bits.push("writing…");
  else if (stats) bits.push(`${Math.round(stats.tokS)} tokens/s`);
  return (
    <span className="flex flex-wrap items-center gap-2 text-xs text-text-secondary">
      {bits.join(" · ")}
      {d.cloud ? <Badge>Paid · leaves this PC</Badge> : null}
    </span>
  );
}

function SwitchDivider({ model }: { model: ModelRef }) {
  const { describe } = useModelDirectory();
  const d = describe(model);
  return (
    <div role="separator" aria-label={`Switched to ${d.name}`} className="flex items-center gap-3 text-xs text-text-secondary">
      <span className="h-px flex-1 bg-stone-800" />
      Switched to {d.name}
      <span className="h-px flex-1 bg-stone-800" />
    </div>
  );
}

function AssistantMessage({ message }: { message: Message }) {
  const sessionSecs = useStreamStore((s) => s.thoughtSecs[message.id] ?? null);
  // The saved time wins (it survives restarts and model switches); the session value covers the moment before the chat reloads.
  const secs = thoughtSeconds(message.reasoningMs) ?? sessionSecs;
  const text = message.parts.map((p) => (p.kind === "text" ? p.text : "")).join("");
  return (
    <div className="flex max-w-[680px] flex-col gap-2.5">
      {message.reasoning ? <Reasoning text={message.reasoning} secs={secs} live={false} /> : null}
      <Markdown text={text} />
      <ModelLine model={message.model} stats={message.stats} />
    </div>
  );
}

/** The conversation: messages, the "Switched to …" dividers, and the answer being written. */
export function MessageList({ messages, model, stream, onRetry, retryLabel = "Try again" }: MessageListProps) {
  const { before, trailing } = findSwitchPoints(messages, model);
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  const last = messages[messages.length - 1];
  const showPending = !!stream && !(last && last.role === "user" && last.parts.some((p) => p.kind === "text" && p.text === stream.user.text) && stream.user.text !== "");
  const textLen = stream?.text.length ?? 0;
  const reasoningLen = stream?.reasoning.length ?? 0;
  useEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [messages.length, textLen, reasoningLen, stream?.error]);

  return (
    <div
      ref={scroller}
      onScroll={(e) => {
        const el = e.currentTarget;
        stick.current = el.scrollHeight - el.scrollTop - el.clientHeight < 80;
      }}
      className="flex min-h-0 flex-1 flex-col overflow-auto"
    >
      <div role="log" aria-label="Conversation" aria-live="polite" className="mx-auto flex w-full max-w-[820px] flex-col gap-6 p-5 md:p-7">
        {messages.map((m) => (
          <div key={m.id} className="contents">
            {before.has(m.id) ? <SwitchDivider model={before.get(m.id)!} /> : null}
            {m.role === "user" ? (
              <UserBubble
                text={m.parts.map((p) => (p.kind === "text" ? p.text : "")).join("")}
                files={m.parts.flatMap((p): Array<{ name: string; kind: "image" | "document" }> => (p.kind === "image" ? [{ name: p.file, kind: "image" }] : p.kind === "document" ? [{ name: p.name, kind: "document" }] : []))}
              />
            ) : (
              <AssistantMessage message={m} />
            )}
          </div>
        ))}
        {trailing && !stream ? <SwitchDivider model={trailing} /> : null}
        {stream ? (
          <>
            {showPending ? <UserBubble text={stream.user.text} files={stream.user.files} /> : null}
            <div className="flex max-w-[680px] flex-col gap-2.5">
              {stream.reasoning ? <Reasoning text={stream.reasoning} secs={stream.thoughtSecs} live={stream.text === "" && !stream.error} /> : null}
              {stream.text ? <Markdown text={stream.text} streaming={!stream.done} /> : null}
              {!stream.error && !stream.text && !stream.reasoning ? <span className="text-text-secondary">Getting started…</span> : null}
              {stream.error ? (
                <ErrorState message={stream.error.message} fixLabel={onRetry ? retryLabel : undefined} onFix={onRetry} details={stream.error.details} />
              ) : (
                <ModelLine model={model} writing />
              )}
            </div>
          </>
        ) : null}
      </div>
    </div>
  );
}
