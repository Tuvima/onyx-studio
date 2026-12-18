import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { getAnswerFormat, getTransportMode, saveAnswerFormat } from "../../lib/api";
import type { AnswerFormatMode } from "../../lib/api";
import { Button, ErrorState, toShownError } from "../../components";
import { Choice } from "./ui";

const MODES: { value: AnswerFormatMode; label: string }[] = [
  { value: "text", label: "Text" },
  { value: "json", label: "JSON" },
  { value: "schema", label: "JSON matching a schema" },
];

/** Settings > General > Advanced: ask models for plain text (default), any JSON, or JSON that fits a schema. */
export function AnswerFormatRow() {
  const qc = useQueryClient();
  const saved = useQuery({ queryKey: ["answer-format"], queryFn: getAnswerFormat });
  const [mode, setMode] = useState<AnswerFormatMode>("text");
  const [schema, setSchema] = useState("");
  useEffect(() => {
    if (saved.data) {
      setMode(saved.data.mode);
      setSchema(saved.data.schema);
    }
  }, [saved.data]);
  const save = useMutation({
    mutationFn: () => saveAnswerFormat({ mode, schema }),
    onSuccess: (f) => qc.setQueryData(["answer-format"], f),
  });
  // The format belongs to the PC that runs the AI, so a device that uses another PC doesn't change it.
  if (getTransportMode() !== "local") return null;
  const dirty = !!saved.data && (saved.data.mode !== mode || saved.data.schema !== schema);
  return (
    <div className="flex flex-col gap-3 border-b border-stone-850 px-5 py-3.5">
      <div className="flex flex-col gap-0.5">
        <span className="font-semibold text-stone-50">Answer format</span>
        <span className="leading-snug text-text-secondary">
          Ask models to answer in an exact shape, for example for a program that reads the answer. Text is normal chat. It applies to every chat on this PC, except on turns where the AI is allowed to use tools.
        </span>
      </div>
      <Choice label="Answer format" value={mode} options={MODES} onChange={(v) => setMode(v)} />
      {mode === "schema" ? (
        <label className="flex flex-col gap-1.5">
          <span className="text-[13px] text-text-secondary">Paste a JSON Schema. It is checked when you save.</span>
          <textarea aria-label="JSON Schema" className="min-h-32 w-full rounded-lg border border-stone-800 bg-stone-950 px-3.5 py-2 font-mono text-[13px] text-stone-50" value={schema} onChange={(e) => setSchema(e.target.value)} placeholder='{"type": "object", "properties": {"answer": {"type": "string"}}}' />
        </label>
      ) : null}
      {mode !== "text" ? <span className="text-[13px] text-text-secondary">Your local AI and most cloud models can do this. If one can’t (Claude, for now), the chat says so and you can switch back to Text.</span> : null}
      <div className="flex items-center gap-3">
        <Button variant="primary" disabled={!dirty || save.isPending} onClick={() => save.mutate()}>
          Save answer format
        </Button>
        {save.isSuccess && !dirty ? <span role="status" className="text-ok">Saved</span> : null}
      </div>
      {save.error ? <ErrorState message={toShownError(save.error).message} /> : null}
    </div>
  );
}
