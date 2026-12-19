import { useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { Image as ImageIcon } from "lucide-react";
import { estimateImageCost, listImageModels } from "../../lib/api";
import type { ImageModel } from "../../lib/api";
import { Badge, Button, ErrorState, toShownError } from "../../components";

/** The one sentence that says what a picture is: paid, and where the words go. */
export function pictureWarning(m: ImageModel): string {
  return `Paid, and your description is sent to ${m.providerLabel} (a cloud service). The price is an estimate; ${m.providerLabel} bills you.`;
}

/**
 * "Make a picture": turns what is typed in the message box into a picture with a cloud model. It is shown only when a
 * connected cloud provider makes pictures. The cost comes first, and nothing is made until you press the button.
 */
export function PictureAction({ description, busy, onMake }: { description: string; busy: boolean; onMake: (prompt: string, model: ImageModel) => Promise<void> }) {
  const models = useQuery({ queryKey: ["image-models"], queryFn: listImageModels });
  const [open, setOpen] = useState(false);
  const [choice, setChoice] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [working, setWorking] = useState(false);
  const list = models.data ?? [];
  const m = list[Math.min(choice, list.length - 1)];
  const cost = useQuery({ queryKey: ["image-cost", m?.provider, m?.model], queryFn: () => estimateImageCost(m!.provider, m!.model), enabled: open && !!m });
  if (list.length === 0 || !m) return null;
  const prompt = description.trim();

  async function make() {
    setWorking(true);
    setError(null);
    try {
      await onMake(prompt, m);
      setOpen(false);
    } catch (e) {
      setError(toShownError(e).message);
    } finally {
      setWorking(false);
    }
  }

  return (
    <>
      <Button variant="secondary" size="sm" className="min-h-8 bg-transparent text-xs text-text-secondary hover:bg-stone-850 hover:text-stone-50" disabled={busy || working} onClick={() => setOpen((o) => !o)} aria-expanded={open}>
        <ImageIcon size={16} aria-hidden="true" /> Make a picture
      </Button>
      {open ? (
        <div role="group" aria-label="Make a picture" className="flex basis-full flex-col gap-2.5 rounded-lg bg-stone-950 p-3">
          {prompt ? (
            <p className="m-0 text-stone-200">
              Picture of: <q>{prompt}</q>
            </p>
          ) : (
            <p className="m-0 text-text-secondary">Type what the picture should show in the message box first.</p>
          )}
          {list.length > 1 ? (
            <label className="flex flex-col gap-1 text-text-secondary">
              Picture model
              <select aria-label="Picture model" value={choice} onChange={(e) => setChoice(Number(e.target.value))} className="min-h-10 rounded-lg border border-stone-700 bg-stone-900 px-3 text-stone-50">
                {list.map((x, i) => (
                  <option key={`${x.provider}|${x.model}`} value={i}>
                    {x.name} · {x.providerLabel} · {x.cost}
                  </option>
                ))}
              </select>
            </label>
          ) : (
            <p className="m-0 text-text-secondary">
              {m.name} · {m.providerLabel}
            </p>
          )}
          <p className="m-0 flex flex-wrap items-center gap-2 text-stone-50">
            <strong>Cost: {cost.data ?? m.cost} for one picture</strong>
            <Badge>Paid · leaves this PC</Badge>
          </p>
          <p className="m-0 text-text-secondary">{pictureWarning(m)}</p>
          <div className="flex gap-2">
            <Button variant="primary" size="sm" disabled={!prompt || working || busy} onClick={() => void make()}>
              {working ? "Making your picture…" : `Make the picture (${cost.data ?? m.cost})`}
            </Button>
            <Button variant="ghost" size="sm" disabled={working} onClick={() => setOpen(false)}>
              Cancel
            </Button>
          </div>
          {error ? <ErrorState message={error} fixLabel="Dismiss" onFix={() => setError(null)} /> : null}
        </div>
      ) : null}
    </>
  );
}
