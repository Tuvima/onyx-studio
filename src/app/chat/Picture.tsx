import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Download } from "lucide-react";
import { readAttachment } from "../../lib/api";
import { Button } from "../../components/Button";
import { deliverPicture } from "./exportFile";

/** A picture kept with the chat (for example one a cloud model made), with a button to save it. */
export function Picture({ chatId, file }: { chatId: string; file: string }) {
  const q = useQuery({ queryKey: ["attachment", chatId, file], queryFn: () => readAttachment(chatId, file), staleTime: Infinity });
  const [saved, setSaved] = useState<string | null>(null);
  if (q.isError) return <p className="m-0 text-text-secondary">This picture couldn't be shown. It may have been moved.</p>;
  if (!q.data) return <p className="m-0 text-text-secondary" aria-busy="true">Loading the picture…</p>;
  const d = q.data;
  return (
    <figure className="m-0 flex max-w-[512px] flex-col gap-2">
      <img src={`data:${d.mime};base64,${d.data}`} alt="A picture made by a cloud model" className="w-full rounded-[10px] border border-stone-800" />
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
