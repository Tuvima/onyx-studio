import { useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FolderPlus, X } from "lucide-react";
import { getToolSettings, listImageModels, pickFolder, saveToolSettings } from "../../lib/api";
import type { ToolSettings } from "../../lib/api";
import { Button, Card, ErrorState, toShownError } from "../../components";
import { McpConnections } from "./McpConnections";
import { Note, SwitchRow } from "./ui";

/** Settings > Tools: what the AI may ask to use. Everything is off, and no folder is shared, until you say so. */
export function ToolsTab() {
  const qc = useQueryClient();
  const settings = useQuery({ queryKey: ["tool-settings"], queryFn: getToolSettings });
  const [pickError, setPickError] = useState<unknown>(null);
  const save = useMutation({
    mutationFn: (next: ToolSettings) => saveToolSettings(next),
    onSuccess: (saved) => qc.setQueryData(["tool-settings"], saved),
  });
  const pictureModels = useQuery({ queryKey: ["image-models"], queryFn: listImageModels });
  const s = settings.data;
  if (settings.error) return <ErrorState message={toShownError(settings.error).message} fixLabel="Try again" onFix={() => void settings.refetch()} />;
  if (!s) return <p className="m-0 text-text-secondary" aria-busy="true">Loading…</p>;
  const change = (patch: Partial<ToolSettings>) => save.mutate({ ...s, ...patch });
  const needsFolder = (s.readFile || s.listFolder) && s.folders.length === 0;

  async function addFolder() {
    setPickError(null);
    try {
      const folder = await pickFolder();
      if (folder && !s!.folders.includes(folder)) change({ folders: [...s!.folders, folder] });
    } catch (e) {
      setPickError(e);
    }
  }

  return (
    <div className="flex max-w-3xl flex-col gap-5">
      <Note>Tools let the AI do small jobs for you, like reading a file you shared. Every time it wants to use one, you see a card and choose Allow or Don’t allow first. Nothing here can change, delete or send anything.</Note>
      <Card title="What the AI may ask to use" description="Everything starts off. Then turn on “Tools” in the chat box for each chat where you want them.">
        <SwitchRow first title="Read files" description="Lets the AI read a text file, a PDF or a picture, only from the folders below." checked={s.readFile} onChange={(v) => change({ readFile: v })} disabled={save.isPending} />
        <SwitchRow title="See what is in a folder" description="Lets the AI list the names of files in the folders below." checked={s.listFolder} onChange={(v) => change({ listFolder: v })} disabled={save.isPending} />
        <SwitchRow title="Calculator" description="Exact sums, so the AI doesn’t guess at numbers." checked={s.calculator} onChange={(v) => change({ calculator: v })} disabled={save.isPending} />
        <SwitchRow title="Date and time" description="Lets the AI know today’s date and your time zone." checked={s.currentTime} onChange={(v) => change({ currentTime: v })} disabled={save.isPending} />
        <SwitchRow title="Run Python code" description="Lets the AI write and run small Python programs (sums, tables, charts) in a locked box inside the app. You read the code and say yes every single time. It has no internet, can’t see your files unless you pick a folder in the card, and stops after 30 seconds." checked={s.runPython} onChange={(v) => change({ runPython: v })} disabled={save.isPending} />
      </Card>
      {(pictureModels.data ?? []).length > 0 ? (
        <Card title="Pictures from a cloud model" description="Paid, and your description is sent to the company that makes the picture. Every picture asks first and shows its cost on a card.">
          <SwitchRow
            first
            title="Let the AI ask for a picture"
            description="Uses the cloud model chosen below. It never makes a picture without you pressing Allow."
            checked={s.makePicture}
            onChange={(v) => {
              const first = pictureModels.data![0];
              change(v && !s.imageModel ? { makePicture: true, imageProvider: first.provider, imageModel: first.model } : { makePicture: v });
            }}
            disabled={save.isPending}
          />
          <label className="flex flex-col gap-1.5 text-text-secondary">
            Picture model
            <select
              aria-label="Picture model"
              className="min-h-10 rounded-lg border border-stone-700 bg-stone-950 px-3 text-stone-50"
              value={`${s.imageProvider}|${s.imageModel}`}
              disabled={save.isPending}
              onChange={(e) => {
                const [imageProvider, imageModel] = e.target.value.split("|");
                change({ imageProvider, imageModel });
              }}
            >
              {!s.imageModel ? <option value="|">Choose a model</option> : null}
              {pictureModels.data!.map((m) => (
                <option key={`${m.provider}|${m.model}`} value={`${m.provider}|${m.model}`}>
                  {m.name} · {m.providerLabel} · {m.cost} a picture
                </option>
              ))}
            </select>
          </label>
        </Card>
      ) : null}
      <Card title="Folders the AI may look in" description="None until you add one. The AI can’t go outside these, even by following a shortcut.">
        {s.folders.length === 0 ? <p className="m-0 text-text-secondary">No folders shared.</p> : null}
        <ul className="m-0 flex list-none flex-col gap-2 p-0">
          {s.folders.map((f) => (
            <li key={f} className="flex items-center gap-2 rounded-lg bg-stone-950 py-1.5 pl-3 pr-1.5">
              <span className="min-w-0 flex-1 break-all text-stone-50">{f}</span>
              <Button variant="ghost" size="sm" iconOnly aria-label={`Stop sharing ${f}`} disabled={save.isPending} onClick={() => change({ folders: s.folders.filter((x) => x !== f) })}>
                <X size={16} aria-hidden="true" />
              </Button>
            </li>
          ))}
        </ul>
        <Button className="self-start" variant="secondary" onClick={() => void addFolder()} disabled={save.isPending}>
          <FolderPlus size={16} aria-hidden="true" /> Add a folder
        </Button>
        {needsFolder ? <Note tone="warn">Reading files needs at least one folder. Add one so the AI can use it.</Note> : null}
        {save.error ? <ErrorState message={toShownError(save.error).message} /> : null}
        {pickError ? <ErrorState message={toShownError(pickError).message} /> : null}
      </Card>
      <McpConnections />
    </div>
  );
}
