import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { EyeOff, Image as ImageIcon } from "lucide-react";
import { readAttachment } from "../../lib/api";
import { Dialog } from "../../components/Dialog";
import { cx } from "../../components/cx";
import { usePrefs } from "./prefs";

/**
 * The name a person gave a picture, from its stored path: `attachments/<chat id>/ab12cd34-0-lake.jpg` → `lake.jpg`.
 * The app adds a short code and a number in front so two files with the same name never clash.
 */
export function pictureName(file: string): string {
  const base = file.slice(file.lastIndexOf("/") + 1);
  return base.replace(/^[0-9A-Za-z]{8}-\d+-/, "") || base;
}

/**
 * One picture as a 180×120 thumbnail. Clicking it opens the picture full size. When "Pictures hidden" is on,
 * it is blurred with a Show button; Show reveals only this picture until the chat is closed.
 */
export function PictureThumb({ src, name }: { src: string | null; name: string }) {
  const hidden = usePrefs((s) => s.hidePictures);
  const [revealed, setRevealed] = useState(false);
  const [open, setOpen] = useState(false);
  const blurred = hidden && !revealed;
  const frame = "relative block h-[120px] w-[180px] max-w-full shrink-0 overflow-hidden rounded-[10px] border border-stone-700 bg-stone-900 p-0";

  if (!src) {
    return (
      <div className={cx(frame, "flex items-center justify-center text-text-secondary")} aria-busy="true" aria-label={`Loading ${name}`}>
        <ImageIcon size={18} aria-hidden="true" />
      </div>
    );
  }
  if (blurred) {
    return (
      <div className={frame} data-testid="hidden-picture">
        {/* Blurred past its edges so no sharp border gives the picture away. */}
        <img src={src} alt="" aria-hidden="true" className="absolute -inset-3 h-[calc(100%+24px)] w-[calc(100%+24px)] object-cover blur-[14px]" />
        <div className="absolute inset-0 flex flex-col items-center justify-center gap-1.5 bg-stone-950/35">
          <EyeOff size={18} aria-hidden="true" className="text-stone-50" />
          <button type="button" aria-label={`Show ${name}`} onClick={() => setRevealed(true)} className="h-7 cursor-pointer rounded-lg border border-stone-600 bg-stone-950 px-3 text-xs text-stone-50 hover:bg-stone-850">
            Show
          </button>
        </div>
      </div>
    );
  }
  return (
    <>
      <button type="button" aria-label={`Open ${name} full size`} onClick={() => setOpen(true)} className={cx(frame, "cursor-zoom-in")}>
        <img src={src} alt={name} className="h-full w-full object-cover" />
      </button>
      <Dialog open={open} onClose={() => setOpen(false)} title={name} wide>
        <img src={src} alt={name} className="mx-auto block max-h-[75vh] max-w-full rounded-[10px] object-contain" />
      </Dialog>
    </>
  );
}

/** A picture sent in this chat, read through the Onyx API (only pictures of this chat can be read). */
export function SentPicture({ chatId, file }: { chatId: string; file: string }) {
  const q = useQuery({ queryKey: ["attachment", chatId, file], queryFn: () => readAttachment(chatId, file), staleTime: Infinity, retry: false });
  const name = pictureName(file);
  if (q.isError) {
    return (
      <div className="flex items-center gap-2.5 rounded-[10px] bg-stone-850 px-3 py-2 text-stone-200">
        <ImageIcon size={18} aria-hidden="true" />
        {name}
      </div>
    );
  }
  return <PictureThumb name={name} src={q.data ? `data:${q.data.mime};base64,${q.data.data}` : null} />;
}

/** The small thumbnail inside a chip in the message box (blurred while pictures are hidden). */
export function ChipThumb({ src }: { src: string }) {
  const hidden = usePrefs((s) => s.hidePictures);
  return (
    <span className="relative block h-7 w-9 shrink-0 overflow-hidden rounded-[5px]" data-testid={hidden ? "chip-thumb-hidden" : "chip-thumb"}>
      <img src={src} alt="" aria-hidden="true" className={cx("h-full w-full object-cover", hidden && "scale-125 blur-[6px]")} />
    </span>
  );
}
