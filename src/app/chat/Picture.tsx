import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Download, EyeOff } from "lucide-react";
import { readAttachment } from "../../lib/api";
import { Button } from "../../components/Button";
import { deliverPicture } from "./exportFile";
import { usePrefs } from "./prefs";

/** A picture kept with the chat (for example one a cloud model made), with a button to save it. */
export function Picture({ chatId, file }: { chatId: string; file: string }) {
  const q = useQuery({ queryKey: ["attachment", chatId, file], queryFn: () => readAttachment(chatId, file), staleTime: Infinity });
  const [saved, setSaved] = useState<string | null>(null);
  // "Pictures hidden": blurred until Show is pressed for this one picture.
  const hidden = usePrefs((s) => s.hidePictures);
  const [revealed, setRevealed] = useState(false);
  if (q.isError) return <p className="m-0 text-text-secondary">This picture couldn't be shown. It may have been moved.</p>;
  if (!q.data) return <p className="m-0 text-text-secondary" aria-busy="true">Loading the picture…</p>;
  const d = q.data;
  return (
    <figure className="m-0 flex max-w-[512px] flex-col gap-2">
      {hidden && !revealed ? (
        <div className="relative h-[200px] w-full overflow-hidden rounded-[10px] border border-stone-800" data-testid="hidden-picture">
          <img src={`data:${d.mime};base64,${d.data}`} alt="" aria-hidden="true" className="absolute -inset-3 h-[calc(100%+24px)] w-[calc(100%+24px)] object-cover blur-[14px]" />
          <div className="absolute inset-0 flex flex-col items-center justify-center gap-1.5 bg-stone-950/35">
            <EyeOff size={18} aria-hidden="true" className="text-stone-50" />
            <button type="button" aria-label="Show this picture" onClick={() => setRevealed(true)} className="h-7 cursor-pointer rounded-lg border border-stone-600 bg-stone-950 px-3 text-xs text-stone-50 hover:bg-stone-850">
              Show
            </button>
          </div>
        </div>
      ) : (
        <img src={`data:${d.mime};base64,${d.data}`} alt="A picture made by a cloud model" className="w-full rounded-[10px] border border-stone-800" />
      )}
      <figcaption className="flex items-center gap-2">
        <Button
          variant="secondary"
          size="sm"
          aria-label="Save this picture"
          onClick={() =>
            void deliverPicture(d)
              .then((r) => setSaved(r === "cancelled" ? null : r === "shared" ? "Shared." : "Saved."))
              .catch(() => setSaved("The picture couldn't be saved."))
          }
        >
          <Download size={14} aria-hidden="true" /> Save picture
        </Button>
        {saved ? <span role="status" className="text-xs text-text-secondary">{saved}</span> : null}
      </figcaption>
    </figure>
  );
}
