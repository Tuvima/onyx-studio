import { useEffect, useRef, useState, type ReactNode } from "react";
import { ChevronLeft, ChevronRight, FileText, Image as ImageIcon, Pencil, RefreshCw, Square, Volume2 } from "lucide-react";
import { EngineErrorCard, isEngineError } from "./EngineErrorCard";
import type { Message, ModelRef, Part, ReplyError, ToolDecision, ToolStatus } from "../../lib/api";
import { Badge } from "../../components/Badge";
import { Button } from "../../components/Button";
import { ErrorState } from "../../components/ErrorState";
import { cx } from "../../components/cx";
import { useModelDirectory } from "../../components/useModelDirectory";
import { Markdown } from "./Markdown";
import { ToolCard } from "./ToolCard";
import { findSwitchPoints } from "./switches";
import { useStreamStore, type Stream } from "./streamStore";
import { Picture } from "./Picture";
import { PictureThumb, SentPicture, pictureName } from "./Thumbnail";
import { canReadAloud, onSpeaking, speak, speakingId, stopSpeaking } from "../../lib/voice/readAloud";

export interface MessageListProps {
  messages: Message[];
  /** The chat's current model (for the "Switched to" divider after a change). */
  model: ModelRef | null;
  /** The answer being written, if any. */
  stream?: Stream | null;
  /** Called by the error box's one fix button. */
  onRetry?: () => void;
  retryLabel?: string;
  /** Why the last reply didn't arrive, as saved in the chat (shown under that message when nothing is being written). */
  replyError?: ReplyError | null;
  /** The saved error's "Try again": answers the unanswered message again. */
  onRetrySaved?: () => void;
  /** The saved error's "Use less memory": Standard length and Save memory, then the AI restarts. */
  onUseLessMemory?: () => void;
  /** Save an edited message of yours as a new branch and write the answer again. */
  onEdit?: (messageId: string, text: string) => void;
  /** Write another answer to the same question. */
  onRegenerate?: (messageId: string) => void;
  /** Show another version of a message (the id of the version to show). */
  onSelectBranch?: (messageId: string) => void;
  /** An answer is being written: editing and regenerating wait. */
  busy?: boolean;
  /** A message to scroll to and mark (opened from search). */
  focusId?: string | null;
  /** The person's choice on a tool card that is waiting. */
  onToolAnswer?: (callId: string, decision: ToolDecision) => void;
  /** The open chat: pictures kept with it are shown, and the Python card needs it for its folder choice. */
  chatId?: string;
}

type ResultPart = Extract<Part, { kind: "tool-result" }>;

/** What each tool call came to, found on the `tool` messages that follow it. */
export function toolResults(messages: Message[]): Map<string, ResultPart> {
  const out = new Map<string, ResultPart>();
  for (const m of messages) for (const p of m.parts) if (p.kind === "tool-result") out.set(p.callId, p);
  return out;
}

/** Pictures a tool handed back (they sit after that call's result on the `tool` message), by call id. */
export function toolPictures(messages: Message[]): Map<string, string[]> {
  const out = new Map<string, string[]>();
  for (const m of messages) {
    let call: string | null = null;
    for (const p of m.parts) {
      if (p.kind === "tool-result") call = p.callId;
      else if (p.kind === "image" && call) out.set(call, [...(out.get(call) ?? []), p.file]);
    }
  }
  return out;
}

/** A speaker button under a reply: reads it aloud with the system's voice, or stops. */
function ReadAloudButton({ id, text }: { id: string; text: string }) {
  const [now, setNow] = useState<string | null>(speakingId());
  useEffect(() => onSpeaking(setNow), []);
  if (!canReadAloud() || !text.trim()) return null;
  const reading = now === id;
  return (
    <Button
      variant="ghost"
      size="sm"
      iconOnly
      className="size-8 border-0"
      aria-label={reading ? "Stop reading aloud" : "Read this reply aloud"}
      aria-pressed={reading}
      onClick={() => (reading ? stopSpeaking() : speak(id, text))}
    >
      {reading ? <Square size={14} aria-hidden="true" /> : <Volume2 size={14} aria-hidden="true" />}
    </Button>
  );
}

function savedStatus(r: ResultPart | undefined): ToolStatus {
  return r?.status === "done" ? "done" : r?.status === "declined" ? "declined" : r ? "failed" : "failed";
}

/** "‹ 2 of 3 ›" on a message that has other versions. */
export function BranchNav({ message, onSelect, busy }: { message: Message; onSelect?: (id: string) => void; busy?: boolean }) {
  const sibs = message.siblings ?? [];
  if (sibs.length < 2) return null;
  const at = Math.max(0, sibs.indexOf(message.id));
  const go = (to: number) => onSelect?.(sibs[to]);
  return (
    <div role="group" aria-label="Versions of this message" className="flex items-center gap-1 text-xs text-text-secondary">
      <Button variant="ghost" size="sm" iconOnly className="size-8 border-0" aria-label="Previous version" disabled={busy || at === 0} onClick={() => go(at - 1)}>
        <ChevronLeft size={16} aria-hidden="true" />
      </Button>
      <span aria-live="polite">
        {at + 1} of {sibs.length}
      </span>
      <Button variant="ghost" size="sm" iconOnly className="size-8 border-0" aria-label="Next version" disabled={busy || at === sibs.length - 1} onClick={() => go(at + 1)}>
        <ChevronRight size={16} aria-hidden="true" />
      </Button>
    </div>
  );
}

function EditBox({ initial, busy, onSave, onCancel }: { initial: string; busy?: boolean; onSave: (text: string) => void; onCancel: () => void }) {
  const [text, setText] = useState(initial);
  return (
    <div className="flex w-full max-w-[520px] flex-col gap-2 self-end">
      <textarea
        aria-label="Edit your message"
        autoFocus
        rows={3}
        value={text}
        onChange={(e) => setText(e.target.value)}
        className="w-full resize-y rounded-[14px] border border-stone-700 bg-stone-900 px-4 py-3 leading-[1.55] text-stone-50"
      />
      <div className="flex justify-end gap-2">
        <Button variant="ghost" onClick={onCancel}>
          Cancel
        </Button>
        <Button variant="primary" disabled={busy || text.trim() === ""} onClick={() => onSave(text)}>
          Save and resend
        </Button>
      </div>
    </div>
  );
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

type BubbleFile = { name: string; kind: "image" | "document"; preview?: string };

function UserBubble({ text, files, id, chatId }: { text: string; files: BubbleFile[]; id?: string; chatId?: string }) {
  const pictures = files.filter((f) => f.kind === "image" && (f.preview || chatId));
  const others = files.filter((f) => !pictures.includes(f));
  return (
    <div data-message-id={id} className="flex max-w-[520px] flex-col items-end gap-2 self-end">
      {pictures.length > 0 ? (
        <div className="flex flex-wrap justify-end gap-1.5">
          {pictures.map((f, i) => (f.preview ? <PictureThumb key={`${f.name}-${i}`} src={f.preview} name={pictureName(f.name)} /> : <SentPicture key={f.name} chatId={chatId!} file={f.name} />))}
        </div>
      ) : null}
      {others.map((f) => (
        <Attachment key={f.name} part={f.kind === "image" ? { kind: "image", file: pictureName(f.name), mime: "" } : { kind: "document", file: f.name, name: f.name, mime: "" }} />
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

function AssistantMessage({ message, actions, results, live, chatId, pictures }: { message: Message; actions?: ReactNode; results?: Map<string, ResultPart>; live?: Set<string>; chatId?: string; pictures?: Map<string, string[]> }) {
  const sessionSecs = useStreamStore((s) => s.thoughtSecs[message.id] ?? null);
  // The saved time wins (it survives restarts and model switches); the session value covers the moment before the chat reloads.
  const secs = thoughtSeconds(message.reasoningMs) ?? sessionSecs;
  const text = message.parts.map((p) => (p.kind === "text" ? p.text : "")).join("");
  return (
    <div data-message-id={message.id} className="flex max-w-[680px] flex-col gap-2.5">
      {message.reasoning ? <Reasoning text={message.reasoning} secs={secs} live={false} /> : null}
      {text.trim() ? <Markdown text={text} /> : null}
      {message.parts.map((p) =>
        p.kind === "tool-call" && !live?.has(p.id) ? (
          <div key={p.id} className="flex flex-col gap-2">
            <ToolCard summary={p.summary} name={p.name} args={p.arguments} status={savedStatus(results?.get(p.id))} result={results?.get(p.id)?.content} />
            {chatId ? (pictures?.get(p.id) ?? []).map((f) => <Picture key={f} chatId={chatId} file={f} />) : null}
          </div>
        ) : null,
      )}
      {chatId ? message.parts.map((p) => (p.kind === "image" ? <Picture key={p.file} chatId={chatId} file={p.file} /> : null)) : null}
      <ModelLine model={message.model} stats={message.stats} />
      {message.note ? <p className="m-0 text-xs text-text-secondary">{message.note}</p> : null}
      {actions}
    </div>
  );
}

/** The conversation: messages, the "Switched to …" dividers, and the answer being written. */
export function MessageList({ messages, model, stream, onRetry, retryLabel = "Try again", replyError, onRetrySaved, onUseLessMemory, onEdit, onRegenerate, onSelectBranch, busy, focusId, onToolAnswer, chatId }: MessageListProps) {
  const { before, trailing } = findSwitchPoints(messages, model);
  const results = toolResults(messages);
  const pictures = toolPictures(messages);
  // Cards the live reply already shows (for example ones that are waiting) aren't shown a second time from the saved message.
  const live = new Set((stream?.tools ?? []).map((t) => t.callId));
  const [editing, setEditing] = useState<string | null>(null);
  const scroller = useRef<HTMLDivElement>(null);
  const stick = useRef(true);

  const last = messages[messages.length - 1];
  const showPending = !!stream && (stream.user.text !== "" || stream.user.files.length > 0) && !(last && last.role === "user" && last.parts.some((p) => p.kind === "text" && p.text === stream.user.text) && stream.user.text !== "");
  const textLen = stream?.text.length ?? 0;
  const reasoningLen = stream?.reasoning.length ?? 0;
  useEffect(() => {
    const el = scroller.current;
    if (el && stick.current) el.scrollTop = el.scrollHeight;
  }, [messages.length, textLen, reasoningLen, stream?.error]);

  // Opened from search: show that message and mark it for a moment.
  useEffect(() => {
    if (!focusId) return;
    const el = Array.from(scroller.current?.querySelectorAll<HTMLElement>("[data-message-id]") ?? []).find((n) => n.dataset.messageId === focusId);
    if (!el) return;
    stick.current = false;
    el.scrollIntoView?.({ block: "center" });
    el.classList.add("ring-2", "ring-ember-500", "rounded-lg");
    const t = setTimeout(() => el.classList.remove("ring-2", "ring-ember-500", "rounded-lg"), 2500);
    return () => clearTimeout(t);
  }, [focusId, messages]);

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
        {messages.filter((m) => m.role !== "tool").map((m) => (
          <div key={m.id} className="contents">
            {before.has(m.id) ? <SwitchDivider model={before.get(m.id)!} /> : null}
            {m.role === "user" ? (
              editing === m.id ? (
                <EditBox
                  initial={m.parts.map((p) => (p.kind === "text" ? p.text : "")).join("")}
                  busy={busy}
                  onCancel={() => setEditing(null)}
                  onSave={(text) => {
                    setEditing(null);
                    onEdit?.(m.id, text);
                  }}
                />
              ) : (
                <div data-message-row={m.id} className="flex flex-col items-end gap-1 self-end">
                  <UserBubble
                    id={m.id}
                    chatId={chatId}
                    text={m.parts.map((p) => (p.kind === "text" ? p.text : "")).join("")}
                    files={m.parts.flatMap((p): Array<{ name: string; kind: "image" | "document" }> => (p.kind === "image" ? [{ name: p.file, kind: "image" }] : p.kind === "document" ? [{ name: p.name, kind: "document" }] : []))}
                  />
                  <div className="flex items-center gap-1">
                    <BranchNav message={m} onSelect={onSelectBranch} busy={busy} />
                    {onEdit ? (
                      <Button variant="ghost" size="sm" iconOnly className="size-8 border-0" aria-label="Edit message" disabled={busy} onClick={() => setEditing(m.id)}>
                        <Pencil size={14} aria-hidden="true" />
                      </Button>
                    ) : null}
                  </div>
                </div>
              )
            ) : (
              <AssistantMessage
                message={m}
                results={results}
                live={live}
                chatId={chatId}
                pictures={pictures}
                actions={
                  <div className="flex items-center gap-1">
                    <BranchNav message={m} onSelect={onSelectBranch} busy={busy} />
                    <ReadAloudButton id={m.id} text={m.parts.map((p) => (p.kind === "text" ? p.text : "")).join("")} />
                    {onRegenerate && m.role === "assistant" && !m.parts.some((p) => p.kind === "tool-call") ? (
                      <Button variant="ghost" size="sm" iconOnly className="size-8 border-0" aria-label="Write this answer again" disabled={busy} onClick={() => onRegenerate(m.id)}>
                        <RefreshCw size={14} aria-hidden="true" />
                      </Button>
                    ) : null}
                  </div>
                }
              />
            )}
          </div>
        ))}
        {trailing && !stream ? <SwitchDivider model={trailing} /> : null}
        {!stream && replyError && replyError.afterMessageId === last?.id ? (
          <div className="flex max-w-[680px] flex-col gap-2" data-testid="saved-reply-error">
            {isEngineError(replyError.code, replyError.details) || replyError.kind === "ram-low" ? (
              <EngineErrorCard
                saved
                message={replyError.message}
                fix={replyError.fix}
                code={replyError.code}
                engineText={replyError.details}
                programs={replyError.programs}
                onRetry={onRetrySaved}
                extraLabel={replyError.kind === "ram-low" && onUseLessMemory ? "Use less memory" : undefined}
                onExtra={onUseLessMemory}
              />
            ) : (
              <ErrorState message={replyError.message} fixLabel={onRetrySaved ? "Try again" : undefined} onFix={onRetrySaved} />
            )}
          </div>
        ) : null}
        {stream ? (
          <>
            {showPending ? <UserBubble text={stream.user.text} files={stream.user.files} /> : null}
            {stream.sides ? null : <div className="flex max-w-[680px] flex-col gap-2.5">
              {stream.reasoning ? <Reasoning text={stream.reasoning} secs={stream.thoughtSecs} live={stream.text === "" && !stream.error} /> : null}
              {stream.text ? <Markdown text={stream.text} streaming={!stream.done} /> : null}
              {stream.tools.map((t) => (
                <ToolCard key={t.callId} summary={t.summary} name={t.name} args={t.arguments} status={t.status} result={t.result} server={t.server} callId={t.callId} chatId={chatId} onAnswer={t.status === "asking" && onToolAnswer ? (d) => onToolAnswer(t.callId, d) : undefined} />
              ))}
              {!stream.error && !stream.text && !stream.reasoning && stream.tools.length === 0 ? <span className="text-text-secondary">Getting started…</span> : null}
              {stream.error && isEngineError(stream.error.code, stream.error.engineText) ? (
                <EngineErrorCard message={stream.error.message} fix={stream.error.fix} code={stream.error.code} engineText={stream.error.engineText} programs={stream.error.programs} retryLabel={retryLabel} onRetry={onRetry} />
              ) : stream.error ? (
                <ErrorState message={stream.error.message} fixLabel={onRetry ? retryLabel : undefined} onFix={onRetry} details={stream.error.details} />
              ) : (
                <ModelLine model={model} writing />
              )}
            </div>}
          </>
        ) : null}
      </div>
    </div>
  );
}
