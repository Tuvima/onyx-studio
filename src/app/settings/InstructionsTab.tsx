import { useEffect, useRef, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { Copy, Pencil, Share2, Trash2, Upload } from "lucide-react";
import { deleteInstruction, duplicateInstruction, exportInstruction, importInstructions, listInstructions, saveInstruction } from "../../lib/api";
import type { Instruction, ModelRef } from "../../lib/api";
import { Button, Card, Dialog, EmptyState, ErrorState, ModelPicker, toShownError, useModelDirectory } from "../../components";
import type { ShownError } from "../../components";
import { deliverFile } from "../chat/exportFile";
import { Choice, Note, inputClass } from "./ui";

/** The text of a chosen file. */
function readText(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const r = new FileReader();
    r.onload = () => resolve(String(r.result ?? ""));
    r.onerror = () => reject(new Error("That file couldn't be read."));
    r.readAsText(file);
  });
}

type Thinking = "keep" | "off" | "quick" | "deep";

const THINKING_LABEL: Record<string, string> = { off: "Off", quick: "Quick", deep: "Deep" };

/** Settings › Instructions: saved system prompts you can pick for a chat. */
export function InstructionsTab() {
  const qc = useQueryClient();
  const list = useQuery({ queryKey: ["instructions"], queryFn: listInstructions });
  const [editing, setEditing] = useState<Instruction | "new" | null>(null);
  const [error, setError] = useState<ShownError | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [undo, setUndo] = useState<Instruction | null>(null);
  const fileInput = useRef<HTMLInputElement>(null);
  const directory = useModelDirectory();

  const refresh = () => qc.invalidateQueries({ queryKey: ["instructions"] });
  const fail = (e: unknown) => setError(toShownError(e));

  // The "Undo" offer goes away after a while.
  useEffect(() => {
    if (!undo) return;
    const t = setTimeout(() => setUndo(null), 10_000);
    return () => clearTimeout(t);
  }, [undo]);

  const remove = useMutation({
    mutationFn: async (i: Instruction) => {
      await deleteInstruction(i.id);
      return i;
    },
    onSuccess: async (i) => {
      setUndo(i);
      setNote(null);
      await refresh();
    },
    onError: fail,
  });
  const restore = useMutation({
    mutationFn: (i: Instruction) => saveInstruction(i),
    onSuccess: async () => {
      setUndo(null);
      await refresh();
    },
    onError: fail,
  });
  const copy = useMutation({ mutationFn: (i: Instruction) => duplicateInstruction(i.id), onSuccess: refresh, onError: fail });
  const share = useMutation({
    mutationFn: async (i: Instruction) => deliverFile(await exportInstruction(i.id)),
    onSuccess: (done) => {
      setNote(done === "cancelled" ? null : done === "shared" ? "Shared." : done === "saved" ? "Saved." : "Downloaded as a .onyx-instructions.json file.");
    },
    onError: fail,
  });
  const add = useMutation({
    mutationFn: async (file: File) => importInstructions(await readText(file)),
    onSuccess: async (added) => {
      setError(null);
      setNote(`Added ${added.length === 1 ? `“${added[0].name}”` : `${added.length} instructions`}. Nothing in the file was run; it only contributed text.`);
      await refresh();
    },
    onError: fail,
  });

  const items = list.data ?? [];

  return (
    <div className="flex max-w-[760px] flex-col gap-5">
      <p className="m-0 leading-normal text-text-secondary">
        An instruction tells the AI how to behave, for example “Explain things simply” or “Act as a careful code reviewer”. Pick one at the top of a chat. A chat remembers its choice, and a project's own instructions still come first.
      </p>
      <div className="flex flex-wrap gap-2">
        <Button variant="primary" onClick={() => setEditing("new")}>
          New instruction
        </Button>
        <Button variant="ghost" leading={<Upload size={16} aria-hidden="true" />} onClick={() => fileInput.current?.click()}>
          Import from a file
        </Button>
        <input
          ref={fileInput}
          type="file"
          accept=".json,application/json"
          aria-label="Import instructions file"
          className="hidden"
          onChange={(e) => {
            const f = e.target.files?.[0];
            e.target.value = "";
            if (f) add.mutate(f);
          }}
        />
      </div>

      {error ? <ErrorState message={error.message} details={error.details} fixLabel="Dismiss" onFix={() => setError(null)} /> : null}
      {note ? <Note tone="ok">{note}</Note> : null}
      {undo ? (
        <div role="status" className="flex flex-wrap items-center justify-between gap-3 rounded-[10px] bg-stone-950 px-4 py-3">
          <span className="text-stone-200">Deleted “{undo.name}”.</span>
          <Button size="sm" variant="ghost" disabled={restore.isPending} onClick={() => restore.mutate(undo)}>
            Undo
          </Button>
        </div>
      ) : null}

      {list.isError ? <ErrorState message={toShownError(list.error).message} fixLabel="Try again" onFix={() => void list.refetch()} /> : null}
      {list.data && items.length === 0 ? (
        <EmptyState title="No instructions yet" description="Create one, or import a file someone shared with you." />
      ) : null}
      <ul className="m-0 flex list-none flex-col gap-3 p-0">
        {items.map((i) => (
          <li key={i.id}>
            <Card>
              <div className="flex flex-col gap-2">
                <div className="flex flex-wrap items-start justify-between gap-2">
                  <div className="flex min-w-0 flex-col gap-0.5">
                    <span className="font-semibold text-stone-50">{i.name}</span>
                    <span className="text-[13px] text-text-secondary">
                      {[i.defaultModel ? `Uses ${directory.describe(i.defaultModel).name}` : null, i.thinking ? `Thinking: ${THINKING_LABEL[i.thinking]}` : null].filter(Boolean).join(" · ") || "Keeps your current model and thinking"}
                    </span>
                  </div>
                  <div className="flex gap-1">
                    <Button variant="ghost" size="sm" iconOnly aria-label={`Edit ${i.name}`} onClick={() => setEditing(i)}>
                      <Pencil size={14} aria-hidden="true" />
                    </Button>
                    <Button variant="ghost" size="sm" iconOnly aria-label={`Duplicate ${i.name}`} onClick={() => copy.mutate(i)}>
                      <Copy size={14} aria-hidden="true" />
                    </Button>
                    <Button variant="ghost" size="sm" iconOnly aria-label={`Share ${i.name}`} onClick={() => share.mutate(i)}>
                      <Share2 size={14} aria-hidden="true" />
                    </Button>
                    <Button variant="danger" size="sm" iconOnly aria-label={`Delete ${i.name}`} onClick={() => remove.mutate(i)}>
                      <Trash2 size={14} aria-hidden="true" />
                    </Button>
                  </div>
                </div>
                <p className="m-0 line-clamp-3 whitespace-pre-wrap text-[13px] leading-snug text-text-secondary">{i.text}</p>
              </div>
            </Card>
          </li>
        ))}
      </ul>

      {editing ? (
        <EditDialog
          key={editing === "new" ? "new" : editing.id}
          item={editing === "new" ? null : editing}
          onClose={() => setEditing(null)}
          onSaved={async () => {
            setEditing(null);
            await refresh();
          }}
        />
      ) : null}
    </div>
  );
}

function EditDialog({ item, onClose, onSaved }: { item: Instruction | null; onClose: () => void; onSaved: () => void | Promise<void> }) {
  const [name, setName] = useState(item?.name ?? "");
  const [text, setText] = useState(item?.text ?? "");
  const [useModel, setUseModel] = useState(!!item?.defaultModel);
  const [model, setModel] = useState<ModelRef>(item?.defaultModel ?? { provider: "local", model: "" });
  const [thinking, setThinking] = useState<Thinking>(item?.thinking ?? "keep");
  const [error, setError] = useState<ShownError | null>(null);

  const save = useMutation({
    mutationFn: () =>
      saveInstruction({
        id: item?.id ?? "",
        name: name.trim(),
        text,
        defaultModel: useModel ? model : null,
        thinking: thinking === "keep" ? null : thinking,
        createdAt: item?.createdAt,
      }),
    onSuccess: () => onSaved(),
    onError: (e) => setError(toShownError(e)),
  });

  return (
    <Dialog
      open
      onClose={onClose}
      title={item ? "Edit instruction" : "New instruction"}
      description="Applies to new messages in any chat that uses it."
      footer={
        <>
          <Button variant="ghost" onClick={onClose}>
            Cancel
          </Button>
          <Button variant="primary" disabled={save.isPending || name.trim() === ""} onClick={() => save.mutate()}>
            Save
          </Button>
        </>
      }
    >
      <div className="flex flex-col gap-4">
        <label className="flex flex-col gap-1.5">
          <span className="font-semibold text-stone-50">Name</span>
          <input className={inputClass} value={name} maxLength={80} placeholder="Coding helper" onChange={(e) => setName(e.target.value)} />
        </label>
        <label className="flex flex-col gap-1.5">
          <span className="font-semibold text-stone-50">What the AI should do</span>
          <textarea className={`${inputClass} py-2.5 leading-normal`} rows={6} value={text} placeholder="You are a careful assistant who explains your reasoning in plain words." onChange={(e) => setText(e.target.value)} />
        </label>
        <div className="flex flex-col gap-2">
          <label className="flex min-h-10 items-center gap-2.5 text-stone-200">
            <input type="checkbox" checked={useModel} onChange={(e) => setUseModel(e.target.checked)} className="size-4" />
            Switch to a particular model when I pick this
          </label>
          {useModel ? <ModelPicker value={model} onChange={setModel} /> : null}
        </div>
        <div className="flex flex-col gap-2">
          <span className="font-semibold text-stone-50">Thinking</span>
          <Choice<Thinking>
            label="Thinking"
            value={thinking}
            onChange={setThinking}
            options={[
              { value: "keep", label: "Leave as is" },
              { value: "off", label: "Off" },
              { value: "quick", label: "Quick" },
              { value: "deep", label: "Deep" },
            ]}
          />
        </div>
        {error ? <ErrorState message={error.message} details={error.details} fixLabel="Dismiss" onFix={() => setError(null)} /> : null}
      </div>
    </Dialog>
  );
}
