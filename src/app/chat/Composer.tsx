import { useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { Camera, FileText, Image as ImageIcon, Paperclip, X } from "lucide-react";
import { isMobile } from "../../lib/api";
import type { ImageModel, Thinking } from "../../lib/api";
import { Button } from "../../components/Button";
import { Menu } from "../../components/Menu";
import { Progress } from "../../components/Progress";
import type { Attachment } from "./attachments";
import { PictureAction } from "./PictureAction";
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
}

const THINKING: Array<{ id: Thinking; label: string }> = [
  { id: "off", label: "Off" },
  { id: "quick", label: "Quick" },
  { id: "deep", label: "Deep" },
];

/** The message box: attach, Thinking picker, and Send (which becomes Stop while an answer is written). */
export function Composer({ initialText, attachments, onAttach, onRemoveAttachment, thinking, onThinking, generating, blocked, onSend, onStop, tools, onMakePicture, makingPicture, modelSlot, loading, onCancelLoad, centered }: ComposerProps) {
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
      <div className="flex flex-col gap-2.5 rounded-[14px] border border-stone-700 bg-stone-900 p-3">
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
              <li key={`${a.name}-${i}`} className="flex items-center gap-2 rounded-lg bg-stone-850 py-1 pl-2.5 pr-1 text-stone-200">
                {a.kind === "image" ? <ImageIcon size={16} aria-hidden="true" /> : <FileText size={16} aria-hidden="true" />}
                <span className="max-w-48 truncate">{a.name}</span>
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
          className="resize-none border-0 bg-transparent text-[15px] leading-normal text-stone-50 outline-none"
        />
        <div className="flex flex-wrap items-center gap-2">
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
            <>
              {/* The phone's camera app takes a photo and hands it back. */}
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
              <Button variant="secondary" iconOnly aria-label="Take a photo" onClick={() => cameraInput.current?.click()}>
                <Camera size={18} aria-hidden="true" />
              </Button>
            </>
          ) : null}
          <Button variant="secondary" iconOnly aria-label={phone ? "Attach a photo or file" : "Attach a file"} onClick={() => fileInput.current?.click()}>
            <Paperclip size={18} aria-hidden="true" />
          </Button>
          {/* P43: speaking instead of typing. The words land in the box for you to read; they are never sent by themselves. */}
          <VoiceButton
            onText={(t) => {
              setText((prev) => (prev.trim() ? `${prev.trimEnd()} ${t}` : t));
              box.current?.focus();
            }}
          />
          {onMakePicture ? <PictureAction description={text} busy={!!makingPicture || generating} onMake={async (prompt, m) => {
            await onMakePicture(prompt, m);
            setText("");
          }} /> : null}
          {modelSlot}
          <Menu
            up
            label={`Thinking: ${THINKING.find((t) => t.id === thinking)?.label}`}
            items={THINKING.map((t) => ({ id: t.id, label: t.label, checked: t.id === thinking, onSelect: () => onThinking(t.id) }))}
          />
          {tools ? (
            <Menu
              up
              label={`Tools: ${tools.on ? "On" : "Off"}`}
              ariaLabel="Tools for this chat"
              items={[
                { id: "on", label: "On: the AI may ask to use your tools", checked: tools.on, onSelect: () => tools.onChange(true) },
                { id: "off", label: "Off", checked: !tools.on, onSelect: () => tools.onChange(false) },
              ]}
            />
          ) : null}
          <span className="flex-1" />
          {generating ? (
            <Button type="submit" variant="primary" aria-label="Stop" className="px-[18px]">
              Stop
            </Button>
          ) : (
            <Button type="submit" variant="primary" aria-label="Send" disabled={!canSend} className="px-[18px]">
              Send
            </Button>
          )}
        </div>
      </div>
    </form>
  );
}
