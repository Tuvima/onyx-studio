import { useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { ArrowUp, Camera, FileText, Lightbulb, Paperclip, Plus, Square, Upload, Wrench, X } from "lucide-react";
import { isMobile } from "../../lib/api";
import type { ImageModel, Thinking } from "../../lib/api";
import { Button } from "../../components/Button";
import { Menu } from "../../components/Menu";
import { Progress } from "../../components/Progress";
import { cx } from "../../components/cx";
import type { Attachment } from "./attachments";
import { PictureAction } from "./PictureAction";
import { ChipThumb } from "./Thumbnail";
import { VoiceButton } from "./VoiceButton";

export interface ComposerProps {
  /** Text to start with, e.g. a suggested first message from setup. */
  initialText?: string;
  attachments: Attachment[];
  onAttach: (files: File[]) => void;
  onRemoveAttachment: (index: number) => void;
  thinking: Thinking;
  onThinking: (t: Thinking) => void;
  generating: boolean;
  /** True while a model is loading, so sending would fail. */
  blocked?: boolean;
  onSend: (text: string) => void;
  onStop: () => void;
  /** Shown only when at least one tool is turned on in Settings > Tools (on the PC that runs the AI). */
  tools?: { on: boolean; onChange: (on: boolean) => void };
  /** P44: makes a picture from the typed description (shown only when a connected cloud provider makes pictures). */
  onMakePicture?: (prompt: string, model: ImageModel) => Promise<void>;
  /** True while a picture is being made. */
  makingPicture?: boolean;
  /** The model pill inside the box (next to attach, Thinking and Tools). */
  modelSlot?: React.ReactNode;
  /** A model is loading: a slim bar above the text, while the box stays usable. */
  loading?: { name: string; percent: number | null } | null;
  /** Cancel on the loading bar: stops the load and goes back to the model that was running before. */
  onCancelLoad?: () => void;
  /** The box sits in the middle of an empty new chat instead of at the bottom. */
  centered?: boolean;
  /** Files are being dragged over the chat: the box shows where to drop them. */
  dragging?: boolean;
}

const THINKING: Array<{ id: Thinking; label: string }> = [
  { id: "off", label: "Off" },
  { id: "quick", label: "Quick" },
  { id: "deep", label: "Deep" },
];

/** The message box: attach, Thinking picker, and Send (which becomes Stop while an answer is written). */
export function Composer({ initialText, attachments, onAttach, onRemoveAttachment, thinking, onThinking, generating, blocked, onSend, onStop, tools, onMakePicture, makingPicture, modelSlot, loading, onCancelLoad, centered, dragging }: ComposerProps) {
  const [text, setText] = useState(initialText ?? "");
  const fileInput = useRef<HTMLInputElement>(null);
  const cameraInput = useRef<HTMLInputElement>(null);
  const phone = isMobile();
  const box = useRef<HTMLTextAreaElement>(null);
  const canSend = !blocked && (text.trim() !== "" || attachments.length > 0);

  function submit(e?: FormEvent) {
    e?.preventDefault();
    if (generating) return onStop();
    if (!canSend) return;
    onSend(text.trim());
    setText("");
  }
  function onKeyDown(e: KeyboardEvent<HTMLTextAreaElement>) {
    if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
      e.preventDefault();
      if (!generating) submit();
    }
  }

  return (
    <form onSubmit={submit} className={centered ? "mx-auto w-full max-w-[820px] px-5 md:px-7" : phone ? "mx-auto w-full max-w-[820px] px-3 pb-3 pt-2" : "mx-auto w-full max-w-[820px] px-5 pb-5 pt-3 md:px-7 md:pb-6"}>
      <div data-testid="composer-box" data-dragging={dragging ? "true" : undefined} className={cx("flex flex-col gap-2.5 rounded-2xl px-3 py-2.5", dragging ? "border-2 border-dashed border-ember-500 bg-ember-500/5" : "border border-stone-800 bg-stone-900")}>
        {dragging ? (
          <div role="status" className="flex min-h-11 items-center justify-center gap-2 rounded-[10px] text-[13px] font-medium text-ember-400">
            <Upload size={16} aria-hidden="true" />
            Drop pictures or files to attach them
          </div>
        ) : null}
        {loading ? (
          <div role="status" className="flex items-center gap-2.5 text-xs text-text-secondary">
            <span>Loading {loading.name}… you can type meanwhile</span>
            <Progress className="h-[3px] flex-1" label={`Loading ${loading.name}`} value={loading.percent} />
            {loading.percent != null ? <span className="tabular-nums text-ember-300">{loading.percent}%</span> : null}
            {onCancelLoad ? (
              <button type="button" onClick={onCancelLoad} aria-label={`Cancel loading ${loading.name}`} className="-my-1 inline-flex h-7 shrink-0 cursor-pointer items-center rounded-md border border-stone-700 bg-transparent px-2 text-xs text-stone-200 hover:bg-stone-850">
                Cancel
              </button>
            ) : null}
          </div>
        ) : null}
        {attachments.length > 0 ? (
          <ul className="m-0 flex list-none flex-wrap gap-2 p-0">
            {attachments.map((a, i) => (
              <li key={`${a.name}-${i}`} className={cx("flex items-center gap-2 rounded-[9px] border border-stone-800 bg-stone-950 py-1 pr-1 text-stone-200", a.kind === "image" ? "pl-1" : "pl-2.5")}>
                {a.kind === "image" ? <ChipThumb src={`data:${a.mime};base64,${a.data}`} /> : <FileText size={16} aria-hidden="true" />}
                <span className="max-w-48 truncate text-xs">{a.name}</span>
                <Button variant="secondary" size="sm" iconOnly className="size-7 min-h-0 bg-transparent" aria-label={`Remove ${a.name}`} onClick={() => onRemoveAttachment(i)}>
                  <X size={14} aria-hidden="true" />
                </Button>
              </li>
            ))}
          </ul>
        ) : null}
        <label htmlFor="message" className="sr-only">
          Message
        </label>
        <textarea
          id="message"
          ref={box}
          rows={2}
          value={text}
          onChange={(e) => setText(e.target.value)}
          onKeyDown={onKeyDown}
          placeholder={phone ? "Message" : "Ask anything, or drop in a picture, video or document"}
          className="resize-none border-0 bg-transparent text-[13px] leading-normal text-stone-50 outline-none"
        />
        <div className="flex flex-wrap items-center gap-1.5">
          <input
            ref={fileInput}
            type="file"
            multiple
            hidden
            data-testid="file-input"
            onChange={(e) => {
              onAttach(Array.from(e.target.files ?? []));
              e.target.value = "";
            }}
          />
          {phone ? (
            <input
              ref={cameraInput}
              type="file"
              accept="image/*"
              capture="environment"
              hidden
              data-testid="camera-input"
              onChange={(e) => {
                onAttach(Array.from(e.target.files ?? []));
                e.target.value = "";
              }}
            />
          ) : null}
          <Menu
            up
            ariaLabel="Add files or tools"
            label={<Plus size={16} aria-hidden="true" />}
            triggerClassName={cx("rounded-full border border-stone-700 bg-transparent px-0 text-stone-200 hover:bg-stone-850", phone ? "size-11" : "size-8")}
            menuClassName="w-72 max-w-[calc(100vw-2rem)]"
            items={[
              { id: "attach", label: phone ? "Attach a photo or file" : "Attach a file", icon: <Paperclip size={14} />, onSelect: () => fileInput.current?.click() },
              ...(phone ? [{ id: "camera", label: "Take a photo", icon: <Camera size={14} />, onSelect: () => cameraInput.current?.click() }] : []),
              ...(tools
                ? [{ id: "tools", label: tools.on ? "Tools: on" : "Tools: off", description: tools.on ? "The AI may ask to use your tools. Choose to turn them off for this chat." : "Let the AI ask to use your tools in this chat.", icon: <Wrench size={14} />, separatorBefore: true, onSelect: () => tools.onChange(!tools.on) }]
                : []),
            ]}
          />
          <Menu
            up
            ariaLabel={`Thinking: ${THINKING.find((t) => t.id === thinking)?.label}`}
            label={
              <>
                <Lightbulb size={15} aria-hidden="true" />
                <span className="text-xs">{THINKING.find((t) => t.id === thinking)?.label}</span>
              </>
            }
            triggerClassName={cx("gap-1.5 border-0 bg-transparent px-2.5 text-text-secondary hover:bg-stone-850 hover:text-stone-50", phone ? "min-h-11" : "min-h-8")}
            items={THINKING.map((t) => ({ id: t.id, label: t.label, checked: t.id === thinking, onSelect: () => onThinking(t.id) }))}
          />
          {onMakePicture ? <PictureAction description={text} busy={!!makingPicture || generating} onMake={async (prompt, m) => {
            await onMakePicture(prompt, m);
            setText("");
          }} /> : null}
          <span className="flex-1" />
          {modelSlot}
          {/* P43: speaking instead of typing. The words land in the box for you to read; they are never sent by themselves. */}
          <VoiceButton
            onText={(t) => {
              setText((prev) => (prev.trim() ? `${prev.trimEnd()} ${t}` : t));
              box.current?.focus();
            }}
          />
          {generating ? (
            <button type="submit" aria-label="Stop" className={cx("inline-flex cursor-pointer items-center justify-center rounded-full border-0 bg-ember-500 text-stone-950 hover:bg-ember-400", phone ? "size-11" : "size-8")}>
              <Square size={13} fill="currentColor" aria-hidden="true" />
            </button>
          ) : (
            <button type="submit" aria-label="Send" disabled={!canSend} className={cx("inline-flex items-center justify-center rounded-full border-0 transition-colors", phone ? "size-11" : "size-8", canSend ? "cursor-pointer bg-ember-500 text-stone-950 hover:bg-ember-400" : "cursor-not-allowed bg-stone-800 text-stone-600")}>
              <ArrowUp size={16} strokeWidth={2.2} aria-hidden="true" />
            </button>
          )}
        </div>
      </div>
    </form>
  );
}
